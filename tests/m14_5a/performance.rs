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

fn sample(src: &str, value: u128, expected: &[u8], calls: usize) -> (Cost,engine::Effects) {
    let case=Case {
        name:format!("complex ABI, value {value}, calls {calls}"),source:src.into(),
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

fn budget(n: usize, size: usize) -> [u64;6] {
    let n=n as u64;
    let size=size as u64;
    let execution=100_000+70_000*n+12*size;
    let program=1400+220*n;
    [execution+16*program,execution,program,16*program,execution/3,768+128*n+2*size]
}

fn records(n: usize, width: usize) -> Vec<(u128,Vec<u8>)> {
    (0..n).map(|i|(7+i as u128,pattern(width))).collect()
}

fn packing(xs: &[(u128,Vec<u8>)]) {
    let raw=encode(&[rows_token(xs)]);
    let src=format!("{}halt (Row[]).encode(rows);",rows_source(xs));
    compare(&src,&format!("halt {};",payload(&raw)),0,&bytes(&raw),0,budget(xs.len(),raw.len()));
}

fn projection(xs: &[(u128,Vec<u8>)], i: usize) {
    let raw=encode(&[rows_token(xs)]);
    let src=format!("bytes raw={};{ROWS}halt rows[callvalue()].id;",payload(&raw));
    let control=format!("halt {};",xs[i].0);
    let len=raw.len() as u64;
    let mut cap=budget(xs.len(),raw.len());
    cap[0]+=16*len;
    cap[2]+=len;
    cap[3]+=16*len;
    cap[5]=len+1024+64*xs.len() as u64;
    compare(&src,&control,i as u128,&word(xs[i].0),0,cap);
}

#[test]
fn wide_tuple_overhead_over_flat_arguments() {
    let src="struct P {uint a;uint b;uint c;uint d;uint e;uint f;uint g;uint h;}
        P p=P(1,2,3,4,5,callvalue(),7,8);halt (P).encode(p);";
    let flat="halt (uint256,uint256,uint256,uint256,uint256,uint256,uint256,uint256).encode(1,2,3,4,5,callvalue(),7,8);";
    let args=(1..=8).map(num).collect::<Vec<_>>();
    compare(src,flat,6,&bytes(&encode(&args)),0,[60_000,52_000,640,8000,16_000,512]);
}

#[test]
fn contiguous_address_path_with_static_neighbors() {
    let path=(1u8..=5).map(|i|Address::from([i;20])).collect::<Vec<_>>();
    let items=path.iter().map(|a|format!("{a:#x}")).collect::<Vec<_>>().join(",");
    let raw=encode(&[num(42),Token::Array(path.into_iter().map(address).collect()),num(99)]);
    let src=format!("address[] path=[{items}];halt (uint256,address[],uint256).encode(callvalue(),path,99);");
    compare(&src,&format!("halt {};",payload(&raw)),42,&bytes(&raw),0,
        [150_000,130_000,1600,20_000,40_000,1408]);
}

#[test]
fn repeated_empty_tuple_tails_scale_with_count() {
    for n in [0,1,2,4,8,16] {
        packing(&records(n,0));
    }
}

#[test]
fn padding_boundaries_keep_packing_cost_bounded() {
    for width in [1,31,32,33,63,64,65,257] {
        packing(&records(4,width));
    }
}

#[test]
fn first_and_last_projection_validate_without_full_materialization() {
    for n in [1,4,8] {
        let xs=records(n,257);
        projection(&xs,0);
        projection(&xs,n-1);
    }
}

#[test]
fn validated_reencoding_over_prebuilt_frame() {
    let raw=encode(&[rows_token(&records(6,65))]);
    let src=format!("bytes raw={};{ROWS}halt (Row[]).encode(rows);",payload(&raw));
    compare(&src,&format!("halt {};",payload(&raw)),0,&bytes(&raw),0,budget(6,raw.len()));
}

#[test]
fn hashed_frame_has_bounded_overhead() {
    let xs=records(4,33);
    let raw=encode(&[rows_token(&xs)]);
    let src=format!("{}halt uint(keccak((Row[]).encode(rows)));",rows_source(&xs));
    let control=format!("halt uint(keccak({}));",payload(&raw));
    compare(&src,&control,0,&Keccak256::digest(&raw),0,budget(xs.len(),raw.len()));
}

#[test]
fn direct_and_local_call_inputs_match_prebuilt_calldata() {
    let xs=records(5,31);
    let raw=encode(&[rows_token(&xs)]);
    let send=|arg:&str|format!("(bool ok,bytes ret)=call({IDENTITY},0,{arg});if(!ok){{revert;}}halt ret;");
    let control=send(&payload(&raw));
    for (init,arg) in [("","(Row[]).encode(rows)"),("bytes data=(Row[]).encode(rows);","data")] {
        let src=format!("{}{init}{}",rows_source(&xs),send(arg));
        compare(&src,&control,0,&bytes(&raw),1,budget(xs.len(),raw.len()));
    }
}

#[test]
fn long_tail_cost_tracks_payload_without_growing_encoder() {
    let measure=|n:usize| {
        let data=pattern(n);
        let src=format!("bytes a=slice({},0,callvalue());halt (bytes,bytes).encode(a,'x');",payload(&data));
        let expected=bytes(&encode(&[blob(&data),blob(b"x")]));
        sample(&src,n as u128,&expected,0).0
    };
    let small=measure(33);
    let large=measure(4096);
    let growth=[125_000,55_000,4100,66_000,17_000,4*4096+256];
    let limit=Cost(std::array::from_fn(|i|small.0[i]+growth[i]));
    let errors=large.excess(limit);
    assert!(errors.is_empty(),"{}",errors.join(", "));
}

#[test]
fn repeated_encoding_reuses_temporary_workspace() {
    let src="struct Row {uint id;bytes memo;}Row[] rows=[Row(7,'a'),Row(8,'b')];
        uint i=0;uint total=0;while{if(i==callvalue()){break;}rows[1].id=i;
        total=total+len((Row[]).encode(rows));i=i+1;}halt total;";
    let size=encode(&[Token::Array(vec![row(7,b"a"),row(0,b"b")])]).len() as u128;
    let measure=|n|sample(src,n,&word(n*size),0).0;
    let first=measure(1);
    let many=measure(16);
    assert!(many.0[5]<=first.0[5]+256,"workspace grows: {first:?} -> {many:?}");
    assert!(many.0[1]<=first.0[1]+15*200_000,"loop cost: {first:?} -> {many:?}");
}

fn transaction(name: &str, ceiling: u64) {
    let cost=workload(name,None);
    assert!(cost.0[0]<=ceiling,"{name} exceeds {ceiling} transaction gas: {cost:?}");
}

#[test]
fn swap_v2_path_and_dynamic_return() {
    transaction("swap_v2",600_000);
}

#[test]
fn swap_v3_wide_tuple() {
    transaction("swap_v3",300_000);
}

#[test]
fn eight_order_batch() {
    transaction("batch/8",1_500_000);
}

#[test]
fn marginal_batch_cost_and_workspace() {
    let mut previous=workload("batch/1",None);
    for n in [2u64,4,8] {
        let current=workload(&format!("batch/{n}"),None);
        let more=n/2;
        let growth=[145_000*more,145_000*more,0,0,45_000*more,512*more];
        let limit=Cost(std::array::from_fn(|i|previous.0[i]+growth[i]));
        let errors=current.excess(limit);
        assert!(errors.is_empty(),"batch/{} -> batch/{n}: {}",n/2,errors.join(", "));
        previous=current;
    }
}

#[test]
fn invalid_final_tail_rolls_back_transfer_and_events() {
    let case=&fixture().cases["rollback"];
    let prefix=case.source.strip_suffix("revert;").unwrap();
    let mut raw=encode(&[Token::Array(vec![row(1,b"a"),row(2,b"b")])]);
    *raw.last_mut().unwrap()=255;
    let src=format!("{prefix}bytes raw={};{ROWS}halt rows[0].id;",payload(&raw));
    workload("rollback",Some(&src));
}

proptest! {
    #![proptest_config(ProptestConfig {cases:12,max_shrink_iters:12,failure_persistence:None,..Default::default()})]

    #[test]
    fn heterogeneous_tuple_packing_cost(xs in prop::collection::vec((any::<u128>(),prop::collection::vec(any::<u8>(),0..97)),0..9)) {
        packing(&xs);
    }

    #[test]
    fn projection_cost_independent_of_selected_payload(xs in prop::collection::vec((any::<u128>(),prop::collection::vec(any::<u8>(),0..161)),1..9), pick in 0usize..100) {
        projection(&xs,pick%xs.len());
    }
}
