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
            "array_literal" => 40,
            "reads" | "transfer" | "half" | "rollback" => 30,
            "batch" | "swap_v2" | "swap_v3" => 20,
            "grow" | "array_update" => 10,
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

const WORD: [u64;6] = [6000,4800,96,1200,1450,192];
const PAIR: [u64;6] = [48000,40000,700,8000,12000,768];
const ARRAY: [u64;6] = [72000,60000,1100,12000,18000,1024];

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

fn handwritten(source: &str, value: u128, expected: Vec<u8>, tape: Vec<u8>, allowance: [u64;6]) {
    let case = Case { name:source.into(),source:source.into(),value,expected,
        native:vec![],hand:tape,revert:false,calls:0 };
    let env = &fixture().env;
    let (manual,reference) = env.measure(&case,"handwritten",Some(&case.hand));
    let (actual,effects) = env.measure(&case,"Mul",Some(&compile(source)));
    assert_eq!(effects,reference,"{source}");
    within(source,Cost::read(&actual),Cost::read(&manual),allowance);
}

fn pair_cost(data: &[u8], value: u128) {
    let src = format!("bytes b={};halt (uint256,bytes).encode(callvalue(),b);",literal(data));
    handwritten(&src,value,bytes(&encode(&[num(value),blob(data)])),hand::blob("pair",data),PAIR);
}

#[test]
fn runtime_word_near_direct_multicall_return() {
    let tape = [vec![0,0,0,0,4],32u32.to_le_bytes().to_vec(),vec![22,0,0,0,0,8],
        0u32.to_be_bytes().to_vec(),36u32.to_be_bytes().to_vec(),vec![2]].concat();
    handwritten("halt (uint256).encode(callvalue());",9,bytes(&word(9)),tape,WORD);
}

#[test]
fn constant_static_encoding_near_literal_cost() {
    let raw = encode(&[num(17),Token::Bool(true),Token::FixedBytes(vec![1,2,3])]);
    equivalent("halt (uint256,bool,bytes3).encode(17,true,0x010203);",
        &format!("halt {};",literal(&raw)),0,bytes(&raw),WORD);
}

#[test]
fn constant_dynamic_encoding_near_literal_cost() {
    let raw = encode(&[blob(b"hello"),num(42),blob(&[])]);
    equivalent("halt (bytes,uint256,bytes).encode('hello',42,0x);",
        &format!("halt {};",literal(&raw)),0,bytes(&raw),WORD);
}

#[test]
fn constant_dynamic_decode_near_literal_cost() {
    let raw = encode(&[num(99),blob(b"result")]);
    equivalent(&format!("(uint n,bytes b)=(uint256,bytes).decode({});halt b;",literal(&raw)),
        "halt 'result';",0,bytes(b"result"),WORD);
}

#[test]
fn runtime_word_decode_near_identity() {
    equivalent("uint n=(uint256).decode(bytes(callvalue()));halt n;","halt callvalue();",13,word(13),WORD);
}

#[test]
fn static_round_trip_near_direct_sum() {
    equivalent("bytes b=(uint256,uint256).encode(callvalue(),3);(uint x,uint y)=(uint256,uint256).decode(b);halt x+y;",
        "halt callvalue()+3;",13,word(16),WORD);
}

#[test]
fn dynamic_round_trip_near_direct_payload() {
    equivalent("bytes b=(uint256,bytes).encode(42,bytes(callvalue()));(uint x,bytes y)=(uint256,bytes).decode(b);halt y;",
        "halt bytes(callvalue());",37,bytes(&word(37)),PAIR);
}

#[test]
fn hash_static_arguments_near_direct_hash() {
    equivalent("halt keccak((uint256,uint256).encode(callvalue(),9));",
        "halt keccak(concat(bytes(callvalue()),bytes(uint(9))));",8,
        bytes(&Keccak256::digest(encode(&[num(8),num(9)]))),WORD);
}

#[test]
fn known_encoded_length_near_constant() {
    equivalent("halt len((bytes,uint256).encode(bytes(callvalue()),callvalue()));","halt 128;",17,word(128),WORD);
}

#[test]
fn static_field_extraction_near_direct_return() {
    equivalent("halt slice((uint256,uint256,bytes).encode(42,callvalue(),'abc'),32,32);",
        "halt bytes(callvalue());",77,bytes(&word(77)),WORD);
}

#[test]
fn payload_size_does_not_multiply_memory_or_program_size() {
    for size in [0,1,31,32,33,63,64,65,256,1024,4096] {
        pair_cost(&vec![0xab;size],19);
    }
}

