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
            "reads" | "transfer" | "half" | "rollback" => 55,
            "batch" | "swap_v2" | "swap_v3" => 30,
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

const COMPACT: [u64;6] = [34000,28000,512,6000,8500,576];
const BUFFER: [u64;6] = [73000,61000,1050,12000,18500,960];

#[derive(Default)]
struct Tape(Vec<u8>);

impl Tape {
    fn push(&mut self,data: &[u8]) {
        self.0.push(0);
        self.0.extend((data.len() as u32).to_be_bytes());
        self.0.extend(data);
    }

    fn range(&mut self,op: u8,start: u32,n: u32) {
        self.push(&[start.to_be_bytes(),n.to_be_bytes()].concat());
        self.0.push(op);
    }

    fn call(&mut self,to: Address,value: u128,input: &[u8]) {
        let mut packet=input.to_vec();
        packet.extend(to.as_slice());
        packet.extend(word(value));
        packet.extend((input.len() as u32).to_be_bytes());
        self.push(&packet);
        self.0.push(5);
    }

    fn require_success(&mut self) {
        let next=self.0.len() as u32+10+14;
        self.push(&next.to_be_bytes());
        self.0.push(1);
        self.range(3,0,0);
    }
}

fn identity() -> Address {
    let mut addr=[0;20];
    addr[19]=4;
    Address::from(addr)
}

fn compare(case: Case,allowance: [u64;6]) {
    let f=fixture();
    let code=compile(&case.source);
    let (baseline,reference)=f.env.measure(&case,"handwritten",Some(&case.hand));
    let (actual,effects)=f.env.measure(&case,"Mul",Some(&code));
    assert_eq!(effects,reference,"{} downstream effects",case.name);
    within(&case.name,Cost::read(&actual),Cost::read(&baseline),allowance);
}

#[derive(Debug,Clone,Copy)]
enum Use {
    Discard,
    Status,
    Data,
    Len,
    Word,
    CheckedWord,
    CheckedBytes,
}

fn single(to: Address,value: u128,input: &[u8],success: bool,output: &[u8],usage: Use) {
    let n=output.len() as u32;
    let mut tape=Tape::default();
    match usage {
        Use::Data | Use::CheckedBytes => tape.push(&n.to_le_bytes()),
        Use::Len => tape.push(&[0;28]),
        _ => (),
    }
    tape.call(to,value,input);
    let call=format!("call({to:#x},{value},input);");
    let mut source=format!("bytes input={};",literal(input));
    if !matches!(usage,Use::Discard) { source.push_str("(bool ok,bytes b)="); }
    source.push_str(&call);
    let mut revert=false;
    let expected=match usage {
        Use::Discard => {
            source.push_str("halt;");
            tape.range(2,0,0);
            vec![]
        }
        Use::Status => {
            source.push_str("halt ok;");
            tape.range(2,n+4,1);
            vec![success as u8]
        }
        Use::Data | Use::CheckedBytes => {
            if matches!(usage,Use::CheckedBytes) {
                source.push_str("if(!ok){revert;}");
                tape.require_success();
                revert=!success;
            }
            source.push_str("halt b;");
            tape.range(2,0,n+4);
            if revert {vec![]} else {bytes(output)}
        }
        Use::Len => {
            source.push_str("halt len(b);");
            tape.range(8,28+n,4);
            tape.range(9,28,4);
            tape.range(2,0,32);
            word(n.into())
        }
        Use::Word | Use::CheckedWord => {
            assert_eq!(n,32);
            if matches!(usage,Use::CheckedWord) {
                source.push_str("if(!ok){revert;}");
                tape.require_success();
                revert=!success;
            }
            source.push_str("halt uint(b);");
            tape.range(2,0,32);
            if revert {vec![]} else {output.to_vec()}
        }
    };
    let mut allowance=match usage {
        Use::Discard | Use::Status => COMPACT,
        _ => BUFFER,
    };
    allowance[5]+=input.len() as u64;
    compare(Case {name:format!("{usage:?} {to:#x} input {} output {n}",input.len()),source,value,
        expected,hand:tape.0,native:vec![],revert,calls:1},allowance);
}

