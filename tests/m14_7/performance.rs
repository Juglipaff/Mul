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

fn measure(source: &str, value: u128, expected: &[u8]) -> (Cost,engine::Effects) {
    let case = Case {
        name:source.into(),source:source.into(),value,expected:expected.to_vec(),
        native:vec![],hand:vec![],revert:false,calls:0,
    };
    let code = compile(source);
    let (metrics,effects) = fixture().env.measure(&case,"Mul",Some(&code));
    (Cost::read(&metrics),effects)
}

fn within(name: &str, actual: Cost, control: Cost, allowance: [u64;6]) {
    let cap = Cost(std::array::from_fn(|i| control.0[i]+allowance[i]));
    let issues = actual.excess(cap);
    assert!(issues.is_empty(),"{name}: {}\nactual {actual:?}, reference {control:?}",issues.join(", "));
}

fn equivalent(source: &str, control: &str, value: u128, expected: Vec<u8>, allowance: [u64;6]) {
    let (actual,effects) = measure(source,value,&expected);
    let (baseline,reference) = measure(control,value,&expected);
    assert_eq!(effects,reference,"{source}");
    within(source,actual,baseline,allowance);
}

#[test]
fn m13_effects_and_regression_limits() {
    use mulc::{lexer::lex,parser::parse,sema::analyze,codegen::generate_typed};
    let f = fixture();
    let mut failures = vec![];
    let mut count = 0;
    for row in include_str!("../m14_1/m13.txt").lines().skip(1) {
        let mut columns = row.split_ascii_whitespace();
        let name = columns.next().unwrap();
        let baseline = Cost(std::array::from_fn(|_| columns.next().unwrap().parse().unwrap()));
        let case = &f.cases[name];
        let ast = parse(&lex(&case.source).unwrap(),case.source.len()).unwrap();
        let typed = analyze(&ast,"main.mul",&f.imports).unwrap_or_else(|e| panic!("{name}: {e}"));
        let code = generate_typed(&typed).unwrap();
        let (_,native) = f.env.measure(case,"Solidity",None);
        let (manual,reference) = f.env.measure(case,"handwritten",Some(&case.hand));
        let (actual,effects) = f.env.measure(case,"Mul",Some(&code));
        assert_eq!(effects,reference,"{name}: V1 effects");
        assert_eq!(effects,native,"{name}: Solidity effects");
        let family = name.split('/').next().unwrap();
        let percent = match family {
            "pair" => 65,
            "array_literal" => 55,
            "reads" | "transfer" | "half" | "rollback" => 30,
            "batch" | "swap_v2" | "swap_v3" => 20,
            "grow" | "array_update" | "append_words" => 45,
            "middle" => 35,
            _ => 0,
        };
        let hand = Cost::read(&manual);
        let limit = Cost(std::array::from_fn(|i| {
            let old = baseline.0[i];
            if percent==0 { old+old.div_ceil(100) }
            else if i==5 { old }
            else { old-old.saturating_sub(hand.0[i])*percent/100 }
        }));
        let mut errors = Cost::read(&actual).excess(limit);
        let direct = match family {
            "affine_function" => Some("affine".to_owned()),
            "sum_calls" => Some(name.replacen("sum_calls/","sum/",1)),
            _ => None,
        };
        if let Some(other) = direct {
            let (cost,control) = measure(&f.cases[&other].source,case.value,&case.expected);
            assert_eq!(effects,control,"{name} vs {other}");
            let cap = Cost(std::array::from_fn(|i|cost.0[i]+LEAF[i]));
            errors.extend(Cost::read(&actual).excess(cap));
        }
        if !errors.is_empty() { failures.push(format!("{name}: {}",errors.join(", "))); }
        count+=1;
    }
    assert_eq!(count,88);
    assert_eq!(f.cases.len(),count);
    assert!(failures.is_empty(),"{}",failures.join("\n"));
}


const LEAF: [u64;6] = [2400,1800,48,576,550,96];
const WRAPPER: [u64;6] = [16000,13000,240,3000,4000,192];

macro_rules! paired {
    ($($name:ident: $source:expr, $control:expr, $value:expr => $expected:expr, $budget:expr;)+) => {$(
        #[test]
        fn $name() {
            equivalent($source,$control,$value,$expected,$budget);
        }
    )+};
}

