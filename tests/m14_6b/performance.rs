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
        name:format!("array mutation, value {value}, calls {calls}"),source:src.into(),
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

#[test]
fn m13_growth_at_32() { target("grow/32",600_000); }

#[test]
fn m13_indexed_mutation_at_32() { target("array_update/32",700_000); }

#[test]
fn m13_append_at_32() { target("append_words/32",600_000); }

#[test]
fn earlier_financial_targets_remain_intact() {
    for (name,gas) in [("reads/16",500_000),("swap_v2",600_000),("swap_v3",300_000),("batch/8",1_500_000)] {
        target(name,gas);
    }
}

#[test]
fn all_m13_mutation_sizes_match_both_references() {
    for family in ["grow","append_words","array_update","array_literal"] {
        for n in [0,1,4,16,32] {
            if n==0 && matches!(family,"array_update"|"array_literal") {continue;}
            workload(&format!("{family}/{n}"),None);
        }
    }
}

fn marginal(family: &str, gas: u64, literal: bool) {
    let mut previous=workload(&format!("{family}/1"),None);
    let mut old=1;
    for n in [4u64,16,32] {
        let current=workload(&format!("{family}/{n}"),None);
        let extra=n-old;
        let code=if literal {40*extra} else {0};
        let input=if literal {240*extra} else {0};
        relative(&format!("{family}/{old} to {n}"),current,previous,
            [gas*extra+input,gas*extra,code,input,gas*extra/3,128+96*extra]);
        previous=current;
        old=n;
    }
}

#[test]
fn growth_marginal_execution() {marginal("grow",16_000,false);}

#[test]
fn byte_append_marginal_execution() {marginal("append_words",16_000,false);}

#[test]
fn indexed_write_marginal_execution() {marginal("array_update",19_000,true);}

fn scale(src: &str, counts: &[u128], expected: impl Fn(u128)->Vec<u8>, gas: u64, live: u64) {
    let code=compile(src);
    let measure=|n:u128| {
        let case=Case {name:format!("mutation n={n}: {src}"),source:src.into(),value:n,
            expected:expected(n),calls:0,revert:false,hand:vec![],native:vec![]};
        Cost::read(&fixture().env.measure(&case,"Mul",Some(&code)).0)
    };
    let first=measure(counts[0]);
    let mut previous=first;
    for pair in counts.windows(2) {
        let n=pair[1];
        let current=measure(n);
        let steps=(n-pair[0]) as u64;
        let cost=gas*steps;
        let peak=first.0[5]+256+live*((n-counts[0]) as u64);
        check(&format!("{src}\n{} to {n} iterations",pair[0]),current,Cost([
            previous.0[0]+cost,previous.0[1]+cost,first.0[2],first.0[3],previous.0[4]+cost/3,peak
        ]));
        previous=current;
    }
}

const GROW: &str="uint[] a=uint[]();uint i=0;while{if(i==callvalue()){break;}push(a,i);i=i+1;}halt a;";
const WRITE: &str="uint[] a=[0,0,0,0];uint i=0;while{if(i==callvalue()){break;}
    if(i%2==0){a[0]=i;}else{a[1]=i;}i=i+1;}halt a;";
const CHURN: &str="uint[] a=[9];uint i=0;while{if(i==callvalue()){break;}push(a,i);
    if(i%2==0){a[0]=a[1];}pop(a);i=i+1;}halt a;";
const SNAPSHOT: &str="uint[] a=[0,0];uint[] old=a;uint i=0;while{if(i==callvalue()){break;}
    if(i==3){old=a;}a[i%2]=i;i=i+1;}halt concat(old,a);";
const NESTED: &str="struct Row {uint[] a;bytes tag;}Row[] rows=[Row([0,0],'a'),Row([0,0],'b')];
    uint i=0;while{if(i==callvalue()){break;}rows[i%2].a[0]=i;i=i+1;}
    halt concat(rows[0].a,rows[1].a);";
const CYCLES: &[u128]=&[1,8,32,128,512];

fn pair(n: u128) -> [u128;2] {
    let mut out=[0,0];
    for i in 0..n {out[(i%2) as usize]=i;}
    out
}

fn range(n: u128) -> Vec<u8> {words(&(0..n).collect::<Vec<_>>())}

