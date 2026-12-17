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
        name:format!("function frames, value {value}, calls {calls}"),source:src.into(),
        value,expected:expected.to_vec(),calls,revert:false,hand:vec![],native:vec![],
    };
    let (m,effects)=fixture().env.measure(&case,"Mul",Some(&compile(src)));
    (Cost::read(&m),effects)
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

fn check(name: &str, actual: Cost, limit: Cost) {
    let errors=actual.excess(limit);
    assert!(errors.is_empty(),"{name}: {}\nactual {actual:?}, limit {limit:?}",errors.join(", "));
}

fn relative(name: &str, actual: Cost, reference: Cost, delta: [u64;6]) {
    check(name,actual,Cost(std::array::from_fn(|i|reference.0[i]+delta[i])));
}

fn target(name: &str, gas: u64) {
    let cost=workload(name,None);
    assert!(cost.0[0]<=gas,"{name}: {} tx gas exceeds {gas}",cost.0[0]);
}

const COUNTS: &[u128]=&[1,2,4,8,16];
const SLACK: u64=4*32;
const LEVEL_GAS: u64=28_000;

fn measure(code: &[u8], src: &str, n: u128, expected: Vec<u8>, calls: usize) -> Cost {
    let case=Case {name:format!("frames n={n}: {src}"),source:src.into(),value:n,expected,calls,
        revert:false,hand:vec![],native:vec![]};
    Cost::read(&fixture().env.measure(&case,"Mul",Some(code)).0)
}

fn memory(src: &str, sizes: &[u128], expected: impl Fn(u128)->Vec<u8>, per_unit: u64, slack: u64) {
    let code=compile(src);
    let peaks=sizes.iter().map(|&n|measure(&code,src,n,expected(n),0).0[5]).collect::<Vec<_>>();
    for (&n,&peak) in sizes.iter().zip(&peaks) {
        let cap=peaks[0]+slack+per_unit*(n-sizes[0]) as u64;
        assert!(peak<=cap,"n={n}: {peak} B exceeds {cap} B; {sizes:?} -> {peaks:?}\n{src}");
    }
}

fn plateau(src: &str, sizes: &[u128], expected: impl Fn(u128)->Vec<u8>) {
    memory(src,sizes,expected,0,SLACK);
}

fn sites(defs: &str, init: &str, step: &str, exit: &str, count: usize) -> String {
    let mut src=format!("{defs}{init}");
    for i in 0..count {src.push_str(&format!("if(callvalue()>{i}){{{step}}}"));}
    src.push_str(exit);
    src
}

fn repeat(defs: &str, expr: &str, count: usize) -> String {
    sites(defs,"uint total=0;",&format!("total=total+{expr};"),"halt total;",count)
}

fn looped(defs: &str, expr: &str) -> String {
    format!("{defs}uint total=0;uint i=0;while{{if(i==callvalue()){{break;}}
        total=total+{expr};i=i+1;}}halt total;")
}

fn per_call(src: &str, sizes: &[u128], expected: impl Fn(u128)->Vec<u8>, gas: u64) {
    let code=compile(src);
    let mut prev=measure(&code,src,sizes[0],expected(sizes[0]),0);
    for pair in sizes.windows(2) {
        let n=pair[1];
        let current=measure(&code,src,n,expected(n),0);
        let budget=gas*(n-pair[0]) as u64;
        relative(&format!("{} to {n}: {src}",pair[0]),current,prev,[budget,budget,0,0,budget/3,u32::MAX as u64]);
        prev=current;
    }
}

#[test]
fn m13_recursive_depth_32_transaction_target() {target("recursive/32",1_000_000);}

#[test]
fn m13_references_preserve_all_sum_results() {
    for name in ["recursive","sum","sum_calls"] {
        for n in [0,1,4,16,32] {workload(&format!("{name}/{n}"),None);}
    }
}

#[test]
fn m13_recursive_marginal_cost() {
    let mut previous=workload("recursive/0",None);
    let mut last=0;
    for n in [1u64,4,16,32] {
        let current=workload(&format!("recursive/{n}"),None);
        let delta=n-last;
        relative(&format!("recursive/{last} to {n}"),current,previous,
            [LEVEL_GAS*delta,LEVEL_GAS*delta,0,0,9_000*delta,256+128*delta]);
        last=n;
        previous=current;
    }
}