paired! {
    identity: "fn id(uint x)->uint{return x;}halt id(callvalue());",
        "halt callvalue();", 73 => word(73), LEAF;
    nullary_builtin: "fn value()->uint{return callvalue();}halt value();",
        "halt callvalue();", 9 => word(9), LEAF;
    constant: "fn answer()->uint{return 42;}halt answer();",
        "halt 42;", 0 => word(42), LEAF;
    affine: "fn f(uint x)->uint{return x*3+7;}halt f(callvalue());",
        "halt callvalue()*3+7;", 17 => word(58), LEAF;
    multi_argument: "fn f(uint a,uint b,uint c)->uint{return a*b+c;}halt f(callvalue(),4,3);",
        "halt callvalue()*4+3;", 11 => word(47), LEAF;
    checked_division: "fn f(uint a,uint d)->uint{return a/d;}halt f(100,callvalue());",
        "halt 100/callvalue();", 7 => word(14), LEAF;
    nested_leaves: "fn inc(uint x)->uint{return x+1;}fn twice(uint x)->uint{return x*2;}halt twice(inc(callvalue()));",
        "halt (callvalue()+1)*2;", 9 => word(20), LEAF;
    overloaded_leaf: "fn f(uint x)->uint{return x+1;}fn f(bool b)->uint{return uint(b);}halt f(callvalue());",
        "halt callvalue()+1;", 10 => word(11), LEAF;
    boolean_predicate: "fn gt(uint x)->bool{return x>5;}if(gt(callvalue())){halt 7;}halt 4;",
        "if(callvalue()>5){halt 7;}halt 4;", 6 => word(7), LEAF;
    address_wrapper: "fn who()->address{return caller();}halt who();",
        "halt caller();", 0 => runtime::USER.to_vec(), LEAF;
    repeated_parameter: "fn sq(uint x)->uint{return x*x;}halt sq(callvalue());",
        "halt callvalue()*callvalue();", 7 => word(49), WRAPPER;
    single_local: "fn f(uint x)->uint{uint y=x*2;return y+1;}halt f(callvalue());",
        "uint y=callvalue()*2;halt y+1;", 8 => word(17), WRAPPER;
    early_return: "fn f(uint x)->uint{if(x==0){return 7;}return 100/x;}halt f(callvalue());",
        "uint x=callvalue();if(x==0){halt 7;}halt 100/x;", 5 => word(20), WRAPPER;
    tuple_wrapper: "fn f(uint x)->(uint a,uint b){return (x+1,x*2);}(uint a,uint b)=f(callvalue());halt a+b;",
        "uint x=callvalue();uint a=x+1;uint b=x*2;halt a+b;", 6 => word(19), WRAPPER;
    bytes_identity: "fn id(bytes x)->bytes{return x;}halt id(bytes(callvalue()));",
        "halt bytes(callvalue());", 33 => bytes(&word(33)), WRAPPER;
    array_length: "fn size(uint[] a)->uint{return len(a);}uint[] a=[1,callvalue(),7];halt size(a);",
        "uint[] a=[1,callvalue(),7];halt len(a);", 9 => word(3), WRAPPER;
    array_index: "fn at(uint[] a,uint i)->uint{return a[i];}uint[] a=[3,4,5];halt at(a,callvalue());",
        "uint[] a=[3,4,5];halt a[callvalue()];", 1 => word(4), WRAPPER;
    hash_wrapper: "fn hash(bytes x)->bytes{return keccak(x);}halt hash(bytes(callvalue()));",
        "halt keccak(bytes(callvalue()));", 13 => bytes(&Keccak256::digest(word(13))), WRAPPER;
    abi_wrapper: "fn pack(uint x)->bytes{return (uint256).encode(x);}halt pack(callvalue());",
        "halt (uint256).encode(callvalue());", 21 => bytes(&word(21)), WRAPPER;
}

fn chain(depth: usize, input: u128) {
    let mut src = String::from("fn f0(uint n)->uint{return n;}");
    for i in 1..=depth {
        src.push_str(&format!("fn f{i}(uint n)->uint{{return f{}(n);}}",i-1));
    }
    src.push_str(&format!("halt f{depth}(callvalue());"));
    equivalent(&src,"halt callvalue();",input,word(input),LEAF);
}

#[test]
fn forwarding_chain_has_bounded_overhead() {
    for depth in [1,4,16,32,64] { chain(depth,19); }
}