#[test]
fn unbounded_growth_charges_only_live_output() {
    scale(GROW,CYCLES,range,18_000,112);
}

#[test]
fn branch_growth_tracks_selected_elements() {
    scale(FILTER,CYCLES,evens,30_000,64);
}

#[test]
fn continue_does_not_pin_discarded_iterations() {
    scale(SKIP,&[1,8,32,128],evens,35_000,64);
}

#[test]
fn helper_growth_has_linear_space_and_time() {
    scale(HELPER,&[1,8,32,96],evens,90_000,96);
}

#[test]
fn conditional_writes_have_fixed_workspace() {
    scale(WRITE,CYCLES,|n|{let [a,b]=pair(n);words(&[a,b,0,0])},46_000,0);
}

#[test]
fn nested_record_updates_do_not_accumulate_old_parents() {
    scale(NESTED,&[1,8,32,96],|n|{let [a,b]=pair(n);words(&[a,0,b,0])},78_000,0);
}

#[test]
fn push_pop_at_constant_length_reuses_space() {
    scale(CHURN,&[1,8,32,128],|n|words(&[pair(n)[0]]),80_000,0);
}

#[test]
fn one_live_snapshot_costs_one_copy() {
    scale(SNAPSHOT,&[4,8,32,128],|n|words(&[pair(3),pair(n)].concat()),52_000,0);
}

#[test]
fn changing_nested_payload_keeps_only_latest_child() {
    let src="struct R {bytes memo;}R[] a=[R(0x)];uint i=0;while{if(i==callvalue()){break;}
        a[0].memo=concat('!',bytes(i));i=i+1;}halt a[0].memo;";
    scale(src,&[1,8,32,128],|n|bytes(&[vec![33],word(n-1)].concat()),85_000,0);
}

#[test]
fn nested_loop_append_linear_in_total_output() {
    let src="uint[] a=uint[]();uint i=0;while{if(i==callvalue()){break;}
        uint j=0;while{if(j==3){break;}push(a,3*i+j);j=j+1;}i=i+1;}halt a;";
    scale(src,&[1,4,16,32],|n|range(3*n),120_000,320);
}

#[test]
fn independent_builders_share_no_mutable_payloads() {
    let src="uint[] a=uint[]();uint[] b=uint[]();uint i=0;while{if(i==callvalue()){break;}
        if(i%2==0){push(a,i);}else{push(b,i);}i=i+1;}halt concat(a,b);";
    scale(src,&[2,8,32,128],|n|{
        let (mut a,b):(Vec<_>,Vec<_>)=(0..n).partition(|i|*i%2==0);
        a.extend(b);
        words(&a)
    },50_000,192);
}

#[test]
fn temporary_abi_frames_do_not_pin_array_history() {
    let src="uint[] a=uint[]();uint i=0;while{if(i==callvalue()){break;}
        bytes tmp=(uint256,bytes).encode(i,'x');(uint x,bytes tag)=(uint256,bytes).decode(tmp);
        if(len(tag)!=1){revert;}push(a,x);i=i+1;}halt a;";
    scale(src,&[1,8,32,64],range,80_000,128);
}

#[test]
fn sparse_writes_do_not_reserve_space_for_untaken_branches() {
    let src="uint[] a=uint[]();uint i=0;while{if(i==callvalue()){break;}
        if(i<2){push(a,i);}i=i+1;}halt a;";
    scale(src,&[2,8,32,128,512],|_|words(&[0,1]),26_000,0);
}

#[test]
fn runtime_record_growth_includes_readback_and_mutation() {
    let src="struct R {uint id;bytes tag;}R[] a=R[]();uint i=0;while{if(i==callvalue()){break;}
        push(a,R(i,'x'));if(i%2==0){a[i].id=i+1;}i=i+1;}halt a;";
    scale(src,&[1,8,16,32],|n|sequence(&(0..n).map(|i|
        bytes(&[word(i+u128::from(i%2==0)),bytes(b"x")].concat())).collect::<Vec<_>>()),225_000,448);
}