#[test]
fn discarded_call_near_handwritten() {
    single(identity(),0,b"abc",true,b"abc",Use::Discard);
}

#[test]
fn discarded_value_transfer_near_handwritten() {
    single(Address::from([0x77;20]),17,&[],true,&[],Use::Discard);
}

#[test]
fn status_only_empty_return() {
    single(Address::from([0x77;20]),0,b"unhandled",true,&[],Use::Status);
}

#[test]
fn status_only_large_return() {
    let input=patterned(4096);
    single(identity(),0,&input,true,&input,Use::Status);
}

#[test]
fn failed_status_only() {
    single(fixture().env.asset,0,&[0xff,0xff,0xff,0xff],false,&[],Use::Status);
}

#[test]
fn checked_failure_reverts_without_payload() {
    single(fixture().env.asset,0,&[],false,&[],Use::CheckedBytes);
}

#[test]
fn length_only_reply() {
    for n in [0,1,31,32,33,256,4096] {
        let b=patterned(n);
        single(identity(),0,&b,true,&b,Use::Len);
    }
}

#[test]
fn direct_return_bytes() {
    for n in [0,1,20,31,32,33,255,256,257,4096] {
        let b=patterned(n);
        single(identity(),0,&b,true,&b,Use::Data);
    }
}

#[test]
fn checked_return_bytes() {
    let b=patterned(65);
    single(identity(),0,&b,true,&b,Use::CheckedBytes);
}

#[test]
fn word_only_reply() {
    single(identity(),0,&word(42),true,&word(42),Use::Word);
}

#[test]
fn erc20_checked_balance_query() {
    let env=&fixture().env;
    let input=abi("balanceOf(address)",&[address(env.executor)]);
    single(env.asset,0,&input,true,&word(FUNDS),Use::CheckedWord);
}

#[test]
fn erc20_unchecked_balance_query() {
    let env=&fixture().env;
    let input=abi("balanceOf(address)",&[address(env.executor)]);
    single(env.asset,0,&input,true,&word(FUNDS),Use::Word);
}

fn transfer(amount: u128,usage: Use) {
    let input=abi("transfer(address,uint256)",&[address(Address::from(runtime::USER)),num(amount)]);
    single(fixture().env.asset,0,&input,true,&word(1),usage);
}

#[test]
fn discarded_token_transfer_keeps_logs_and_storage() {
    transfer(47,Use::Discard);
}

#[test]
fn status_only_token_transfer_keeps_logs_and_storage() {
    transfer(113,Use::Status);
}

#[test]
fn checked_token_transfer_keeps_logs_and_storage() {
    transfer(1000,Use::CheckedWord);
}

fn repeated_calls(schedule: &[(u8,u8)]) {
    let mut tape=Tape::default();
    let mut source=String::new();
    let mut value=0;
    let mut returned=0;
    for &(kind,amount) in schedule {
        let amount=u128::from(amount);
        let (to,input,native,reply_len)=match kind {
            0 => (identity(),word(amount),0,32),
            1 => (Address::from([0x77;20]),vec![],amount,0),
            _ => (fixture().env.asset,abi("transfer(address,uint256)",&[address(Address::from(runtime::USER)),num(amount)]),0,32),
        };
        source.push_str(&format!("call({to:#x},{native},{});",literal(&input)));
        tape.call(to,native,&input);
        tape.range(10,0,reply_len+5);
        value+=native;
        returned+=reply_len;
    }
    source.push_str("halt;");
    tape.range(2,0,0);
    let count=schedule.len() as u64;
    let allowance=[22000+25000*count,18000+21000*count,320+320*count,4000+4000*count,
        5400+6400*count,768+returned as u64];
    compare(Case {name:format!("ordered calls {schedule:?}"),source,value,expected:vec![],hand:tape.0,
        native:vec![],revert:false,calls:schedule.len()},allowance);
}

