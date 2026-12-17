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

fn compare(control: &str, proven: &str, input: u128, expected: Vec<u8>, delta: [i64;6]) {
    let (baseline,reference) = measure(control,input,&expected);
    let (actual,effects) = measure(proven,input,&expected);
    assert_eq!(effects,reference,"effects changed for {proven}");
    let limit = Cost(std::array::from_fn(|i| baseline.0[i].saturating_add_signed(delta[i])));
    let issues = actual.excess(limit);
    assert!(issues.is_empty(),"{}\ncontrol {baseline:?}: {control}\ncandidate {actual:?}: {proven}",issues.join(", "));
}

const ONE_CHECK: [i64;6] = [-3000,-2400,-48,-224,-600,64];
const NEAR_UNCHECKED: [i64;6] = [900,700,16,192,220,64];

fn savings(template: &str, unknown: &str, proven: &str, value: u128, expected: Vec<u8>) {
    assert!(template.contains('$'));
    compare(&template.replace('$',unknown),&template.replace('$',proven),value,expected,ONE_CHECK);
}

macro_rules! cheaper {
    ($($name:ident: $template:literal, $unknown:literal, $proven:literal, $input:expr => $expected:expr;)+) => {$(
        #[test]
        fn $name() {
            savings($template,$unknown,$proven,$input,$expected);
        }
    )+};
}

cheaper! {
    fixed_read: "uint[3] a=[7,11,13];halt a[$];", "callvalue()", "1", 1 => word(11);
    folded_fixed_read: "uint[3] a=[7,11,13];halt a[$];", "callvalue()", "1+1", 2 => word(13);
    fixed_write: "uint[3] a=[7,11,13];a[$]=21;halt a[1];", "callvalue()", "1", 1 => word(21);
    literal_dynamic_array: "uint[] a=[7,11,13];halt a[$];", "callvalue()", "0", 0 => word(7);
    local_constant_index: "uint[] a=[7,11,13];uint i=$;halt a[i];", "callvalue()", "2", 2 => word(13);
    fixed_parameter: "fn at(uint[2] xs)->uint{return xs[$];}uint[2] a=[17,19];halt at(a);", "callvalue()", "1", 1 => word(19);
    known_after_push: "uint[] a=uint[]();push(a,77);halt a[$];", "callvalue()", "0", 0 => word(77);
    slice_text: "halt slice('abcd',$,2);", "callvalue()", "1", 1 => bytes(b"bc");
    slice_at_end: "halt slice('abcd',$,0);", "callvalue()", "4", 4 => bytes(b"");
    slice_fixed_array: "uint[3] a=[7,11,13];uint[] b=slice(a,$,2);halt b[0];", "callvalue()", "1", 1 => word(11);
    slice_known_word: "halt slice(bytes(callvalue()),1,$);", "callvalue()", "31", 31 => bytes(&word(31)[1..]);
    explicit_bound: "uint[] a=[7,11,13];uint i=callvalue();if(i$len(a)){revert;}halt a[i];", ">", ">=", 1 => word(11);
    repeated_index: "uint[] a=[7,11,13];uint i=callvalue();uint j=gasprice();halt a[i]+a[$]+j;", "j", "i", 0 => word(14);
    read_proves_write: "uint[] a=[7,11,13];uint i=callvalue();uint j=gasprice();uint v=a[i];a[$]=v+1;halt a[0]+j;", "j", "i", 0 => word(8);
    checked_slice_twice: "uint i=callvalue();uint j=gasprice();bytes b='abcd';bytes x=slice(b,i,2);halt concat(concat(x,slice(b,$,2)),bytes(j));",
        "j", "i", 0 => bytes(&[b"abab".to_vec(),word(0)].concat());
    checked_cast_twice: "bytes a=slice(bytes(uint(7)),0,callvalue());bytes b=slice(bytes(uint(7)),0,callvalue()+gasprice());uint x=uint(a);halt x+uint($)+len(b);",
        "b", "a", 32 => word(46);
    explicit_cast_width: "bytes b=slice(concat(bytes(uint(42)),'x'),0,callvalue());if(len(b)$){halt uint(b);}revert;",
        ">31", "==32", 32 => word(42);
    explicit_salt_width: "bytes s=slice(concat(bytes(uint(1)),'x'),0,callvalue());if(len(s)$){(bool ok,address a)=create2(s,0,0x60015ff3);halt ok;}revert;",
        ">31", "==32", 32 => vec![1];
    fixed_bytes_slot: "bytes b=slice('abcd',0,callvalue());if(len(b)$){halt (bytes2).encode(b);}revert;",
        ">1", "==2", 2 => bytes(&[b"ab".to_vec(),vec![0;30]].concat());
    unsigned_guard: "uint x=callvalue();if(x<$){halt (uint8).encode(x);}revert;", "257", "256", 255 => bytes(&word(255));
    repeated_narrowing: "uint a=callvalue();uint b=gasprice();bytes first=(uint8).encode(a);halt concat(first,(uint8,uint256).encode($,b));",
        "b", "a", 0 => bytes(&[0;96]);
}