fn repeated(n: usize, input: u128) {
    let src = format!("fn inc(uint a)->uint{{return a+1;}}uint x=callvalue();{}halt x;","x=inc(x);".repeat(n));
    let direct = format!("uint x=callvalue();{}halt x;","x=x+1;".repeat(n));
    equivalent(&src,&direct,input,word(input+n as u128),LEAF);
}

#[test]
fn repeated_sites_have_no_per_call_frame_cost() {
    for n in [1,4,16,32] { repeated(n,5); }
}

fn loop_sum(n: u128) {
    let body = "uint s=0;uint i=callvalue();while{if(i==0){break;}s=EXPR;i=i-1;}halt s;";
    let helper = format!("fn add(uint x,uint y)->uint{{return x+y;}}{}",body.replace("EXPR","add(s,i)"));
    equivalent(&helper,&body.replace("EXPR","s+i"),n,word(n*(n+1)/2),LEAF);
}

#[test]
fn loop_overhead_does_not_scale_with_iterations() {
    for n in [0,1,4,16,32,64,128] { loop_sum(n); }
}

#[test]
fn two_leaf_helpers_in_loop() {
    let template = "uint i=0;uint s=0;while{if(i==callvalue()){break;}s=SUM;i=NEXT;}halt s;";
    let src = format!("fn sq(uint n)->uint{{return n*n;}}fn inc(uint n)->uint{{return n+1;}}{}",
        template.replace("SUM","s+sq(i)").replace("NEXT","inc(i)"));
    let direct = template.replace("SUM","s+i*i").replace("NEXT","i+1");
    equivalent(&src,&direct,32,word((0..32u128).map(|i|i*i).sum()),WRAPPER);
}

#[test]
fn imported_leaf_near_local_expression() {
    let source = "import math from 'math.mul';halt math.f(callvalue());";
    let code = linked(source,&[("math.mul","fn twice(uint x)->uint{return x*2;}export fn f(uint n)->uint{return twice(n)+1;}")]);
    let case = Case {name:"imported leaf".into(),source:source.into(),value:8,expected:word(17),
        native:vec![],hand:vec![],revert:false,calls:0};
    let (actual,effects) = fixture().env.measure(&case,"Mul",Some(&code));
    let (baseline,reference) = measure("halt callvalue()*2+1;",8,&case.expected);
    assert_eq!(effects,reference);
    within(source,Cost::read(&actual),baseline,LEAF);
}

#[test]
fn division_failure_near_direct_guard() {
    let src = "fn divBy(uint d)->uint{return 100/d;}halt divBy(callvalue());";
    let case = Case {name:"checked leaf".into(),source:src.into(),value:0,expected:vec![],
        native:vec![],hand:vec![],revert:true,calls:0};
    let env = &fixture().env;
    let (actual,effects) = env.measure(&case,"Mul",Some(&compile(src)));
    let (baseline,reference) = env.measure(&case,"direct",Some(&compile("halt 100/callvalue();")));
    assert_eq!(effects,reference);
    within(src,Cost::read(&actual),Cost::read(&baseline),LEAF);
}

fn shared_literal(size: usize, sites: usize) {
    let data: Vec<u8> = (0..size).map(|i|(i*73+19) as u8).collect();
    let declaration = format!("fn digest(uint n)->uint{{bytes b={};return uint(keccak(concat(b,bytes(n))));}}",literal(&data));
    let mut src = declaration;
    let mut expected = Vec::new();
    for i in 0..sites {
        src.push_str(&format!("if(callvalue()=={i}){{halt digest({i});}}"));
        expected.push(Keccak256::digest([data.clone(),word(i as u128)].concat()).to_vec());
    }
    src.push_str("revert;");
    let code = compile(&src);
    let cap = size+5500+sites*650;
    assert!(code.len()<=cap,"{sites} sites with {size} bytes: {} program bytes exceed {cap}",code.len());
    for i in [0,sites-1] {
        assert_eq!(execute(&code,i as u128),Returned(expected[i].clone()));
    }
    assert_eq!(execute(&code,sites as u128),Reverted(vec![]));
}

#[test]
fn large_shared_literal_has_bounded_program_size() {
    shared_literal(4096,12);
}

