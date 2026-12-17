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

const IDENTITY: &str = "0x0000000000000000000000000000000000000004";
const META: [u64;6] = [18_000,15_000,288,3_200,4_600,192];
const WORD: [u64;6] = [27_000,23_000,416,4_800,7_000,288];

fn sample(src: &str, value: u128, expected: &[u8], calls: usize) -> (Cost,engine::Effects) {
    let case=Case {
        name:format!("response use, value {value}, calls {calls}"),source:src.into(),
        value,expected:expected.to_vec(),calls,revert:false,hand:vec![],native:vec![],
    };
    let (m,effects)=fixture().env.measure(&case,"Mul",Some(&compile(src)));
    (Cost::read(&m),effects)
}

fn compare(src: &str, control: &str, value: u128, expected: &[u8], calls: usize, allowance: [u64;6]) {
    let (actual,effects)=sample(src,value,expected,calls);
    let (direct,reference)=sample(control,value,expected,calls);
    assert_eq!(effects,reference,"downstream effects: {src}");
    let limit=Cost(std::array::from_fn(|i|direct.0[i]+allowance[i]));
    let errors=actual.excess(limit);
    assert!(errors.is_empty(),"{}\nactual {actual:?}, control {direct:?}\n{src}",errors.join(", "));
}

fn projection(data: &[u8], body: &str, result: u128, allowance: [u64;6]) {
    let invoke=format!("bytes input={};",payload(data));
    let send=format!("call({IDENTITY},0,input);");
    let src=format!("{invoke}(bool ok,bytes r)={send}{body}");
    let direct=format!("{invoke}{send}halt callvalue()+{result};");
    compare(&src,&direct,7,&word(7+result),1,allowance);
}

macro_rules! projections {
    ($($name:ident: $data:expr, $body:literal, $n:expr, $budget:expr;)+) => {$(
        #[test]
        fn $name() {
            projection($data,$body,$n,$budget);
        }
    )+};
}

projections! {
    status_in_arithmetic: b"x","halt callvalue()+uint(ok);",1,META;
    status_in_branch: b"","if(!ok){revert;}halt callvalue()+1;",1,META;
    status_with_large_payload: &patterned(4096),"if(!ok){revert;}halt callvalue()+1;",1,META;
    length_in_arithmetic: b"abc","halt callvalue()+len(r);",3,META;
    length_empty: b"","halt callvalue()+len(r);",0,META;
    length_unaligned: &patterned(257),"halt callvalue()+len(r);",257,META;
    length_large: &patterned(4096),"halt callvalue()+len(r);",4096,META;
    repeated_length: b"abc","halt callvalue()+len(r)+len(r);",6,WORD;
    checked_length: b"abc","if(!ok){revert;}halt callvalue()+len(r);",3,WORD;
    status_and_length: b"abcd","halt callvalue()+uint(ok)+len(r);",5,WORD;
    raw_word: &word(11),"halt callvalue()+uint(r);",11,WORD;
    checked_word: &word(11),"if(!ok){revert;}halt callvalue()+uint(r);",11,WORD;
    canonical_word: &word(11),"uint n=(uint256).decode(r);halt callvalue()+n;",11,WORD;
    guarded_decode: &word(11),"if(!ok){revert;}uint n=(uint256).decode(r);halt callvalue()+n;",11,WORD;
    word_used_twice: &word(11),"uint n=uint(r);halt callvalue()+n+n;",22,WORD;
    word_after_alias: &word(11),"bytes alias=r;halt callvalue()+uint(alias);",11,WORD;
}

fn independent_output(width: usize, ok: bool, size: bool) {
    let prelude=deploy(&code_returning(&patterned(width),ok));
    let send="call(target,0,0x);";
    let expr=if size {"len(r)"} else {"uint(ok)"};
    let n=if size {width as u128} else {u128::from(ok)};
    let src=format!("{prelude}(bool ok,bytes r)={send}halt callvalue()+{expr};");
    let direct=format!("{prelude}{send}halt callvalue()+{n};");
    compare(&src,&direct,5,&word(5+n),1,META);
}

#[test]
fn large_revert_status() {
    independent_output(4096,false,false);
}

#[test]
fn large_revert_length() {
    independent_output(4096,false,true);
}

#[test]
fn large_success_status() {
    independent_output(4096,true,false);
}

#[test]
fn large_success_length() {
    independent_output(4096,true,true);
}

fn repeated_sites(width: usize, sites: usize, length: bool) {
    let prelude=format!("bytes input={};uint total=0;",payload(&patterned(width)));
    let send=format!("call({IDENTITY},0,input);");
    let expr=if length {"len(r)"} else {"uint(ok)"};
    let delta=if length {width} else {1};
    let body=format!("{{(bool ok,bytes r)={send}total=total+{expr};}}");
    let reference=format!("{{{send}total=total+{delta};}}");
    let src=format!("{prelude}{}halt total;",body.repeat(sites));
    let direct=format!("{prelude}{}halt total;",reference.repeat(sites));
    let k=sites as u64;
    compare(&src,&direct,0,&word((delta*sites) as u128),sites,
        [12_000+14_000*k,10_000+12_000*k,192+224*k,2400+2400*k,3000+3600*k,384]);
}