macro_rules! comparable {
    ($($name:ident: $template:literal, $control:literal, $proven:literal, $input:expr => $expected:expr;)+) => {$(
        #[test]
        fn $name() {
            compare(&$template.replace('$',$control),&$template.replace('$',$proven),$input,$expected,NEAR_UNCHECKED);
        }
    )+};
}

comparable! {
    divisor_nonzero_after_exit: "uint d=callvalue();if(d==0){revert 'zero';}halt 90$d;", "*", "/", 1 => word(90);
    divisor_in_true_arm: "uint d=callvalue();if(d!=0){halt 90$d;}halt 0;", "*", "/", 1 => word(90);
    divisor_in_false_arm: "uint d=callvalue();if(d==0){halt 0;}else{halt 90$d;}", "*", "/", 1 => word(90);
    divisor_in_conjunction: "uint d=callvalue();halt d!=0 && 90$d>1;", "*", "/", 1 => vec![1];
    divisor_in_disjunction: "uint d=callvalue();halt d==0 || 90$d>1;", "*", "/", 1 => vec![1];
    divisor_after_first_division: "uint d=callvalue();uint x=12/d;halt x+90$d;", "*", "/", 1 => word(102);
    divisor_after_remainder: "uint d=callvalue();uint x=12%d;halt x+90$d;", "*", "/", 1 => word(90);
    signed_nonzero: "sint d=sint(callvalue());if(d==0){revert;}halt sint(9)$d;", "*", "/", 1 => word(9);
    signed_remainder: "sint d=sint(callvalue());if(d==0){revert;}halt sint(0)$d;", "*", "%", 1 => word(0);
    nonzero_bit_mask: "uint d=callvalue()|1;halt 9$d;", "*", "/", 0 => word(9);
    unsigned_literal: "halt ($).encode(255);", "uint256", "uint8", 3 => bytes(&word(255));
    signed_literal: "halt ($).encode(-128);", "int256", "int8", 0 => bytes(&[vec![255;31],vec![128]].concat());
    unsigned_bit_mask: "halt ($).encode(callvalue()&255);", "uint256", "uint8", 511 => bytes(&word(255));
    bounded_remainder: "halt ($).encode(callvalue()%256);", "uint256", "uint8", 300 => bytes(&word(44));
    bool_range: "uint n=uint(callvalue()>0);halt ($).encode(n);", "uint256", "uint8", 1 => bytes(&word(1));
    uint_widened_from_decode: "uint x=(uint8).decode(bytes(callvalue()));halt ($).encode(x);", "uint256", "uint16", 255 => bytes(&word(255));
    fixed_array_literals: "uint[3] a=[1,2,3];halt ($[3]).encode(a);", "uint256", "uint8", 0 => bytes(&[word(1),word(2),word(3)].concat());
    repeated_typed_values: "uint x=callvalue()&255;halt ($,$,$).encode(x,x,x);", "uint256", "uint8", 42 => bytes(&[word(42),word(42),word(42)].concat());
}

#[test]
fn typed_address_and_boolean_need_no_encoding_range_checks() {
    let expected = bytes(&encode(&[address(Address::from(runtime::USER)),Token::Bool(true)]));
    compare("address a=caller();bool b=callvalue()>0;halt (uint256,uint256).encode(uint(a),uint(b));",
        "address a=caller();bool b=callvalue()>0;halt (address,bool).encode(a,b);",1,expected,NEAR_UNCHECKED);
}

#[test]
fn invariant_guard_cost_does_not_grow_per_iteration() {
    let template = "uint d=callvalue();if(d==0){revert;}uint s=0;uint i=0;
        while{if(i==N){break;}s=s+90$d;i=i+1;}halt s;";
    let sample = |op:&str,n:u128| {
        measure(&template.replace('$',op).replace('N',&n.to_string()),1,&word(90*n)).0
    };
    let slope = |op:&str| {
        let a = sample(op,1);
        let b = sample(op,25);
        [1,4].map(|i| b.0[i].saturating_sub(a.0[i]))
    };
    let [gas,steps] = slope("/");
    let [base_gas,base_steps] = slope("*");
    assert!(gas<=base_gas+24*200,"extra execution gas over 24 iterations: {}",gas.saturating_sub(base_gas));
    assert!(steps<=base_steps+24*64,"extra EVM steps over 24 iterations: {}",steps.saturating_sub(base_steps));
}