fn width_independence(len: usize, n: u128) {
    let measure=|width:usize| {
        let src=format!("uint[] a={};uint[] saved=a;uint i=0;while{{if(i==callvalue()){{break;}}
            if(i%2==0){{a[0]=i;}}else{{a[{}]=i;}}i=i+1;}}halt a[0]+a[{}]+saved[0];",
            array(&vec![0;width]),width-1,width-1);
        sample(&src,n,&word(pair(n).iter().sum()),0).0
    };
    let small=measure(2);
    let wide=measure(len);
    let extra=(len-2) as u64;
    relative("fixed number of writes with a retained snapshot",wide,small,
        [20_000+2200*extra,16_000+1800*extra,48*extra,400*extra,5000+540*extra,256+64*extra]);
}

#[test]
fn writes_to_large_shared_array_do_not_copy_each_round() {
    width_independence(128,32);
}

fn equivalent(src: &str, control: &str, n: u128, expected: Vec<u8>, per_item: u64) {
    let (cost,effects)=sample(src,n,&expected,0);
    let (reference,other)=sample(control,n,&expected,0);
    assert_eq!(effects,other,"{src}");
    let extra=per_item*n as u64;
    relative(src,cost,reference,[80_000+extra,65_000+extra,1800,15_000,20_000+extra/3,512+32*n as u64]);
}

#[test]
fn conditional_and_continue_have_comparable_cost() {
    equivalent(SKIP,FILTER,32,evens(32),9_000);
}

#[test]
fn helper_and_inline_filter_have_comparable_cost() {
    equivalent(HELPER,FILTER,32,evens(32),45_000);
}

#[test]
fn transfer_rolls_back_after_late_nested_bounds_error() {
    let prefix=fixture().cases["rollback"].source.strip_suffix("revert;").unwrap();
    let src=format!("{prefix}uint[][] a=[[1,2]];uint[] old=a[0];pop(a[0]);
        a[0][len(old)-1]=7;halt a;");
    workload("rollback",Some(&src));
}

#[test]
fn transfer_rolls_back_after_empty_pop() {
    let case=&fixture().cases["rollback"];
    let prefix=case.source.strip_suffix("revert;").unwrap();
    let src=format!("{prefix}uint[] a=[1];pop(a);pop(a);halt a;");
    workload("rollback",Some(&src));
}

#[test]
fn interleaved_calls_only_keep_selected_results() {
    let src=format!("bytes[] a=bytes[]();uint i=0;while{{if(i==callvalue()){{break;}}
        (bool ok,bytes reply)=call({IDENTITY},0,bytes(i));if(!ok){{revert;}}
        if(i%2==0){{push(a,reply);}}i=i+1;}}halt a;");
    for n in [1,8,32] {
        let expected=sequence(&(0..n).filter(|i|i%2==0).map(|i|bytes(&word(i))).collect::<Vec<_>>());
        let cost=sample(&src,n,&expected,n as usize).0;
        assert!(cost.0[5]<=2048+160*n as u64,"{n} calls: {cost:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig {cases:12,max_shrink_iters:12,failure_persistence:None,..Default::default()})]

    #[test]
    fn arbitrary_width_update_bound(width in 3usize..97, n in 8u128..49) {
        width_independence(width,n);
    }

    #[test]
    fn arbitrary_branch_and_continue_equivalence(n in 4u128..65) {
        equivalent(SKIP,FILTER,n,evens(n),9_000);
    }

    #[test]
    fn arbitrary_snapshot_lifetime(n in 5u128..81) {
        scale(SNAPSHOT,&[4,n],|k|words(&[pair(3),pair(k)].concat()),52_000,0);
    }

    #[test]
    fn arbitrary_pop_and_refill_cycles(n in 2u128..65) {
        scale(CHURN,&[1,n],|k|words(&[pair(k)[0]]),80_000,0);
    }

    #[test]
    fn arbitrary_density_and_offset(period in 2u128..8, offset in 0u128..8, rounds in 3u128..10) {
        let residue=offset%period;
        let src=format!("uint[] a=uint[]();uint i=0;while{{if(i==callvalue()){{break;}}
            if(i%{period}=={residue}){{push(a,i);}}i=i+1;}}halt a;");
        scale(&src,&[period,period*rounds],|n|words(&(0..n).filter(|i|i%period==residue).collect::<Vec<_>>()),
            32_000,112u64.div_ceil(period as u64));
    }

    #[test]
    fn arbitrary_append_widths(width in prop::sample::select(vec![1usize,19,20,31,32,33,64,65]), n in 4u128..49) {
        let part=(0..width).map(|i|(i*31+5) as u8).collect::<Vec<_>>();
        let src=format!("bytes b=0x;bytes part={};uint i=0;while{{if(i==callvalue()){{break;}}
            if(i%2==0){{b=concat(b,part);}}i=i+1;}}halt b;",payload(&part));
        scale(&src,&[2,n],|k|bytes(&part.repeat(k.div_ceil(2) as usize)),50_000,2*width as u64+16);
    }
}