#[test]
fn distinct_status_sites_reuse_storage() {
    repeated_sites(1025,12,false);
}

#[test]
fn distinct_length_sites_reuse_storage() {
    repeated_sites(1025,12,true);
}

#[test]
fn only_one_live_payload_among_many_calls() {
    let mut src=format!("(bool first,bytes saved)=call({IDENTITY},0,0x112233);uint n=0;");
    let mut direct=src.clone();
    for _ in 0..10 {
        let invoke=format!("call({IDENTITY},0,{});",payload(&patterned(513)));
        src.push_str(&format!("{{(bool ok,bytes r)={invoke}n=n+len(r);}}"));
        direct.push_str(&format!("{{{invoke}n=n+513;}}"));
    }
    let exit="if(!first){revert;}halt concat(saved,bytes(n));";
    let expected=bytes(&[vec![0x11,0x22,0x33],word(5130)].concat());
    compare(&(src+exit),&(direct+exit),0,&expected,11,[170_000,145_000,2560,30_000,44_000,448]);
}

#[derive(Clone,Copy,Debug)]
enum Use { Status, Length, Both, Word, Checked, Decode }

fn loop_program(usage: Use, width: usize, control: bool) -> (String,u128) {
    let data=if width==32 {word(17)} else {patterned(width)};
    let (body,delta)=match usage {
        Use::Status => ("total=total+uint(ok);",1),
        Use::Length => ("total=total+len(r);",width as u128),
        Use::Both => ("total=total+len(r)+uint(ok);",width as u128+1),
        Use::Word => ("total=total+uint(r);",17),
        Use::Checked => ("if(!ok){revert;}total=total+uint(r);",17),
        Use::Decode => ("if(!ok){revert;}uint x=(uint256).decode(r);total=total+x;",17),
    };
    let action=if control {
        format!("call({IDENTITY},0,data);total=total+{delta};")
    } else {
        format!("(bool ok,bytes r)=call({IDENTITY},0,data);{body}")
    };
    (format!("bytes data={};uint i=0;uint total=0;while{{if(i==callvalue()){{break;}}
        {action}i=i+1;}}halt total;",payload(&data)),delta)
}

fn loop_budget(usage: Use, width: usize, n: u128) {
    let (src,delta)=loop_program(usage,width,false);
    let (direct,_)=loop_program(usage,width,true);
    let k=n as u64;
    let per_call=match usage {
        Use::Status | Use::Length => 12_000,
        Use::Both => 18_000,
        Use::Word | Use::Checked | Use::Decode => 22_000,
    };
    let extra=per_call*k;
    compare(&src,&direct,n,&word(delta*n),n as usize,
        [22_000+extra,16_000+extra,544,6400,5000+extra/3,384]);
}

macro_rules! loops {
    ($($name:ident: $usage:ident, $width:expr;)+) => {$(
        #[test]
        fn $name() {
            loop_budget(Use::$usage,$width,32);
        }
    )+};
}

loops! {
    status_loop_empty: Status,0;
    status_loop_large: Status,2048;
    length_loop_unaligned: Length,257;
    length_loop_large: Length,2048;
    status_and_length_loop: Both,33;
    raw_word_loop: Word,32;
    guarded_word_loop: Checked,32;
    abi_word_loop: Decode,32;
}

#[test]
fn metadata_peak_independent_of_trip_count() {
    for usage in [Use::Status,Use::Length,Use::Both,Use::Word,Use::Checked,Use::Decode] {
        let (src,delta)=loop_program(usage,32,false);
        let peak=|n:u128| sample(&src,n,&word(delta*n),n as usize).0.0[5];
        let warm=peak(2);
        let long=peak(64);
        assert!(long<=warm+128,"{usage:?}: {warm} -> {long} B");
    }
}

fn workload(name: &str, src: Option<&str>) -> Cost {
    let f=fixture();
    let case=&f.cases[name];
    let imports:Vec<_>=f.imports.iter().map(|(k,v)|(k.as_str(),v.as_str())).collect();
    let code=linked(src.unwrap_or(&case.source),&imports);
    let (_,native)=f.env.measure(case,"Solidity",None);
    let (_,manual)=f.env.measure(case,"handwritten",Some(&case.hand));
    let (metrics,effects)=f.env.measure(case,"Mul",Some(&code));
    assert_eq!(effects,manual,"{name}: handwritten V1 effects");
    assert_eq!(effects,native,"{name}: Solidity effects");
    Cost::read(&metrics)
}