#[test]
fn m13_recursive_base_case_remains_small() {
    check("base case",workload("recursive/0",None),Cost([100_000,65_000,2304,16_000,20_000,1280]));
}

#[test]
fn m13_previous_targets_still_hold() {
    for (case,limit) in [("sum_calls/32",700_000),("grow/32",600_000),("array_update/32",700_000),
        ("append_words/32",600_000),("reads/16",500_000),("transfer",90_000),("swap_v2",600_000),
        ("swap_v3",300_000),("batch/8",1_500_000)] {
        target(case,limit);
    }
}

#[test]
fn constant_depth_nested_calls_release_each_frame() {
    plateau(&repeat(NESTED,"outer(4)",16),COUNTS,|n|word(21*n));
}

#[test]
fn repeated_recursion_reuses_the_same_depth() {
    plateau(&repeat(SUM,"sum(8)",16),COUNTS,|n|word(36*n));
}

#[test]
fn alternating_depths_reuse_high_water_mark() {
    let mut src=format!("{SUM}uint total=sum(12);");
    for i in 0..16 {
        src.push_str(&format!("if(callvalue()>{i}){{total=total+sum({});}}",i%6));
    }
    src.push_str("halt total;");
    plateau(&src,&[0,1,4,8,16],|n|word(triangle(12)+(0..n).map(|i|triangle(i%6)).sum::<u128>()));
}

#[test]
fn mutual_recursion_reuses_completed_siblings() {
    plateau(&repeat(MUTUAL,"uint(even(8))",16),COUNTS,word);
}

#[test]
fn branching_call_tree_scales_with_depth_not_node_count() {
    memory(&format!("{TREE}halt tree(callvalue());"),&[1,2,3,4,5,6,7,8],
        |n|word((1u128<<(n+1))-1),224,320);
}

#[test]
fn recursion_uses_bounded_storage_per_live_level() {
    memory(&format!("{SUM}halt sum(callvalue());"),&[0,1,4,16,32,64,128],
        |n|word(triangle(n)),128,256);
}

#[test]
fn tail_calls_keep_constant_workspace() {
    plateau(&format!("{TAIL}halt fold(callvalue(),7);"),&[1,8,32,64,128,256],|n|word(7+triangle(n)));
}

#[test]
fn mutually_tail_recursive_calls_keep_constant_workspace() {
    memory(&format!("{MUTUAL}halt even(callvalue());"),&[2,8,32,64,128],
        |n|vec![u8::from(n%2==0)],0,256);
}

#[test]
fn recursive_calls_inside_loop_keep_constant_workspace() {
    plateau(&looped(SUM,"sum(4)"),&[1,8,32,64],|n|word(10*n));
}

