use super::*;
use ethabi::{Token, encode};
use revm::primitives::hex;
use sha3::{Digest, Keccak256};
use proptest::prelude::*;
use revm::primitives::Address;
use serde_json::{Value, json};
use std::{collections::BTreeMap, process::Command, sync::OnceLock};

#[path = "../../benches/m13/engine.rs"]
mod engine;
#[path = "../../benches/m13/hand.rs"]
mod hand;
#[path = "../../benches/m13/workloads.rs"]
mod workloads;
use engine::Env;
use workloads::Case;

const FUNDS: u128 = 100_001;
const RESERVE_IN: u128 = 1_000_000;
const RESERVE_OUT: u128 = 2_000_000;

fn num(n: u128) -> Token {
    Token::Uint(n.into())
}

fn address(a: Address) -> Token {
    Token::Address(ethabi::Address::from_slice(a.as_slice()))
}

fn selector(signature: &str) -> Vec<u8> {
    Keccak256::digest(signature.as_bytes())[..4].to_vec()
}

fn abi(signature: &str, args: &[Token]) -> Vec<u8> {
    [selector(signature),encode(args)].concat()
}

struct Fixture {
    env: Env,
    imports: BTreeMap<String,String>,
    cases: BTreeMap<String,Case>,
}

fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let result = Command::new("node")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"),"/benches/m13/compile.cjs"))
            .output().expect("M13 requires Node.js and sibling multicall4 checkout");
        assert!(result.status.success(),"{}",String::from_utf8_lossy(&result.stderr));
        let artifacts: Value = serde_json::from_slice(&result.stdout).unwrap();
        let imports = ["Asset","Router","Book"].into_iter()
            .map(|name| (format!("{name}.json"),artifacts[name]["abi"].to_string())).collect();
        let env = Env::new(&artifacts);
        let cases = workloads::all(&env).into_iter().map(|c| (c.name.clone(),c)).collect();
        Fixture {env,imports,cases}
    })
}

const FIELDS: [&str;6] = ["transaction gas","execution gas","program bytes","calldata gas","EVM steps","peak frame bytes"];

#[derive(Clone,Copy,Debug)]
struct Cost([u64;6]);

impl Cost {
    fn read(metrics: &Value) -> Self {
        Self([&metrics["tx_gas"],&metrics["execution_gas"],&metrics["program"]["bytes"],
            &metrics["calldata_gas"],&metrics["steps"],&metrics["peak_frame_bytes"]]
            .map(|v| v.as_u64().expect("M13 metric")))
    }

    fn excess(self, limit: Self) -> Vec<String> {
        FIELDS.iter().zip(self.0).zip(limit.0).filter_map(|((field,value),cap)| {
            (value>cap).then(|| format!("{field} {value} exceeds {cap}"))
        }).collect()
    }
}

fn compare(case: &Case, clean: &[u8], extra: &[u8]) -> Vec<String> {
    let env = &fixture().env;
    let (baseline,expected) = env.measure(case,"live only",Some(clean));
    let (actual,observed) = env.measure(case,"with dead code",Some(extra));
    assert_eq!(observed,expected,"{} changed downstream effects",case.name);
    Cost::read(&actual).excess(Cost::read(&baseline))
}

fn pair(clean: &str, extra: &str, value: u128, outcome: Outcome) {
    let revert = matches!(&outcome,Reverted(_));
    let expected = match outcome { Returned(data) | Reverted(data) => data };
    let case = Case {
        name:extra.into(),source:extra.into(),value,expected,revert,
        hand:vec![],native:vec![],calls:0,
    };
    let issues = compare(&case,&compile(clean),&compile(extra));
    assert!(issues.is_empty(),"{}\ncontrol: {clean}\nsource: {extra}",issues.join(", "));
}

macro_rules! equivalent {
    ($($name:ident: $clean:expr, $extra:expr, $input:expr => $result:expr;)+) => {$(
        #[test]
        fn $name() {
            pair($clean,$extra,$input,$result);
        }
    )+};
}

