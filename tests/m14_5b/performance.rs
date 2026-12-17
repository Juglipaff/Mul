use super::*;
use revm::primitives::{Address,hex};
use proptest::prelude::*;
use serde_json::{Value,json};
use std::{collections::BTreeMap,process::Command,sync::OnceLock};

mod engine {
    include!("../../benches/m13/engine.rs");

    pub(super) fn trace(effects: &Effects, sender: Address, calls: &[(Address,Vec<u8>)]) {
        let expected=calls.iter().map(|(to,data)|(sender,*to,U256::ZERO,data.clone())).collect::<Vec<_>>();
        assert_eq!(effects.calls,expected,"ordered targets, value and exact calldata");
    }
}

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
        let result=Command::new("node")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"),"/benches/m13/compile.cjs"))
            .output().expect("M13 requires Node.js and sibling multicall4 checkout");
        assert!(result.status.success(),"{}",String::from_utf8_lossy(&result.stderr));
        let artifacts: Value=serde_json::from_slice(&result.stdout).unwrap();
        let imports=["Asset","Router","Book"].into_iter()
            .map(|name|(format!("{name}.json"),artifacts[name]["abi"].to_string())).collect();
        let env=Env::new(&artifacts);
        let cases=workloads::all(&env).into_iter().map(|c|(c.name.clone(),c)).collect();
        Fixture {env,imports,cases}
    })
}

fn linked(src: &str) -> Vec<u8> {
    let files=fixture().imports.iter().map(|(k,v)|(k.as_str(),v.as_str())).collect::<Vec<_>>();
    mulc::codegen::generate_typed(&checked(src,&files)).expect("emit workload")
}

fn reference(name: &str) -> Value {
    let f=fixture();
    let case=&f.cases[name];
    let (_,native)=f.env.measure(case,"Solidity",None);
    let (_,manual)=f.env.measure(case,"handwritten",Some(&case.hand));
    let (cost,actual)=f.env.measure(case,"Mul",Some(&linked(&case.source)));
    assert_eq!(actual,native,"{name}: Solidity effects");
    assert_eq!(actual,manual,"{name}: handwritten effects");
    cost
}

type Calls=Vec<(Address,Vec<u8>)>;

fn measure(code: &[u8], name: &str, n: usize, expected: Vec<u8>, revert: bool, calls: Calls) -> Value {
    let e=&fixture().env;
    let case=Case {name:format!("{name}/{n}"),source:String::new(),value:n as u128,expected,
        calls:calls.len(),revert,hand:vec![],native:vec![]};
    let (cost,effects)=e.measure(&case,"Mul",Some(code));
    engine::trace(&effects,e.executor,&calls);
    cost
}

fn program(body: &str) -> Vec<u8> {
    let e=&fixture().env;
    linked(&format!("import t from 'Asset.json';import b from 'Book.json';{ORDER}
        address token={:#x};address book={:#x};{body}",e.asset,e.book))
}

fn reads(n: usize) -> Calls {
    let e=&fixture().env;
    vec![(e.asset,abi("balanceOf(address)",&[address(e.executor)]));n]
}

fn digest(rows: &[Order]) -> Vec<u8> {
    Keccak256::digest(wire(rows)).to_vec()
}

const SEND: &str = "(bool done,bytes raw)=call(book,0,b.submitBatch(Order[]).encode(orders));
    if(!done){revert raw;}";
const READ: &str = "(bool ok,bytes ret)=call(token,0,t.balanceOf(address).encode(self()));
    if(!ok){revert;}uint owned=t.balanceOf(address).decode(ret);";

fn live(memo: &str) -> String {
    format!("Order[] orders=Order[]();uint i=0;while{{if(i==callvalue()){{break;}}
        {READ}push(orders,Order(self(),owned,{memo}));i=i+1;}}")
}

fn submit(n: usize, memo: &[u8], code: &[u8]) -> Value {
    let e=&fixture().env;
    let rows=vec![Order(e.executor.into_array(),FUNDS,memo.to_vec());n];
    let mut calls=reads(n);
    calls.push((e.book,calldata(&rows)));
    measure(code,"live batch",n,digest(&rows),false,calls)
}

fn metric(cost: &Value, key: &str) -> u64 {
    cost[key].as_u64().expect("M13 metric")
}

fn ceiling(name: &str, cost: &Value, key: &str, limit: u64) {
    let actual=metric(cost,key);
    assert!(actual<=limit,"{name}: {key} {actual} exceeds {limit}");
}

fn slope(name: &str, samples: &[(usize,Value)], key: &str, per_order: u64, slack: u64) {
    for pair in samples.windows(2) {
        let [(lo,prev),(hi,next)]=pair else { unreachable!() };
        let growth=metric(next,key) as i128-metric(prev,key) as i128;
        let limit=per_order*(hi-lo) as u64+slack;
        assert!(growth<=limit as i128,"{name} {lo} -> {hi}: {key} grew by {growth}, limit {limit}");
    }
}

fn samples(counts: &[usize], mut run: impl FnMut(usize)->Value) -> Vec<(usize,Value)> {
    counts.iter().map(|&n|(n,run(n))).collect()
}

fn live_samples() -> &'static [(usize,Value)] {
    static TABLE: OnceLock<Vec<(usize,Value)>>=OnceLock::new();
    TABLE.get_or_init(|| {
        let code=program(&format!("{}{SEND}halt uint(raw);",live("0x")));
        samples(&[1,2,4,8,16,32],|n|submit(n,&[],&code))
    })
}

#[test]
fn m13_eight_orders_under_half_million() {
    ceiling("batch/8",&reference("batch/8"),"tx_gas",500_000);
}

#[test]
fn m13_smaller_batches_preserve_reference_effects_and_budgets() {
    for (n,limit) in [(1,330_000),(2,355_000),(4,405_000)] {
        let name=format!("batch/{n}");
        ceiling(&name,&reference(&name),"tx_gas",limit);
    }
}

#[test]
fn m13_existing_targets() {
    for (name,limit) in [("reads/16",500_000),("transfer",90_000),("swap_v2",600_000),
        ("swap_v3",300_000),("recursive/32",1_000_000),("grow/32",600_000),
        ("array_update/32",700_000),("append_words/32",600_000)] {
        ceiling(name,&reference(name),"tx_gas",limit);
    }
}

#[test]
fn isolated_balance_read_growth() {
    let code=program(&format!("uint i=0;uint total=0;while{{if(i==callvalue()){{break;}}
        {READ}total=total+owned;i=i+1;}}halt total;"));
    let costs=samples(&[1,2,4,8,16],|n|measure(&code,"reads",n,word(n as u128*FUNDS),false,reads(n)));
    slope("reads",&costs,"execution_gas",29_000,1_000);
    slope("reads",&costs,"peak_frame_bytes",0,64);
}

fn construction() -> &'static [(usize,Value)] {
    static TABLE: OnceLock<Vec<(usize,Value)>>=OnceLock::new();
    TABLE.get_or_init(|| {
        let code=program(&format!("{BUILD}if(len(orders)==0){{halt 0;}}halt orders[len(orders)-1].amount;"));
        samples(&[0,1,2,4,8,16,32],|n|measure(&code,"build",n,word(n as u128),false,vec![]))
    })
}