#[test]
fn loop_preserves_live_caller_data_and_last_result() {
    let src=format!("{ESCAPE}bytes seed='caller';bytes last=0x;uint i=0;uint total=0;
        while{{if(i==callvalue()){{break;}}last=build(2,seed);total=total+len(last);i=i+1;}}
        halt concat(seed,concat(last,bytes(total)));");
    memory(&src,&[1,4,8,16,32],|n|bytes(&[b"caller".to_vec(),built(b"caller",2),word(70*n)].concat()),0,256);
}

#[test]
fn early_return_does_not_retain_scratch() {
    let src=repeat("fn work(uint n)->uint{bytes b=concat(bytes(n),'x');if(n==0){return len(b);}
        uint child=work(n-1);return len(b)+child;}","work(4)",16);
    plateau(&src,COUNTS,|n|word(165*n));
}

#[test]
fn repeated_void_calls_reclaim_frames() {
    let src=sites("fn visit(uint n){if(n==0){return;}visit(n-1);if(n>10){revert;}}",
        "uint total=0;","visit(4);total=total+1;","halt total;",16);
    plateau(&src,COUNTS,word);
}

#[test]
fn caller_owned_bytes_survive_repeated_returns() {
    let src=sites("fn choose(bytes b,uint n)->bytes{if(n==0){return b;}return choose(b,n-1);}",
        "bytes seed='caller';bytes last=0x;","last=choose(seed,5);","halt concat(seed,last);",16);
    plateau(&src,COUNTS,|_|bytes(b"callercaller"));
}

#[test]
fn returned_bytes_reclaim_superseded_results() {
    let src=sites(ESCAPE,"bytes last=0x;","last=build(3,'x');","halt last;",16);
    memory(&src,COUNTS,|_|bytes(&built(b"x",3)),0,256);
}

#[test]
fn two_independent_live_dynamic_results() {
    let src=sites(ESCAPE,"bytes saved=build(3,'left');bytes last=0x;",
        "last=build(2,'right');","halt concat(saved,last);",16);
    memory(&src,COUNTS,|_|bytes(&[built(b"left",3),built(b"right",2)].concat()),0,256);
}

#[test]
fn retained_payload_growth_tracks_only_live_result_and_depth() {
    let src=format!("{ESCAPE}halt build(callvalue(),'x');");
    memory(&src,&[1,4,8,16,32,48],|n|bytes(&built(b"x",n)),256,512);
}

#[test]
fn discarded_tuple_children_do_not_accumulate() {
    let src=sites("fn both(uint n)->(bytes first,uint second){
        if(n==0){return ('x',1);}(bytes b,uint k)=both(n-1);return (concat(b,'!'),k+n);}",
        "uint total=0;","(bytes unused,uint x)=both(4);total=total+x;","halt total;",16);
    memory(&src,COUNTS,|n|word(11*n),0,256);
}

#[test]
fn returned_composite_keeps_only_live_children() {
    let src=sites("struct R {uint[] cells;bytes memo;}
        fn make(uint n)->R{if(n==0){return R([7],'x');}R r=make(n-1);push(r.cells,n);
        r.memo=concat(r.memo,'!');return r;}",
        "R last=R(uint[](),0x);","last=make(3);","halt last;",12);
    let result=bytes(&[words(&[7,1,2,3]),bytes(b"x!!!")].concat());
    memory(&src,&[1,2,4,8,12],|_|result.clone(),0,512);
}

#[test]
fn large_temporary_per_callee_is_reclaimed() {
    let payload=vec![0xab;4096];
    let defs=format!("fn digest(uint x)->bytes{{bytes tmp=concat({},bytes(x));return keccak(tmp);}}
        fn consume(uint x)->uint{{bytes h=digest(x);if(len(h)!=32){{revert;}}return len(h);}}",literal(&payload));
    let src=repeat(&defs,"consume(5)",12);
    memory(&src,&[1,2,4,8,12],|n|word(32*n),0,256);
}

#[test]
fn repeated_dynamic_tuple_preserves_mixed_results() {
    let src=sites("fn make(uint n)->(bytes data,bool ok,uint[] ids){
        if(n==0){return ('r',true,[7]);}(bytes b,bool ok,uint[] a)=make(n-1);
        push(a,n);return (concat(b,'!'),!ok,a);}",
        "uint total=0;","(bytes x,bool ok,uint[] ids)=make(3);if(ok){revert;}total=total+len(x)+ids[3];",
        "halt total;",12);
    memory(&src,&[1,2,4,8,12],|n|word(7*n),0,512);
}

#[test]
fn recursive_execution_cost_is_bounded_per_level() {
    per_call(&format!("{SUM}halt sum(callvalue());"),&[1,4,8,16,32,64],|n|word(triangle(n)),LEVEL_GAS);
}

#[test]
fn tail_execution_cost_is_bounded_per_level() {
    per_call(&format!("{TAIL}halt fold(callvalue(),0);"),&[1,4,16,32,64,128],|n|word(triangle(n)),28_000);
}

#[test]
fn nested_call_chain_has_bounded_marginal_overhead() {
    per_call(&looped(NESTED,"outer(4)"),&[1,4,16,32,64],|n|word(21*n),130_000);
}

#[test]
fn recursive_sum_and_loop_have_comparable_cost() {
    let recursive=workload("recursive/32",None);
    let iterative=workload("sum/32",None);
    relative("recursion vs loop",recursive,iterative,[320_000,315_000,1800,18_000,98_000,4608]);
}