equivalent! {
    unused_function_in_empty_program: "", "fn never(){revert;}", 0 => Returned(vec![]);
    unused_function_before_literal: "halt 42;", "fn never(uint n)->uint{return n+5;}halt 42;", 1 => Returned(word(42));
    unreachable_export: "halt callvalue();", "export fn unused(){revert;}halt callvalue();", 9 => Returned(word(9));
    dead_self_recursion: "halt callvalue();", "fn gone(){gone();}halt callvalue();", 7 => Returned(word(7));
    dead_mutual_recursion: "halt callvalue();", "fn a(){b();}fn b(){a();}halt callvalue();", 4 => Returned(word(4));
    unused_function_references_live_one: "fn f(uint x)->uint{return x+1;}halt f(callvalue());",
        "fn g(){f(7);}fn f(uint x)->uint{return x+1;}halt f(callvalue());", 3 => Returned(word(4));
    dead_overload_does_not_expand_frame: "fn f(uint n)->uint{return n+2;}halt f(callvalue());",
        "fn f(uint a,uint b,uint c,uint d,uint e,uint g)->uint{return a+b+c+d+e+g;}
         fn f(uint n)->uint{return n+2;}halt f(callvalue());", 5 => Returned(word(7));
    unreachable_call_does_not_root_function: "halt callvalue();",
        "fn trap(){revert 'trap';}halt callvalue();trap();", 2 => Returned(word(2));
    dead_callee_after_constant_fold: "halt callvalue();",
        "fn bomb(){revert;}if(1+2==4){bomb();}halt callvalue();", 7 => Returned(word(7));
    short_circuited_reference: "halt true;", "fn f()->bool{revert;}halt true || f();", 1 => Returned(vec![1]);
    after_halt: "halt callvalue();", "halt callvalue();call(caller(),0,0x);revert;", 8 => Returned(word(8));
    after_revert: "revert 'no';", "revert 'no';create(0,0x60015ff3);halt;", 0 => Reverted(bytes(b"no"));
    after_block_exit: "{halt callvalue();}", "{halt callvalue();}revert 88;", 9 => Returned(word(9));
    after_return: "fn f()->uint{return callvalue();}halt f();",
        "fn f()->uint{return callvalue();revert 91;}halt f();", 8 => Returned(word(8));
    after_break: "while{break;}halt callvalue();",
        "while{break;call(caller(),0,0x);}halt callvalue();", 2 => Returned(word(2));
    after_continue: "uint i=0;while{if(i==3){break;}i=i+1;continue;}halt i;",
        "uint i=0;while{if(i==3){break;}i=i+1;continue;revert 99;}halt i;", 0 => Returned(word(3));
    after_terminating_if: "if(callvalue()==0){halt 1;}else{revert 2;}",
        "if(callvalue()==0){halt 1;}else{revert 2;}call(caller(),0,0x);", 2 => Reverted(word(2));
    after_terminating_loop: "while{halt callvalue();}", "while{halt callvalue();}revert 'oops';", 4 => Returned(word(4));
    constant_false: "halt callvalue();", "if(false){revert 'dead';}halt callvalue();", 5 => Returned(word(5));
    constant_true: "halt callvalue();", "if(true){halt callvalue();}else{revert 'dead';}", 2 => Returned(word(2));
    unused_initializer: "halt callvalue();", "uint x=callvalue()*37;halt callvalue();", 6 => Returned(word(6));
    dead_dataflow_chain: "halt callvalue();", "uint x=callvalue();uint y=x*9;uint z=y+x;halt callvalue();", 6 => Returned(word(6));
    dead_store_between_live_uses: "uint x=callvalue();uint y=x+1;x=y*2;halt x;",
        "uint x=callvalue();uint y=x+1;x=999;x=y*2;halt x;", 5 => Returned(word(12));
    both_arms_overwrite: "uint x=0;if(callvalue()>0){x=7;}else{x=3;}halt x;",
        "uint x=0;x=callvalue()*11;if(callvalue()>0){x=7;}else{x=3;}halt x;", 1 => Returned(word(7));
    discarded_environment_reads: "halt callvalue();", "caller();chainid();timestamp();halt callvalue();", 5 => Returned(word(5));
    discarded_hash: "halt callvalue();", "keccak(bytes(callvalue()));halt callvalue();", 9 => Returned(word(9));
    discarded_array_and_struct: "halt callvalue();", "struct S {uint n;uint[] v;}S s=S(callvalue(),[1,2]);halt callvalue();", 9 => Returned(word(9));
    dead_dynamic_chain: "halt callvalue();", "bytes a=bytes(callvalue());bytes b=concat(a,'abc');uint n=len(b);halt callvalue();", 2 => Returned(word(2));
    empty_conditional: "halt callvalue();", "if(callvalue()>3){uint x=7;}else{uint y=5;}halt callvalue();", 5 => Returned(word(5));
    unused_pure_call: "halt callvalue();", "fn f(uint n)->uint{return n+1;}f(callvalue());halt callvalue();", 3 => Returned(word(3));
    transitive_pure_calls: "halt callvalue();",
        "fn f(uint n)->uint{return n*3;}fn g(uint n)->uint{return f(n)+2;}uint z=g(callvalue());halt callvalue();", 7 => Returned(word(7));
    discarded_pure_tuple: "halt callvalue();",
        "fn pair(uint n)->(uint a,uint b){return (n,n*2);}(uint a,uint b)=pair(callvalue());halt callvalue();", 9 => Returned(word(9));
    dead_loop_work: "uint n=callvalue();while{if(n==0){break;}n=n-1;}halt n;",
        "uint n=callvalue();while{if(n==0){break;}uint t=n*2;bytes b=bytes(t);n=n-1;}halt n;", 16 => Returned(word(0));
    dead_work_in_recursive_body: "fn f(uint n)->uint{if(n==0){return 0;}return n+f(n-1);}halt f(callvalue());",
        "fn f(uint n)->uint{uint t=n+1;bytes b=bytes(t);if(n==0){return 0;}return n+f(n-1);}halt f(callvalue());", 8 => Returned(word(36));
}

