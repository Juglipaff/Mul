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
        let errors = Cost::read(&actual).excess(limit);
        if !errors.is_empty() { failures.push(format!("{name}: {}",errors.join(", "))); }
        count+=1;
    }
    assert_eq!(count,88);
    assert_eq!(f.cases.len(),count);
    assert!(failures.is_empty(),"{}",failures.join("\n"));
}


const GROW: &str = "uint[] xs=uint[]();uint i=0;while{if(i==callvalue()){break;}
    push(xs,i);i=i+1;}halt xs;";
const APPEND: &str = "bytes b=0x;uint i=0;while{if(i==callvalue()){break;}
    b=concat(b,bytes(i));i=i+1;}halt b;";
const REPLACE: &str = "uint[] xs=[0,1,2,3,4,5,6,7];uint i=0;while{if(i==callvalue()){break;}
    xs[3]=i;i=i+1;}halt xs;";
const CHURN: &str = "uint[] xs=[7];uint i=0;uint sum=0;while{if(i==callvalue()){break;}
    push(xs,i);sum=sum+xs[1];pop(xs);i=i+1;}halt sum;";

fn range_words(n: u128) -> Vec<u8> {
    words(&(0..n).collect::<Vec<_>>())
}

fn range_bytes(n: u128) -> Vec<u8> {
    bytes(&(0..n).flat_map(word).collect::<Vec<_>>())
}

fn overwritten(n: u128) -> Vec<u8> {
    words(&[0,1,2,if n==0 {3} else {n-1},4,5,6,7])
}

fn sum(n: u128) -> Vec<u8> {
    word(n*n.saturating_sub(1)/2)
}

fn scaling(source: &str, expected: fn(u128)->Vec<u8>, n: u128, gas: u64, peak: u64) {
    let (base,_) = measure(source,0,&expected(0));
    let (actual,_) = measure(source,n,&expected(n));
    let count = n as u64;
    let execution = 24000+gas*count;
    within(source,actual,base,[execution,execution,0,0,execution/3,512+peak*count]);
}

#[test]
fn growth_has_bounded_cost_per_new_word() {
    for n in [1,8,16,32,64,96] { scaling(GROW,range_words,n,65000,192); }
}

#[test]
fn byte_append_has_bounded_cost_per_word() {
    for n in [1,8,16,32,64,96] { scaling(APPEND,range_bytes,n,72000,192); }
}

#[test]
fn overwrites_have_bounded_live_storage() {
    for n in [1,8,16,32,64] { scaling(REPLACE,overwritten,n,65000,0); }
}

#[test]
fn push_pop_pairs_have_bounded_live_storage() {
    for n in [1,8,16,32,64] { scaling(CHURN,sum,n,135000,0); }
}

fn update_cost(len: usize, rounds: u128) {
    let mut items: Vec<_> = (0..len as u128).collect();
    let source = format!("uint[] a={};uint i=0;while{{if(i==callvalue()){{break;}}
        a[i%len(a)]=i+17;i=i+1;}}halt a;",array(&items));
    let (base,_) = measure(&source,0,&words(&items));
    for i in 0..rounds { items[i as usize%len]=i+17; }
    let (actual,_) = measure(&source,rounds,&words(&items));
    let gas = 25000+rounds as u64*85000;
    within(&source,actual,base,[gas,gas,0,0,gas/3,512]);
}

#[test]
fn write_cost_does_not_scale_with_array_length() {
    for n in [1,4,16,32,64,128] { update_cost(n,16); }
}

#[test]
fn growing_with_one_live_snapshot_keeps_old_payload() {
    let src = "uint[] a=[8,9];uint[] old=a;uint i=0;while{if(i==callvalue()){break;}
        push(a,i);i=i+1;}halt concat(old,a);";
    scaling(src,|n|words(&[vec![8,9,8,9],(0..n).collect()].concat()),48,75000,224);
}

#[test]
fn two_independent_accumulators_grow_linearly() {
    let src = "uint[] a=uint[]();uint[] b=uint[]();uint i=0;while{if(i==callvalue()){break;}
        push(a,i);push(b,i+1);i=i+1;}halt concat(a,b);";
    scaling(src,|n|words(&(0..n).chain(1..=n).collect::<Vec<_>>()),48,120000,416);
}

#[test]
fn pop_does_not_copy_each_remaining_prefix() {
    let mut xs: Vec<_> = (0..64).collect();
    let src = format!("uint[] a={};uint i=0;while{{if(i==callvalue()){{break;}}pop(a);i=i+1;}}halt a;",array(&xs));
    let (base,_) = measure(&src,0,&words(&xs));
    xs.truncate(8);
    let (actual,_) = measure(&src,56,&words(&xs));
    within(&src,actual,base,[3500000,3500000,0,0,1060000,512]);
}

fn literal_cost(xs: &[u128]) {
    let src = format!("uint[] a={};halt a;",array(xs));
    let cap = 2500+xs.len() as u64*40;
    let gas = 175000+xs.len() as u64*3000;
    let limit = Cost([21000+gas+cap*16+1000,gas,cap,cap*16+1000,gas/3,1536+xs.len() as u64*128]);
    let (actual,_) = measure(&src,0,&words(xs));
    within(&src,actual,limit,[0;6]);
}