fn diamond(depth: usize) {
    let mut source = String::from("fn f0(uint n)->uint{return n+1;}");
    for i in 1..=depth {
        let prev=i-1;
        source.push_str(&format!("fn f{i}(uint n)->uint{{if(n%2==0){{return f{prev}(n+1);}}return f{prev}(n+3);}}"));
    }
    source.push_str(&format!("halt f{depth}(callvalue());"));
    let code=compile(&source);
    let cap=4000+depth*3000;
    assert!(code.len()<=cap,"depth {depth}: {} program bytes exceed {cap}",code.len());
    for input in [0u128,1,10,19] {
        let mut expected=input;
        for _ in 0..depth { expected+=if expected%2==0 {1} else {3}; }
        assert_eq!(execute(&code,input),Returned(word(expected+1)));
    }
}

#[test]
fn branching_call_graph_avoids_exponential_code_growth() {
    for depth in [4,8,12] { diamond(depth); }
}

#[test]
fn recursive_calls_keep_bounded_frame_growth() {
    let src = "fn inc(uint x)->uint{return x+1;}fn f(uint n)->uint{if(n==0){return 0;}return inc(f(n-1));}halt f(callvalue());";
    let direct = "fn f(uint n)->uint{if(n==0){return 0;}return f(n-1)+1;}halt f(callvalue());";
    for depth in [0,1,8,32] {
        equivalent(src,direct,depth,word(depth),[30000,25000,512,5000,7600,512]);
    }
}

#[test]
fn external_transfer_wrapper_preserves_effects_and_rollback() {
    let f = fixture();
    for name in ["transfer","rollback"] {
        let case = &f.cases[name];
        let exit = if case.revert {"revert;"} else {"halt result;"};
        let src = format!("import t from 'Asset.json';
            fn send(address token,uint amount)->uint{{
                (bool sent,bytes reply)=call(token,0,t.transfer(address,uint256).encode(caller(),amount));
                if(!sent){{revert;}}return uint(reply);
            }}uint result=send({:#x},callvalue());{exit}",f.env.asset);
        let code = linked(&src,&[("Asset.json",f.imports["Asset.json"].as_str())]);
        let (actual,effects)=f.env.measure(case,"wrapped",Some(&code));
        let (baseline,reference)=f.env.measure(case,"direct",Some(&linked(&case.source,&[("Asset.json",f.imports["Asset.json"].as_str())])));
        let (_,native)=f.env.measure(case,"Solidity",None);
        assert_eq!(effects,reference,"{name}");
        assert_eq!(effects,native,"{name}");
        within(name,Cost::read(&actual),Cost::read(&baseline),[110000,95000,1700,15000,29000,768]);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases:16, max_shrink_iters:12, failure_persistence:None, ..Default::default() })]

    #[test]
    fn affine_leaf_vs_expression(a in 1u128..1000, b in 0u128..1000, x in 0u128..100000) {
        let source=format!("fn f(uint n)->uint{{return n*{a}+{b};}}halt f(callvalue());");
        let direct=format!("halt callvalue()*{a}+{b};");
        equivalent(&source,&direct,x,word(x*a+b),LEAF);
    }

    #[test]
    fn forwarding_depth(depth in 1usize..33, x in 0u128..100000) {
        chain(depth,x);
    }

    #[test]
    fn leaf_site_count(n in 1usize..33, x in 0u128..100000) {
        repeated(n,x);
    }

    #[test]
    fn arbitrary_loop_trip_count(n in 0u128..97) {
        loop_sum(n);
    }

    #[test]
    fn arbitrary_shared_payload(size in 1024usize..4097, sites in 3usize..10) {
        shared_literal(size,sites);
    }

    #[test]
    fn branching_graph_size(depth in 2usize..11) {
        diamond(depth);
    }

    #[test]
    fn variable_arity(n in 1usize..9, x in 0u128..100000) {
        let params=(0..n).map(|i|format!("uint x{i}")).collect::<Vec<_>>().join(",");
        let args=vec!["callvalue()";n].join(",");
        let body=(0..n).map(|i|format!("x{i}")).collect::<Vec<_>>().join("+");
        let direct=format!("halt {};",vec!["callvalue()";n].join("+"));
        let src=format!("fn add({params})->uint{{return {body};}}halt add({args});");
        equivalent(&src,&direct,x,word(x*n as u128),LEAF);
    }
}