#[test]
fn checked_transfer_rolls_back_if_a_later_value_fails() {
    let f = fixture();
    let src = format!("address asset={:#x};uint n=callvalue();bytes first=(uint8).encode(n);
        (bool ok,bytes reply)=call(asset,0,concat(0xa9059cbb,(address,uint256).encode(caller(),n)));
        if(!ok){{revert 'transfer';}}n=n+1;halt (uint8).encode(n);",f.env.asset);
    let code = compile(&src);
    for (value,expected,revert) in [(254,bytes(&word(255)),false),(255,vec![],true)] {
        let case = Case {name:"transfer then narrow".into(),source:src.clone(),value,expected,revert,
            native:vec![],hand:vec![],calls:1};
        let (metrics,_) = f.env.measure(&case,"Mul",Some(&code));
        assert_eq!(metrics["logs"].as_u64(),Some(if revert {0} else {1}));
        if !revert { assert!(metrics["storage_changes"].as_u64().unwrap()>0); }
    }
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
        let mut limit = Cost(baseline.0.map(|n| n+n.div_ceil(100)));
        if matches!(name,"divide"|"divide_zero"|"identity"|"affine") {
            let hand = Cost::read(&manual);
            let slack = [1800,1400,32,384,450,96];
            limit = Cost(std::array::from_fn(|i|hand.0[i]+slack[i]));
        }
        let errors = Cost::read(&actual).excess(limit);
        if !errors.is_empty() { failures.push(format!("{name}: {}",errors.join(", "))); }
        count+=1;
    }
    assert_eq!(count,88);
    assert_eq!(f.cases.len(),count);
    assert!(failures.is_empty(),"{}",failures.join("\n"));
}

#[test]
fn known_width_cast_costs_less_than_untrusted_payload() {
    for (source,width,value) in [
        ("uint(b)",32,word(1)),
        ("sint(b)",32,word(1)),
        ("address(b)",20,runtime::USER.to_vec()),
        ("bool(b)",1,vec![1]),
    ] {
        let payload = literal(&[value.clone(),vec![3]].concat());
        let template = format!("bytes b=slice({payload},0,callvalue());if(len(b)$){{halt {source};}}revert;");
        savings(&template,&format!(">{}",width-1),&format!("=={width}"),width,value);
    }
}

#[test]
fn checked_path_after_mutation_requires_fresh_validation() {
    let src = "uint[] a=[7,11];uint i=callvalue();uint x=a[i];pop(a);halt x+a[i];";
    let code = compile(src);
    for (value,expected,revert) in [(0,word(14),false),(1,vec![],true),(2,vec![],true)] {
        let case = Case {name:"pop then access".into(),source:src.into(),value,expected,revert,
            native:vec![],hand:vec![],calls:0};
        fixture().env.measure(&case,"Mul",Some(&code));
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 20, max_shrink_iters: 12, failure_persistence: None, ..Default::default() })]

    #[test]
    fn generated_literal_widths_cost_like_full_words(
        width in 1usize..16, value in any::<u128>()
    ) {
        let bits = width*8;
        let n = value & ((1u128<<bits)-1);
        let control = format!("halt (uint256).encode({n});");
        let proven = format!("halt (uint{bits}).encode({n});");
        compare(&control,&proven,0,bytes(&word(n)),NEAR_UNCHECKED);
    }

    #[test]
    fn generated_constant_indices_save_bounds_work(
        xs in prop::collection::vec(any::<u16>(),1..13), seed in any::<u8>()
    ) {
        let i = seed as usize%xs.len();
        let items = xs.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
        let template = format!("uint[{}] a=[{items}];halt a[$];",xs.len());
        savings(&template,"callvalue()",&i.to_string(),i as u128,word(xs[i].into()));
    }

    #[test]
    fn generated_constant_slices_save_bounds_work(
        raw in prop::collection::vec(any::<u8>(),1..64), seed in any::<u8>(), count in any::<u8>()
    ) {
        let start = seed as usize%(raw.len()+1);
        let n = count as usize%(raw.len()-start+1);
        let template = format!("bytes data={};halt slice(data,$,{n});",literal(&raw));
        savings(&template,"callvalue()",&start.to_string(),start as u128,bytes(&raw[start..start+n]));
    }

    #[test]
    fn repeated_division_cost_scales_like_unchecked_arithmetic(
        terms in prop::collection::vec(1u16..5000,2..13)
    ) {
        let template = terms.iter().map(|n| format!("{n}$d")).collect::<Vec<_>>().join("+");
        let src = format!("uint d=callvalue();if(d==0){{revert;}}halt {template};");
        let sum = terms.iter().map(|n|u128::from(*n)).sum();
        let n = terms.len() as i64;
        compare(&src.replace('$',"*"),&src.replace('$',"/"),1,word(sum),
            [500+180*n,400+150*n,16,192,150+50*n,64]);
    }

    #[test]
    fn repeated_narrow_slots_do_not_add_per_field_guards(
        n in 2usize..10, input in 0u128..10000
    ) {
        let types = vec!["$";n].join(",");
        let args = vec!["x";n].join(",");
        let src = format!("uint x=callvalue()&255;halt ({types}).encode({args});");
        compare(&src.replace('$',"uint256"),&src.replace('$',"uint8"),input,
            bytes(&word(input&255).repeat(n)),NEAR_UNCHECKED);
    }
}