#[test]
fn literal_construction_has_small_marginal_cost() {
    for n in [1,8,16,32,64,128] { literal_cost(&(0..n).collect::<Vec<_>>()); }
}

fn middle(data: &[u8]) {
    let start = data.len()/4;
    let n = data.len()/2;
    let src = format!("bytes b={};halt slice(b,{start},{n});",literal(data));
    let case = Case {name:"middle".into(),source:src.clone(),value:0,
        expected:bytes(&data[start..start+n]),native:vec![],hand:hand::blob("middle",data),revert:false,calls:0};
    let env = &fixture().env;
    let (manual,reference) = env.measure(&case,"handwritten",Some(&case.hand));
    let (actual,effects) = env.measure(&case,"Mul",Some(&compile(&src)));
    assert_eq!(effects,reference);
    within(&src,Cost::read(&actual),Cost::read(&manual),[36000,30000,512,6000,9200,512]);
}

#[test]
fn middle_slice_near_handwritten_cost() {
    for n in [0,1,19,20,31,32,33,63,64,65,256,1024,4096] {
        middle(&(0..n).map(|i|(i*73+19) as u8).collect::<Vec<_>>());
    }
}

const IDENTITY: [u64;6] = [9000,7200,144,1800,2200,224];

#[test]
fn full_byte_slice_near_identity() {
    equivalent("bytes b=bytes(callvalue());halt slice(b,0,len(b));",
        "bytes b=bytes(callvalue());halt b;",42,bytes(&word(42)),IDENTITY);
}

#[test]
fn empty_byte_concat_near_identity() {
    for expr in ["concat(b,0x)","concat(0x,b)"] {
        equivalent(&format!("bytes b=bytes(callvalue());halt {expr};"),
            "bytes b=bytes(callvalue());halt b;",33,bytes(&word(33)),IDENTITY);
    }
}

#[test]
fn empty_array_concat_near_identity() {
    for expr in ["concat(a,uint[]())","concat(uint[](),a)"] {
        equivalent(&format!("uint[] a=[1,callvalue()];halt {expr};"),
            "uint[] a=[1,callvalue()];halt a;",9,words(&[1,9]),IDENTITY);
    }
}

#[test]
fn full_array_slice_near_identity() {
    equivalent("uint[] a=[callvalue(),2,3];halt slice(a,0,len(a));",
        "uint[] a=[callvalue(),2,3];halt a;",17,words(&[17,2,3]),IDENTITY);
}

#[test]
fn adjacent_slices_reassemble_original() {
    equivalent("bytes b=bytes(callvalue());halt concat(slice(b,0,11),slice(b,11,21));",
        "bytes b=bytes(callvalue());halt b;",19,bytes(&word(19)),[42000,35000,650,7000,10500,448]);
}

#[test]
fn nested_constant_ranges_near_single_slice() {
    equivalent("bytes b=bytes(callvalue());halt slice(slice(b,4,28),20,8);",
        "bytes b=bytes(callvalue());halt slice(b,24,8);",123,bytes(&word(123)[24..]),IDENTITY);
}

#[test]
fn late_bounds_failure_rolls_back_transfer() {
    let env = &fixture().env;
    let src = format!("address token={:#x};uint[] a=[1,2];pop(a);
        (bool ok,bytes reply)=call(token,0,concat(0xa9059cbb,(address,uint256).encode(caller(),7)));
        if(!ok){{revert 'failed';}}a[callvalue()]=9;halt a;",env.asset);
    let code = compile(&src);
    for (value,expected,revert) in [(0,words(&[9]),false),(1,vec![],true)] {
        let case = Case {name:"transfer then write".into(),source:src.clone(),value,expected,
            native:vec![],hand:vec![],revert,calls:1};
        let (metrics,_) = env.measure(&case,"Mul",Some(&code));
        assert_eq!(metrics["logs"].as_u64(),Some(if revert {0} else {1}));
        if !revert { assert!(metrics["storage_changes"].as_u64().unwrap()>0); }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases:16, max_shrink_iters:12, failure_persistence:None, ..Default::default() })]

    #[test]
    fn arbitrary_growth(n in 1u128..65) {
        scaling(GROW,range_words,n,65000,192);
    }

    #[test]
    fn arbitrary_byte_append(n in 1u128..65) {
        scaling(APPEND,range_bytes,n,72000,192);
    }

    #[test]
    fn arbitrary_overwrites(len in 1usize..65, rounds in 1u128..33) {
        update_cost(len,rounds);
    }

    #[test]
    fn arbitrary_push_pop_cycles(n in 1u128..49) {
        scaling(CHURN,sum,n,135000,0);
    }

    #[test]
    fn arbitrary_literals(xs in prop::collection::vec(any::<u128>(),1..65)) {
        literal_cost(&xs);
    }

    #[test]
    fn arbitrary_slice_vs_handwritten(data in prop::collection::vec(any::<u8>(),0..1025)) {
        middle(&data);
    }

    #[test]
    fn arbitrary_identity_concat(v in 0u128..100000, left in any::<bool>()) {
        let expr = if left {"concat(0x,b)"} else {"concat(b,0x)"};
        equivalent(&format!("bytes b=bytes(callvalue());halt {expr};"),
            "bytes b=bytes(callvalue());halt b;",v,bytes(&word(v)),IDENTITY);
    }
}