fn workspace(src: &str, sizes: &[u128], expected: impl Fn(u128)->Vec<u8>, bytes_per_iteration: u64) {
    let code=compile(src);
    let peaks=sizes.iter().map(|&n|{
        let case=Case {name:format!("workspace at {n}: {src}"),source:src.into(),value:n,
            expected:expected(n),calls:0,revert:false,hand:vec![],native:vec![]};
        Cost::read(&fixture().env.measure(&case,"Mul",Some(&code)).0).0[5]
    }).collect::<Vec<_>>();
    for (&n,&peak) in sizes.iter().zip(&peaks) {
        let limit=peaks[0]+256+bytes_per_iteration*(n-sizes[0]) as u64;
        assert!(peak<=limit,"{n} iterations: {peak} B exceeds {limit} B; {sizes:?} -> {peaks:?} B\n{src}");
    }
}

#[test]
fn memory_for_retained_snapshot_plateaus() {
    workspace(SNAPSHOT,&[4,8,32,128],|n|words(&[pair(3),pair(n)].concat()),0);
}

#[test]
fn memory_for_nested_overwrites_plateaus() {
    workspace(NESTED,&[2,8,32,96],|n|{let [a,b]=pair(n);words(&[a,0,b,0])},0);
}

#[test]
fn memory_for_alternating_growth_and_shrink_plateaus() {
    workspace(CHURN,&[2,8,32,128],|n|words(&[pair(n)[0]]),0);
}

#[test]
fn memory_for_selected_values_tracks_live_count() {
    workspace(FILTER,&[2,8,32,128],evens,64);
}

#[test]
fn repeated_hashing_keeps_one_current_buffer() {
    let src="bytes b=0x;bytes last=0x;uint i=0;while{if(i==callvalue()){break;}
        b=concat(b,bytes(i));last=keccak(b);i=i+1;}halt last;";
    workspace(src,&[1,8,32,128],|n|{
        let packed=(0..n).flat_map(word).collect::<Vec<_>>();
        bytes(&Keccak256::digest(packed))
    },96);
}

#[test]
fn word_append_and_buffer_replacement_preserve_full_payload() {
    let src="bytes b=0x;uint i=0;while{if(i==callvalue()){break;}
        b=concat(b,bytes(i));i=i+1;}halt b;";
    scale(src,CYCLES,|n|bytes(&(0..n).flat_map(word).collect::<Vec<_>>()),18_000,112);
}

#[test]
fn detached_argument_drives_exact_transfer_and_state_changes() {
    let case=&fixture().cases["transfer"];
    let (prefix,call)=case.source.split_once("(bool sent,bytes reply)").unwrap();
    let edited=call.replacen("encode(caller(),callvalue())","encode(caller(),saved[0])",1);
    assert_ne!(call,edited,"transfer fixture must consume the snapshot");
    let src=format!("{prefix}uint[] amounts=[callvalue()];uint[] saved=amounts;
        amounts[0]=0;push(amounts,9);(bool sent,bytes reply){edited}");
    workload("transfer",Some(&src));
}

#[test]
fn mutated_record_drives_exact_transfer_and_state_changes() {
    let case=&fixture().cases["transfer"];
    let (prefix,call)=case.source.split_once("(bool sent,bytes reply)").unwrap();
    let edited=call.replacen("encode(caller(),callvalue())","encode(caller(),orders[0].amount)",1);
    assert_ne!(call,edited,"transfer fixture must consume the updated record");
    let src=format!("{prefix}struct Order {{uint amount;}}Order[] orders=[Order(0)];
        orders[0].amount=callvalue();(bool sent,bytes reply){edited}");
    workload("transfer",Some(&src));
}