macro_rules! removable {
    ($($name:ident: $dead:literal;)+) => {$(
        #[test]
        fn $name() {
            compare("halt callvalue();",concat!($dead,"halt callvalue();"),9,word(9),[0;6]);
        }
    )+};
}

removable! {
    unused_round_trip_word: "uint unused=uint(bytes(callvalue()));";
    unused_round_trip_signed: "sint unused=sint(bytes(-sint(callvalue())));";
    unused_round_trip_address: "address unused=address(bytes(caller()));";
    unused_round_trip_bool: "bool unused=bool(bytes(callvalue()>0));";
    unused_hash_as_word: "uint unused=uint(keccak(bytes(callvalue())));";
    unused_fixed_read: "uint[2] a=[callvalue(),9];uint unused=a[1];";
    unused_literal_slice: "slice('abc',1,2);";
    unused_fixed_array_slice: "uint[2] a=[callvalue(),9];slice(a,0,2);";
    unused_known_length_concat: "bytes a=concat(bytes(caller()),0x000102030405060708090a0b);uint unused=uint(a);";
    unused_narrow_encoding: "bytes unused=(uint8).encode(255);";
    unused_fixed_bytes_encoding: "bytes unused=(bytes32).encode(bytes(callvalue()));";
    unused_typed_encoding: "bytes unused=(bool,address).encode(callvalue()>0,caller());";
}

#[test]
fn discarded_repeated_check_preserves_first_failure_at_no_extra_cost() {
    let clean = "uint d=callvalue();uint x=42/d;halt x;";
    let extra = "uint d=callvalue();uint x=42/d;uint unused=9%d;halt x;";
    for (value,expected,revert) in [(0,vec![],true),(7,word(6),false)] {
        let case = Case {name:"discarded remainder".into(),source:extra.into(),value,expected,revert,
            native:vec![],hand:vec![],calls:0};
        let f = fixture();
        let (baseline,reference) = f.env.measure(&case,"first check",Some(&compile(clean)));
        let (actual,effects) = f.env.measure(&case,"repeated check",Some(&compile(extra)));
        assert_eq!(effects,reference);
        let errors = Cost::read(&actual).excess(Cost::read(&baseline));
        assert!(errors.is_empty(),"callvalue={value}: {}",errors.join(", "));
    }
}

#[test]
fn proven_pop_requires_less_work_than_possibly_empty_pop() {
    let template = "uint[] a=uint[]();if(callvalue()>0){push(a,7);}
        if(len(a)$){pop(a);halt len(a);}revert;";
    savings(template,"<2",">0",1,word(0));
}

#[test]
fn propagated_width_reaches_create2_without_changing_address() {
    let template = "bytes s=slice(concat(bytes(uint(1)),'x'),0,callvalue());
        if(len(s)$){(bool ok,address a)=create2(s,0,0x60015ff3);if(!ok){revert;}halt a;}revert;";
    let mut preimage = vec![255];
    preimage.extend_from_slice(fixture().env.executor.as_slice());
    preimage.extend(word(1));
    preimage.extend(Keccak256::digest([0x60,1,0x5f,0xf3]));
    savings(template,">31","==32",32,Keccak256::digest(preimage)[12..].to_vec());
}