#[test]
fn unused_imported_exports_and_private_dependencies_are_free() {
    let entry = "import m from 'lib.mul';halt m.f(callvalue());";
    let live = "export fn f(uint x)->uint{return x*3;}";
    let extra = format!("fn dead(){{dead();}}export fn unused(){{dead();}}{live}");
    let clean = linked(entry,&[("lib.mul",live)]);
    let code = linked(entry,&[("lib.mul",&extra)]);
    let case = Case {name:"import".into(),source:entry.into(),value:4,expected:word(12),
        hand:vec![],native:vec![],revert:false,calls:0};
    let issues = compare(&case,&clean,&code);
    assert!(issues.is_empty(),"{}",issues.join(", "));
}

#[test]
fn large_unreachable_literal_does_not_expand_calldata() {
    let payload = literal(&vec![0xa5;8192]);
    pair("halt 7;",&format!("halt 7;revert {payload};"),0,Returned(word(7)));
}

#[test]
fn unused_effectful_tuple_costs_no_more_than_discarded_call() {
    let target = literal(&[0x77;20]);
    let clean = format!("call({target},1,'hello');halt balance(self());");
    let extra = format!("(bool ok,bytes data)=call({target},1,'hello');uint n=len(data)+uint(ok);halt balance(self());");
    let case = Case {name:"effectful call".into(),source:extra.clone(),value:5,expected:word(4),
        hand:vec![],native:vec![],revert:false,calls:1};
    let issues = compare(&case,&compile(&clean),&compile(&extra));
    assert!(issues.is_empty(),"{}",issues.join(", "));
}

fn emit_case(source: &str) -> Vec<u8> {
    use mulc::{lexer::lex,parser::parse,sema::analyze,codegen::generate_typed};
    let ast = parse(&lex(source).unwrap(),source.len()).unwrap();
    let typed = analyze(&ast,"main.mul",&fixture().imports).unwrap_or_else(|e| panic!("{source}: {e}"));
    generate_typed(&typed).expect("valid M13 source")
}

#[test]
fn m13_unused_function_series_matches_live_affine_and_handwritten_cost() {
    let f = fixture();
    let live = emit_case(&f.cases["affine"].source);
    let mut failures = vec![];
    for name in ["unused/1","unused/4","unused/16"] {
        let case = &f.cases[name];
        let code = emit_case(&case.source);
        let (native,expected) = f.env.measure(case,"Solidity",None);
        let (hand,reference) = f.env.measure(case,"handwritten",Some(&case.hand));
        let (actual,effects) = f.env.measure(case,"Mul",Some(&code));
        assert_eq!(effects,expected);
        assert_eq!(effects,reference);
        assert!(native["tx_gas"].is_u64());
        let mut issues = compare(case,&live,&code);
        let slack = [800,700,16,192,240,64];
        let cap = Cost::read(&hand);
        issues.extend(Cost::read(&actual).excess(Cost(std::array::from_fn(|i| cap.0[i]+slack[i]))));
        if !issues.is_empty() { failures.push(format!("{name}: {}",issues.join(", "))); }
    }
    assert!(failures.is_empty(),"{}",failures.join("\n"));
}