fn static_slots(n: usize, value: u128) {
    let types = vec!["uint256";n].join(",");
    let inputs = vec!["callvalue()";n].join(",");
    let source = format!("halt ({types}).encode({inputs});");
    let size = (32*n) as u32;
    let tape = [vec![0,0,0,0,4],size.to_le_bytes().to_vec(),vec![22;n],vec![0,0,0,0,8],
        0u32.to_be_bytes().to_vec(),(size+4).to_be_bytes().to_vec(),vec![2]].concat();
    let marginal = [1700,1400,24,300,420,64];
    let allowance = std::array::from_fn(|i| WORD[i]+marginal[i]*(n-1) as u64);
    handwritten(&source,value,bytes(&word(value).repeat(n)),tape,allowance);
}

#[test]
fn marginal_static_slot_cost() {
    for n in [2,4,8,16,32] { static_slots(n,17); }
}

fn array_costs(n: usize, value: u128, decoding: bool) {
    let raw = encode(&[Token::Array(vec![num(value);n])]);
    let packed = sequence(&vec![word(value);n]);
    let allowance = std::array::from_fn(|i| ARRAY[i]+[1200,1000,8,144,300,96][i]*n as u64);
    if decoding {
        let prefix = format!("bytes b=concat(bytes(callvalue()),{});",literal(&raw[32..]));
        let source = format!("{prefix}uint[] xs=(uint256[]).decode(b);halt xs;");
        let (actual,effects) = measure(&source,32,&packed);
        let (control,reference) = measure(&format!("{prefix}halt b;"),32,&bytes(&raw));
        assert_eq!(effects,reference);
        within(&source,actual,control,allowance);
    } else {
        let init = if n==0 { "uint[]()".into() } else { format!("[{}]",vec!["callvalue()";n].join(",")) };
        let prefix = format!("uint[] xs={init};");
        let source = format!("{prefix}halt (uint256[]).encode(xs);");
        let (actual,effects) = measure(&source,value,&bytes(&raw));
        let (control,reference) = measure(&format!("{prefix}halt xs;"),value,&packed);
        assert_eq!(effects,reference);
        within(&source,actual,control,allowance);
    }
}

#[test]
fn contiguous_array_encode_overhead() {
    for n in [0,1,4,16,32,64] { array_costs(n,9,false); }
}

#[test]
fn contiguous_array_decode_overhead() {
    for n in [0,1,4,16,32,64] { array_costs(n,9,true); }
}

#[test]
fn late_decode_failure_rolls_back_transaction() {
    let env = &fixture().env;
    let src = format!("address asset={:#x};
        (bool ok,bytes reply)=call(asset,0,concat(0xa9059cbb,(address,uint256).encode(caller(),7)));
        if(!ok){{revert 'transfer';}}
        bytes data=concat(bytes(uint(42)),bytes(callvalue()));
        (uint amount,bool flag)=(uint256,bool).decode(data);halt amount;",env.asset);
    let code = compile(&src);
    for (value,expected,revert) in [(1,word(42),false),(2,vec![],true)] {
        let case = Case {name:"transfer then decode".into(),source:src.clone(),value,expected,revert,
            native:vec![],hand:vec![],calls:1};
        let (metrics,_) = env.measure(&case,"Mul",Some(&code));
        assert_eq!(metrics["logs"].as_u64(),Some(if revert {0} else {1}));
        if !revert { assert!(metrics["storage_changes"].as_u64().unwrap()>0); }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases:16, max_shrink_iters:12, failure_persistence:None, ..Default::default() })]

    #[test]
    fn arbitrary_pair_vs_handwritten(data in prop::collection::vec(any::<u8>(),0..513), v in 0u128..100000) {
        pair_cost(&data,v);
    }

    #[test]
    fn arbitrary_static_arity(n in 1usize..25, v in 0u128..100000) {
        static_slots(n,v);
    }

    #[test]
    fn arbitrary_array_encode(n in 0usize..33, v in 0u128..100000) {
        array_costs(n,v,false);
    }

    #[test]
    fn arbitrary_array_decode(n in 0usize..33, v in any::<u128>()) {
        array_costs(n,v,true);
    }

    #[test]
    fn arbitrary_bytes_round_trip(data in prop::collection::vec(any::<u8>(),0..257)) {
        let prefix = format!("bytes seed={};bytes b=concat(seed,bytes(callvalue()));",literal(&data));
        equivalent(&format!("{prefix}bytes x=(bytes).decode((bytes).encode(b));halt x;"),
            &format!("{prefix}halt b;"),7,bytes(&[data,word(7)].concat()),PAIR);
    }
}