#[test]
fn mixed_calls_keep_order_targets_values_and_payloads() {
    repeated_calls(&[(0,3),(2,7),(1,5),(2,11),(0,9),(1,13)]);
}

#[test]
fn repeated_equal_calls_are_all_observable() {
    repeated_calls(&[(2,17);8]);
}

fn discard_loop(n: u128,width: usize) {
    let target=identity();
    let src=format!("bytes data={};uint i=0;while{{if(i==callvalue()){{break;}}
        call({target:#x},0,data);i=i+1;}}halt i;",literal(&patterned(width)));
    let code=compile(&src);
    let cost=|count| {
        let case=Case {name:format!("discard loop {count}x{width}"),source:src.clone(),value:count,
            expected:word(count),native:vec![],hand:vec![],revert:false,calls:count as usize};
        let (metrics,_)=fixture().env.measure(&case,"Mul",Some(&code));
        Cost::read(&metrics)
    };
    let base=cost(0);
    let actual=cost(n);
    let gas=25000+55000*n as u64;
    within(&src,actual,base,[gas,gas,0,0,gas/3,1024+2*width as u64]);
}

#[test]
fn discarded_reply_storage_bounded_in_loop() {
    for n in [1,8,32,64] { discard_loop(n,256); }
}

#[test]
fn discarded_empty_reply_storage_bounded_in_loop() {
    discard_loop(64,0);
}

#[test]
fn downstream_transfer_rolled_back_after_guard_failure() {
    let env=&fixture().env;
    let recipient=Address::from(runtime::USER);
    let input=abi("transfer(address,uint256)",&[address(recipient),num(123)]);
    let src=format!("call({:#x},0,{});(bool ok,bytes b)=call({:#x},0,0x);
        if(!ok){{revert;}}halt 1;",env.asset,literal(&input),env.asset);
    let mut tape=Tape::default();
    tape.call(env.asset,0,&input);
    tape.range(10,0,37);
    tape.call(env.asset,0,&[]);
    tape.require_success();
    tape.push(&word(1));
    tape.range(2,4,32);
    compare(Case {name:"rollback after successful transfer".into(),source:src,value:0,
        expected:vec![],hand:tape.0,native:vec![],revert:true,calls:2},[79000,66000,1200,13000,20100,1024]);
}

proptest! {
    #![proptest_config(ProptestConfig {cases:16,max_shrink_iters:12,failure_persistence:None,..Default::default()})]

    #[test]
    fn arbitrary_discarded_call(input in prop::collection::vec(any::<u8>(),0..513)) {
        single(identity(),0,&input,true,&input,Use::Discard);
    }

    #[test]
    fn arbitrary_status_only(input in prop::collection::vec(any::<u8>(),0..513)) {
        single(identity(),0,&input,true,&input,Use::Status);
    }

    #[test]
    fn arbitrary_return_data(input in prop::collection::vec(any::<u8>(),0..513), checked in any::<bool>()) {
        single(identity(),0,&input,true,&input,if checked {Use::CheckedBytes} else {Use::Data});
    }

    #[test]
    fn arbitrary_word_response(input in any::<[u8;32]>()) {
        single(identity(),0,&input,true,&input,Use::CheckedWord);
    }

    #[test]
    fn arbitrary_eth_transfer(amount in 1u128..100000) {
        single(Address::from([0x77;20]),amount,&[],true,&[],Use::Status);
    }

    #[test]
    fn arbitrary_token_transfer(amount in 0u128..=FUNDS) {
        transfer(amount,Use::Discard);
    }

    #[test]
    fn arbitrary_ordered_calls(schedule in prop::collection::vec((0u8..3,any::<u8>()),1..10)) {
        repeated_calls(&schedule);
    }

    #[test]
    fn arbitrary_discard_loop(n in 1u128..49,width in 0usize..513) {
        discard_loop(n,width);
    }
}