#[test]
fn live_outer_value_survives_nested_call_and_return() {
    let src=format!("{SUM}fn combine(uint x)->uint{{uint saved=x*3;return saved+sum(x);}}
        halt combine(callvalue());");
    for n in [0,1,8,32] {
        let expected=word(3*n+triangle(n));
        let measured=sample(&src,n,&expected,0).0;
        let reference=sample(&format!("{SUM}halt 3*callvalue()+sum(callvalue());"),n,&expected,0).0;
        relative("wrapper around recursive call",measured,reference,[85_000,75_000,1200,12_000,23_000,448]);
    }
}

#[test]
fn nested_call_replies_survive_frame_reuse() {
    let src=format!("fn ask(uint n)->bytes{{(bool ok,bytes b)=call({IDENTITY},0,bytes(n));
        if(!ok){{revert;}}if(n==0){{return b;}}bytes child=ask(n-1);return concat(b,child);}}
        halt ask(callvalue());");
    for n in [0u128,1,4,8] {
        let expected=bytes(&(0..=n).rev().flat_map(word).collect::<Vec<_>>());
        let actual=sample(&src,n,&expected,n as usize+1).0;
        assert!(actual.0[5]<=2048+512*n as u64,"reply lifetime at depth {n}: {actual:?}");
    }
}

fn transfer(rollback: bool) {
    let name=if rollback {"rollback"} else {"transfer"};
    let exit=if rollback {"revert;"} else {"halt result;"};
    let src=format!("import t from 'Asset.json';
        fn send(address asset,uint n,uint amount)->uint{{
            if(n==0){{(bool ok,bytes data)=call(asset,0,t.transfer(address,uint256).encode(caller(),amount));
                if(!ok){{revert;}}return uint(data);}}
            uint child=send(asset,n-1,amount);if(child!=1){{revert;}}return child;
        }}uint result=send({:#x},5,callvalue());{exit}",fixture().env.asset);
    workload(name,Some(&src));
}

#[test]
fn deep_transfer_preserves_exact_calls_logs_and_storage() {transfer(false);}

#[test]
fn caller_revert_rolls_back_deep_transfer() {transfer(true);}

proptest! {
    #![proptest_config(ProptestConfig {cases:12,max_shrink_iters:12,failure_persistence:None,..Default::default()})]

    #[test]
    fn arbitrary_fixed_depth_schedule(depth in 1u128..12, count in 3usize..17) {
        let src=repeat(SUM,&format!("sum({depth})"),count);
        plateau(&src,&[1,2,count as u128],|n|word(n*triangle(depth)));
    }

    #[test]
    fn arbitrary_tail_depth(depth in 4u128..129, seed in 0u128..1000) {
        let src=format!("{TAIL}halt fold(callvalue(),{seed});");
        plateau(&src,&[1,depth],|n|word(seed+triangle(n)));
    }

    #[test]
    fn arbitrary_sibling_tree_depth(depth in 3u128..8) {
        memory(&format!("{TREE}halt tree(callvalue());"),&[1,depth],
            |n|word((1u128<<(n+1))-1),224,320);
    }

    #[test]
    fn arbitrary_dynamic_result_size(width in prop::sample::select(vec![0usize,1,20,31,32,33,64,65,257]),
        depth in 1u128..6, count in 3usize..10) {
        let data=vec![0x7b;width];
        let src=sites(ESCAPE,&format!("bytes seed={};bytes result=0x;",payload(&data)),
            &format!("result=build({depth},seed);"),"halt result;",count);
        memory(&src,&[1,count as u128],|_|bytes(&built(&data,depth)),0,512+width as u64);
    }

    #[test]
    fn arbitrary_non_tail_depth_cost(n in 3u128..50) {
        per_call(&format!("{SUM}halt sum(callvalue());"),&[1,n],|depth|word(triangle(depth)),LEVEL_GAS);
    }

    #[test]
    fn arbitrary_nested_loop_invocations(n in 3u128..65) {
        plateau(&looped(NESTED,"outer(4)"),&[1,n],|count|word(21*count));
    }
}