#[test]
fn adding_unreachable_code_to_every_m13_workload_is_free() {
    let f = fixture();
    assert_eq!(f.cases.len(),88);
    let mut failures = vec![];
    for case in f.cases.values() {
        let live = emit_case(&case.source);
        let extra = format!("{}\nfn unreachableHelper(uint deadArg0,uint deadArg1,uint deadArg2,uint deadArg3,uint deadArg4,uint deadArg5){{call(caller(),deadArg0,bytes(deadArg5));}}",case.source);
        let code = emit_case(&extra);
        let issues = compare(case,&live,&code);
        if !issues.is_empty() { failures.push(format!("{}: {}",case.name,issues.join(", "))); }
    }
    assert!(failures.is_empty(),"{}",failures.join("\n"));
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 20, max_shrink_iters: 16, failure_persistence: None, ..Default::default() })]

    #[test]
    fn generated_unreachable_function_graphs_have_no_cost(
        targets in prop::collection::vec(0usize..64,1..26), input in 0u128..10000
    ) {
        let mut src = String::new();
        for (i,target) in targets.iter().enumerate() {
            let next = *target%targets.len();
            src.push_str(&format!("fn dead{i}(uint n)->uint{{if(n==0){{revert;}}return dead{next}(n-1);}}"));
        }
        src.push_str("halt callvalue()*3+7;");
        pair("halt callvalue()*3+7;",&src,input,Returned(word(input*3+7)));
    }

    #[test]
    fn generated_unused_dependency_chains_have_no_cost(
        ops in prop::collection::vec(0u8..5,1..30), input in 0u128..1000
    ) {
        let mut src = String::from("uint v0=callvalue();");
        for (i,op) in ops.into_iter().enumerate() {
            let rhs = match op {
                0 => format!("v{i}+7"),
                1 => format!("v{i}*v{i}"),
                2 => format!("v{i}^callvalue()"),
                3 => format!("v{i}>>3"),
                _ => format!("~v{i}"),
            };
            src.push_str(&format!("uint v{}={rhs};",i+1));
        }
        src.push_str("halt callvalue();");
        pair("halt callvalue();",&src,input,Returned(word(input)));
    }

    #[test]
    fn generated_dead_stores_do_not_scale_with_overwrites(
        values in prop::collection::vec(0u32..10000,1..40), input in 0u128..1000
    ) {
        let mut src = String::from("uint x=callvalue();");
        for v in values { src.push_str(&format!("x=callvalue()+{v};")); }
        src.push_str("x=callvalue()*2;halt x;");
        pair("uint x=callvalue();x=callvalue()*2;halt x;",&src,input,Returned(word(input*2)));
    }

    #[test]
    fn generated_unreachable_suffixes_do_not_expand_either_exit(
        ops in prop::collection::vec(0u8..5,1..16), fail in any::<bool>(), input in 0u128..1000
    ) {
        let (clean,outcome) = if fail { ("revert callvalue();",Reverted(word(input))) }
            else { ("halt callvalue();",Returned(word(input))) };
        let mut src = clean.to_owned();
        for op in ops {
            src.push_str(match op {
                0 => "call(caller(),0,0x);",
                1 => "revert 'dead';",
                2 => "while{continue;}",
                3 => "{uint x=1/0;}",
                _ => "create(0,0x60015ff3);",
            });
        }
        pair(clean,&src,input,outcome);
    }

    #[test]
    fn generated_inactive_branches_do_not_expand_live_program(
        payload in prop::collection::vec(any::<u8>(),0..256), flag in any::<bool>(), input in 0u128..1000
    ) {
        let dead = format!("call(caller(),0,{});revert;",literal(&payload));
        let live = "halt callvalue()+1;";
        let src = if flag { format!("if(true){{{live}}}else{{{dead}}}") }
            else { format!("if(false){{{dead}}}else{{{live}}}") };
        pair(live,&src,input,Returned(word(input+1)));
    }
}
