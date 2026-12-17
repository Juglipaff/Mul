use super::*;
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
    baseline: BTreeMap<String,Cost>,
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
        let baseline = include_str!("../m14_1/m13.txt").lines().skip(1).map(|line| {
            let mut fields = line.split_ascii_whitespace();
            let name = fields.next().unwrap().to_owned();
            let cost = Cost(std::array::from_fn(|_| fields.next().unwrap().parse().unwrap()));
            assert!(fields.next().is_none());
            (name,cost)
        }).collect();
        Fixture {env,imports,cases,baseline}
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

    fn bound(self, name: &str, limits: [u64;6]) {
        let failures: Vec<_> = self.0.into_iter().zip(limits).enumerate().filter_map(|(i,(actual,max))| {
            (actual>max).then(|| format!("{} {actual} exceeds {max}",FIELDS[i]))
        }).collect();
        assert!(failures.is_empty(),"{name}: {}",failures.join(", "));
    }

    fn peak(self) -> u64 {
        self.0[5]
    }
}

fn measure(source: &str, value: u128, expected: u128) -> Cost {
    let case = Case {
        name: source.to_string(),source: source.to_string(),value,expected:word(expected),
        native:vec![],hand:vec![],revert:false,calls:0,
    };
    let code = compile(source);
    Cost::read(&fixture().env.measure(&case,"Mul",Some(&code)).0)
}

fn profile(name: &str) -> (Cost,Cost,Cost) {
    use mulc::{lexer::lex,parser::parse,sema::analyze,codegen::generate_typed};
    let f = fixture();
    let case = &f.cases[name];
    let ast = parse(&lex(&case.source).unwrap(),case.source.len()).unwrap();
    let typed = analyze(&ast,"main.mul",&f.imports).unwrap_or_else(|e| panic!("{name}: {e}"));
    let code = generate_typed(&typed).unwrap();
    let (actual,effects) = f.env.measure(case,"Mul",Some(&code));
    let (hand,reference) = f.env.measure(case,"handwritten",Some(&case.hand));
    let (_,native) = f.env.measure(case,"Solidity",None);
    assert_eq!(effects,reference,"{name} handwritten effects");
    assert_eq!(effects,native,"{name} Solidity effects");
    (Cost::read(&actual),f.baseline[name],Cost::read(&hand))
}

macro_rules! reductions {
    ($($test:ident: $case:literal;)+) => {$(
        #[test]
        fn $test() {
            let (current,baseline,_) = profile($case);
            let [tx,gas,size,calldata,steps,peak] = baseline.0;
            current.bound($case,[tx,gas*101/100,size*96/100,calldata*98/100,steps*101/100,peak*85/100]);
        }
    )+};
}

reductions! {
    hash_and_wrap: "hashBlob/32";
    slice_and_return: "middle/32";
    abi_tuple: "pair/32";
    array_mutation: "array_update/1";
    append_and_hash: "append_words/1";
    dynamic_array_encoding: "grow/1";
    token_read: "reads/1";
    token_transfer: "transfer";
    rollback: "rollback";
    read_then_transfer: "half";
    batch_submission: "batch/1";
    dynamic_swap: "swap_v2";
    tuple_swap: "swap_v3";
}

#[test]
fn direct_stack_expressions_remain_close_to_handwritten_v1() {
    for name in ["identity","affine","affine_folded"] {
        let (current,_,hand) = profile(name);
        let slack = [800,700,16,192,240,64];
        current.bound(name,std::array::from_fn(|i| hand.0[i]+slack[i]));
    }
}

fn growth(name: &str, small: Cost, large: Cost, allowed: u64) {
    assert!(large.peak()<=small.peak()+allowed,
        "{name}: peak frame bytes {} -> {}, allowed growth {allowed}",small.peak(),large.peak());
}

fn scoped(n: usize, value: u128) -> Cost {
    let body = "{uint tmp=callvalue();sum=sum+tmp;}".repeat(n);
    measure(&format!("uint sum=0;{body}halt sum;"),value,value*n as u128)
}

#[test]
fn expired_scalars_do_not_accumulate_in_memory() {
    growth("sibling scopes",scoped(2,7),scoped(64,7),128);
}

#[test]
fn scalar_scope_growth_pays_for_work_without_per_scope_storage() {
    let small = scoped(2,7);
    let large = scoped(66,7);
    let per_scope = [21_000,20_000,120,900,6_200];
    let mut limits = small.0;
    for (i,n) in per_scope.into_iter().enumerate() {
        limits[i] += n*64;
    }
    limits[5] = u64::MAX;
    large.bound("64 additional scalar scopes",limits);
}

fn repeated(body: &str, n: usize, input: u128, expected: u128) -> Cost {
    let source = format!("uint x=callvalue();{}halt x;",body.repeat(n));
    measure(&source,input,expected)
}

#[test]
fn payload_growth_does_not_include_expired_conversion_temporaries() {
    let body = "x=uint(bytes(x+1));";
    growth("word conversions",repeated(body,2,9,11),repeated(body,18,9,27),16*64+256);
}