#[test]
fn isolated_record_construction_cost() {
    slope("construction",&construction()[1..],"execution_gas",20_000,2_000);
}

#[test]
fn construction_storage_scales_with_live_records() {
    slope("construction",construction(),"peak_frame_bytes",224,128);
}

fn encoding_case(n: usize, memo: &[u8]) -> (String,Vec<u8>,Vec<u8>) {
    let rows=(1..=n).map(|i|Order(runtime::VM,i as u128,memo.to_vec())).collect::<Vec<_>>();
    let init=pushes(&rows);
    let encoded=program(&format!("{init}halt b.submitBatch(Order[]).encode(orders);"));
    (init,encoded,calldata(&rows))
}

#[test]
fn incremental_encoding_and_return_cost() {
    for n in [1,2,4,8,16] {
        let (init,encoded,raw)=encoding_case(n,&[]);
        let control=program(&format!("{init}halt orders[callvalue()-1].amount;"));
        let base=measure(&control,"prepared records",n,word(n as u128),false,vec![]);
        let full=measure(&encoded,"encode prepared records",n,frame(&raw),false,vec![]);
        let gas=metric(&full,"execution_gas").saturating_sub(metric(&base,"execution_gas"));
        let limit=65_000+15_000*n as u64;
        assert!(gas<=limit,"{n} prepared records: encoding and return added {gas} gas, limit {limit}");
    }
}

#[test]
fn incremental_encoding_workspace() {
    const SCRATCH_LIMIT: u64=1024;
    for width in [0,1,32,33,129] {
        let (_,encoded,raw)=encoding_case(8,&pattern(width));
        let control=program(&format!("halt {};",literal(&raw)));
        let expected=frame(&raw);
        let base=measure(&control,"pre-encoded batch",8,expected.clone(),false,vec![]);
        let full=measure(&encoded,"encode prepared records",8,expected,false,vec![]);
        let baseline=metric(&base,"peak_frame_bytes");
        let peak=metric(&full,"peak_frame_bytes");
        assert!(peak<=baseline+SCRATCH_LIMIT,
            "memo width {width}: peak {peak} B, literal baseline {baseline} B, extra allowance {SCRATCH_LIMIT} B");
    }
}

#[test]
fn full_batch_marginal_execution() {
    slope("batch",live_samples(),"execution_gas",37_500,1_000);
}

#[test]
fn full_batch_interpreter_steps() {
    slope("batch",live_samples(),"steps",11_500,300);
}

#[test]
fn full_batch_workspace() {
    slope("batch",live_samples(),"peak_frame_bytes",320,128);
}

#[test]
fn runtime_count_does_not_expand_calldata() {
    slope("batch",live_samples(),"calldata_bytes",0,0);
    slope("batch",live_samples(),"calldata_gas",0,0);
}

#[test]
fn empty_batch_still_calls_book() {
    let code=program(&format!("{}{SEND}halt uint(raw);",live("0x")));
    submit(0,&[],&code);
}

#[test]
fn nonempty_memos_charge_for_padded_payload() {
    for width in [1,20,31,32,33,64,65,257] {
        let memo=pattern(width);
        let code=program(&format!("{}{SEND}halt uint(raw);",live(&payload(&memo))));
        let costs=samples(&[1,4,8],|n|submit(n,&memo,&code));
        let padded=width.div_ceil(32) as u64*32;
        slope("memo batch",&costs,"peak_frame_bytes",384+padded*2,256);
        slope("memo batch",&costs,"execution_gas",48_000+padded*20,2_000);
    }
}

#[path = "settlement.rs"]
mod settlement;