#[test]
fn sixteen_balance_reads_meet_transaction_target() {
    let cost=workload("reads/16",None);
    assert!(cost.0[0]<=500_000,"16 balance reads exceed 500,000 tx gas: {cost:?}");
}

#[test]
fn balance_reads_have_bounded_marginal_execution_cost() {
    let mut previous=workload("reads/1",None);
    for n in [2u64,4,8,16] {
        let current=workload(&format!("reads/{n}"),None);
        let more=n/2;
        let allowance=[28_000*more,28_000*more,0,0,8_500*more,128];
        let limit=Cost(std::array::from_fn(|i|previous.0[i]+allowance[i]));
        let issues=current.excess(limit);
        assert!(issues.is_empty(),"reads/{} -> reads/{n}: {}",n/2,issues.join(", "));
        previous=current;
    }
}

#[test]
fn balance_read_loop_has_compact_program_and_bounded_workspace() {
    let cost=workload("reads/16",None);
    assert!(cost.0[2]<=1280 && cost.0[3]<=12_000 && cost.0[5]<=1024,
        "reads/16: program, calldata or peak memory budget exceeded: {cost:?}");
}

#[test]
fn every_read_count_preserves_exact_downstream_calls() {
    for n in [1,2,4,8,16] {
        workload(&format!("reads/{n}"),None);
    }
}

fn payment(name: &str, suffix: &str) -> Cost {
    let case=&fixture().cases[name];
    let exit=if case.revert {"revert;"} else {"halt uint(reply);"};
    let prefix=case.source.strip_suffix(exit).expect("transfer fixture exit");
    workload(name,Some(&format!("{prefix}{suffix}")))
}

#[test]
fn transfer_status_drives_followup_without_losing_events() {
    let cost=payment("transfer","uint result=uint(sent);halt result;");
    assert!(cost.0[0]<=90_000,"transfer status: {cost:?}");
}

#[test]
fn transfer_reply_length_used_after_guard() {
    let cost=payment("transfer","if(len(reply)!=32){revert 'bad width';}halt 1;");
    assert!(cost.0[0]<=100_000,"transfer length: {cost:?}");
}

#[test]
fn transfer_canonical_boolean_in_branch() {
    let cost=payment("transfer","bool paid=t.transfer(address,uint256).decode(reply);
        if(!paid){revert 'token';}halt uint(paid);");
    assert!(cost.0[0]<=110_000,"checked transfer: {cost:?}");
}

#[test]
fn decode_failure_after_transfer_rolls_back_storage_and_logs() {
    payment("rollback","address invalid=address(reply);halt invalid;");
}

#[test]
fn invalid_abi_after_transfer_rolls_back_storage_and_logs() {
    payment("rollback","bool invalid=(bool).decode(concat(reply,0x00));halt invalid;");
}

#[test]
fn rollback_after_successful_word_consumption() {
    payment("rollback","uint amount=uint(reply);if(amount==1){revert;}halt amount;");
}

#[test]
fn dependent_transfer_preserves_balance_based_amount() {
    let cost=workload("half",None);
    assert!(cost.0[0]<=125_000,"half balance: {cost:?}");
}

#[test]
fn complex_consumers_keep_full_data_and_state_transitions() {
    for name in ["swap_v2","swap_v3","batch/1","batch/2","batch/4","batch/8"] {
        workload(name,None);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases:12, max_shrink_iters:8, failure_persistence:None, ..Default::default() })]

    #[test]
    fn arbitrary_independent_output_budget(width in 0usize..1025, ok in any::<bool>(), length in any::<bool>()) {
        independent_output(width,ok,length);
    }

    #[test]
    fn arbitrary_metadata_cost(data in prop::collection::vec(any::<u8>(),0..513), size in any::<bool>()) {
        if size {
            projection(&data,"uint n=len(r);halt n+callvalue();",data.len() as u128,META);
        } else {
            projection(&data,"uint n=uint(ok);halt n+callvalue();",1,META);
        }
    }

    #[test]
    fn arbitrary_word_arithmetic(n in 0u128..(1u128<<120), checked in any::<bool>()) {
        let body=if checked {"if(!ok){revert;}uint x=(uint256).decode(r);halt x+callvalue();"}
            else {"halt uint(r)+callvalue();"};
        projection(&word(n),body,n,WORD);
    }

    #[test]
    fn arbitrary_trip_counts(n in 4u128..49, kind in 0usize..6, width in 0usize..257) {
        let usage=[Use::Status,Use::Length,Use::Both,Use::Word,Use::Checked,Use::Decode][kind];
        loop_budget(usage,if kind<3 {width} else {32},n);
    }

    #[test]
    fn arbitrary_number_of_straight_line_calls(n in 3usize..11, width in 65usize..513, length in any::<bool>()) {
        repeated_sites(width,n,length);
    }
}