#[test]
fn repeated_index_reads_need_no_additional_heap() {
    let sample = |n:usize| {
        let body = "x=x+a[callvalue()];".repeat(n);
        measure(&format!("uint[] a=[3,7,11];uint x=0;{body}halt x;"),1,n as u128*7)
    };
    growth("indexed reads",sample(2),sample(32),192);
}

#[test]
fn call_arguments_and_discarded_results_expire_at_statement_end() {
    let sample = |n:usize| {
        let body = "pair(x,x+1);".repeat(n);
        measure(&format!("fn pair(uint a,uint b)->(uint p,uint q){{return (b,a);}}
            uint x=callvalue();{body}halt x;"),7,7)
    };
    growth("discarded tuples",sample(2),sample(24),192);
}

#[test]
fn tuple_bindings_expire_together_at_scope_exit() {
    let sample = |n:usize| {
        let body = "{(uint a,uint b)=pair(callvalue());x=x+a+b;}".repeat(n);
        measure(&format!("fn pair(uint n)->(uint p,uint q){{return (n,n+1);}}
            uint x=0;{body}halt x;"),2,n as u128*5)
    };
    growth("tuple bindings",sample(2),sample(20),192);
}

fn skipped(body: &str, n: usize) -> Cost {
    let source = format!("uint x=callvalue();if(x==0){{{}}}halt x;",body.repeat(n));
    measure(&source,3,3)
}

fn cold_path(body: &str, n: usize) {
    let small = skipped(body,1);
    let large = skipped(body,n);
    let [_,gas,_,_,steps,peak] = small.0;
    large.bound("untaken branch",[u64::MAX,gas+500,u64::MAX,u64::MAX,steps+120,peak+192]);
}

macro_rules! skipped_work {
    ($($test:ident: $body:literal;)+) => {$(
        #[test]
        fn $test() {
            cold_path($body,12);
        }
    )+};
}

skipped_work! {
    untaken_arithmetic: "{uint a=x+1;uint b=a*3;x=b+1;}";
    untaken_blob_operations: "{bytes b=concat('prefix',bytes(x));x=len(slice(b,1,3));}";
    untaken_array_updates: "{uint[] a=[1,2,3];a[1]=x;push(a,x);pop(a);x=a[1];}";
    untaken_abi_conversion: "{bytes b=(uint256,bytes).encode(x,'abc');(uint n,bytes data)=(uint256,bytes).decode(b);x=n+len(data);}";
    untaken_external_calls: "{(bool ok,bytes b)=call(caller(),0,bytes(x));x=uint(ok)+len(b);}";
}

#[test]
fn recursive_frames_do_not_retain_expired_index_temporaries() {
    let sample = |n:usize| {
        let body = "sum=sum+a[0];".repeat(n);
        let source = format!("fn f(uint n)->uint{{if(n==0){{return 0;}}
            uint[] a=[n];uint sum=0;{body}return sum+f(n-1);}}halt f(callvalue());");
        measure(&source,8,n as u128*36)
    };
    growth("recursive saves",sample(1),sample(9),1024);
}

#[test]
fn fixed_loop_body_has_constant_non_heap_footprint() {
    let source = "uint[] a=[3,4];uint i=0;uint x=0;while{if(i==callvalue()){break;}
        uint y=a[i%2];i=i+1;if(y==3){continue;}x=x+y;}halt x;";
    growth("loop iterations",measure(source,2,4),measure(source,64,128),64);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 16, max_shrink_iters: 12, failure_persistence: None, ..Default::default() })]

    #[test]
    fn generated_disjoint_scopes_have_bounded_peak(
        n in 10usize..48, value in 0u128..1000
    ) {
        growth("generated scopes",scoped(1,value),scoped(n,value),128);
    }

    #[test]
    fn generated_cold_branches_scale_with_maximum_live_work(
        kinds in prop::collection::vec(0u8..4,3..10), copies in 3usize..7
    ) {
        let mut group = String::new();
        for kind in kinds {
            group.push_str(match kind {
                0 => "{uint t=x+1;x=t*2;}",
                1 => "{bytes b=bytes(x);x=uint(b);}",
                2 => "{uint[] a=[x,1];x=a[0];}",
                _ => "{bytes b=(uint256).encode(x);x=(uint256).decode(b);}",
            });
        }
        cold_path(&group,copies);
    }

    #[test]
    fn generated_wide_live_sets_pay_only_for_live_words(
        width in 2usize..25, rounds in 8usize..25
    ) {
        let sample = |n:usize| {
            let mut source = String::from("uint total=0;");
            for i in 0..width {
                source.push_str(&format!("uint v{i}=callvalue()+{i};"));
            }
            source.push_str(&"{uint t=callvalue();total=total+t;}".repeat(n));
            for i in 0..width {
                source.push_str(&format!("total=total+v{i};"));
            }
            source.push_str("halt total;");
            let w = width as u128;
            measure(&source,5,5*(w+n as u128)+w*(w-1)/2)
        };
        growth("live set",sample(1),sample(rounds),128);
    }
}
