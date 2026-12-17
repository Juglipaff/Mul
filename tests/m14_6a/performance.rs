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
#[derive(Clone, Copy, Debug)]
struct Cost {
    peak: u64,
    gas: u64,
    steps: u64,
}

impl Cost {
    fn read(m: &Value) -> Self {
        Self {
            peak: m["peak_frame_bytes"].as_u64().unwrap(),
            gas: m["execution_gas"].as_u64().unwrap(),
            steps: m["steps"].as_u64().unwrap(),
        }
    }
}

fn measure(code: &[u8], src: &str, n: u128, expected: Vec<u8>, calls: usize, revert: bool) -> Cost {
    let case = Case {
        name: format!("M14.6a n={n} {src}"), source: src.into(), value: n,
        expected, calls, revert, native: vec![], hand: vec![],
    };
    let (metrics,_) = fixture().env.measure(&case,"Mul",Some(code));
    Cost::read(&metrics)
}

const FOUR_WORDS: u64 = 4*32;

fn bounded(src: &str, counts: &[u128], expected: impl Fn(u128)->Vec<u8>, calls: usize) {
    let code = compile(src);
    let sample = |n: u128| measure(&code,src,n,expected(n),calls*n as usize,false);
    let warm = sample(counts[0]);
    let mut failures = vec![];
    for &n in &counts[1..] {
        let cost = sample(n);
        if cost.peak > warm.peak + FOUR_WORDS {
            failures.push(format!("{} -> {n} iterations, {} -> {} B, limit {} B",
                counts[0],warm.peak,cost.peak,warm.peak+FOUR_WORDS));
        }
    }
    assert!(failures.is_empty(),"{src}\n{}",failures.join("\n"));
}

fn sum(n: u128) -> u128 {
    n*n.saturating_sub(1)/2
}

fn counted(body: &str) -> String {
    format!("uint i=0;uint total=0;while{{if(i==callvalue()){{break;}}{body}i=i+1;}}halt total;")
}

macro_rules! loops {
    ($($name:ident: $body:literal => $expected:expr;)+) => {$(
        #[test]
        fn $name() {
            bounded(&counted($body),&[2,8,32,64],$expected,0);
        }
    )+};
}

loops! {
    scalar_control: "total=total+i;" => |n| word(sum(n));
    word_round_trip: "bytes b=bytes(i);total=total+uint(b);" => |n| word(sum(n));
    bool_round_trip: "bytes b=bytes(i%2==0);total=total+uint(bool(b));" => |n| word((n+1)/2);
    address_round_trip: "address a=address(bytes(caller()));if(a==caller()){total=total+1;}" => word;
    signed_round_trip: "bytes b=bytes(-sint(i));total=total+uint(-sint(b));" => |n| word(sum(n));
    scoped_conversions: "{bytes a=bytes(i);total=total+uint(a);}{bytes b=bytes(i+1);total=total+uint(b);}" => |n| word(n*n);
    nested_concat_slice: "bytes data=concat('abc',concat(bytes(i),'xyz'));total=total+uint(slice(data,3,32));" => |n| word(sum(n));
    ephemeral_array: "uint[] xs=[i,i+1,i+2];total=total+xs[i%3];" => |n| word((0..n).map(|i|i+i%3).sum());
    ephemeral_bytes_array: "bytes[] xs=[bytes(i),bytes(i+1)];total=total+uint(xs[i%2]);" => |n| word(sum(n)+n/2);
    temporary_array_slice: "uint[] xs=[i,i+1,i+2];uint[] part=slice(xs,i%2,2);total=total+part[1];" => |n| word(sum(n)+n+n/2);
    temporary_array_concat: "uint[] a=[i];uint[] b=[i+1];uint[] c=concat(a,b);total=total+c[1];" => |n| word(sum(n)+n);
    array_update_then_discard: "uint[] a=[i,0];a[1]=a[0]+1;total=total+a[1];" => |n| word(sum(n)+n);
    push_pop_then_discard: "uint[] a=[i];push(a,i+1);total=total+a[1];pop(a);total=total+a[0];" => |n| word(n*n);
    alternating_allocations: "if(i%2==0){bytes b=bytes(i);total=total+uint(b);}else{
        bytes c=concat('!',bytes(i));total=total+uint(slice(c,1,32));}" => |n| word(sum(n));
    nested_loops: "uint j=0;bytes a=bytes(i);while{if(j==3){break;}bytes tmp=concat(a,bytes(j));
        total=total+uint(slice(tmp,32,32));j=j+1;}total=total+uint(a);" => |n| word(sum(n)+3*n);
    abi_static_encode: "bytes b=(uint256,uint256).encode(i,i+1);total=total+uint(slice(b,32,32));" => |n| word(sum(n)+n);
    abi_dynamic_encode: "bytes b=(bytes).encode(bytes(i));total=total+uint(slice(b,64,32));" => |n| word(sum(n));
    abi_dynamic_decode: "bytes raw=concat(bytes(uint(32)),concat(bytes(uint(32)),bytes(i)));
        bytes b=(bytes).decode(raw);total=total+uint(b);" => |n| word(sum(n));
    abi_array_decode: "bytes raw=concat(bytes(uint(32)),concat(bytes(uint(1)),bytes(i)));
        uint[] a=(uint256[]).decode(raw);total=total+a[0];" => |n| word(sum(n));
    abi_round_trip: "bytes wire=(uint256,bytes).encode(i,bytes(i+1));bytes copy=concat(wire,0x);
        (uint u,bytes b)=(uint256,bytes).decode(copy);total=total+u+uint(b);" => |n| word(n*n);
}

#[test]
fn fixed_working_set_at_512_iterations() {
    bounded(&counted("total=total+uint(bytes(i));"),&[2,8,32,128,512],|n|word(sum(n)),0);
}

#[test]
fn new_value_survives_continue() {
    let src="uint i=0;uint total=0;bytes carry=bytes(i);while{if(i==callvalue()){break;}
        bytes next=bytes(i+1);i=i+1;if(i%2==1){carry=next;continue;}
        total=total+uint(carry)+uint(next);carry=next;}halt total+uint(carry);";
    bounded(src,&[2,8,32,64],|n|word(sum(n)+2*n),0);
}

#[test]
fn scratch_inside_loop_condition() {
    let src="uint i=0;while{if(uint(bytes(i))==callvalue()){break;}i=i+1;}halt i;";
    bounded(src,&[2,8,32,128],word,0);
}

#[test]
fn skipped_and_taken_rhs_remain_bounded() {
    let src=counted("if(i%2==0||uint(bytes(i))>0){total=total+1;}");
    bounded(&src,&[2,8,32,64],word,0);
}

#[test]
fn one_retained_snapshot_plus_current_value() {
    let src="uint i=0;bytes saved=0x;bytes current=0x;while{if(i==callvalue()){break;}
        current=concat('prefix',bytes(i));if(i==1){saved=current;}i=i+1;}halt concat(saved,current);";
    bounded(src,&[3,8,32,64],|n|bytes(&[b"prefix".to_vec(),word(1),b"prefix".to_vec(),word(n-1)].concat()),0);
}

#[test]
fn struct_with_dynamic_field() {
    let src="struct Row {uint id;bytes data;}uint i=0;uint total=0;while{if(i==callvalue()){break;}
        Row r=Row(i,bytes(i+1));total=total+r.id+uint(r.data);i=i+1;}halt total;";
    bounded(src,&[2,8,32,64],|n|word(n*n),0);
}

#[test]
fn scratch_in_non_inlined_leaf() {
    let src="fn leaf(uint x)->uint{bytes b=concat('!',bytes(x));bytes part=slice(b,1,32);
        if(x==0){return 1;}return uint(part)+1;}".to_owned()+&counted("total=total+leaf(i);");
    bounded(&src,&[2,8,32,64],|n|word(sum(n)+n),0);
}

#[test]
fn dynamic_leaf_result_is_consumed_before_next_call() {
    let src="fn make(uint x)->bytes{bytes a=bytes(x);bytes b=concat('!',a);return slice(b,1,32);}"
        .to_owned()+&counted("bytes result=make(i);total=total+uint(result);");
    bounded(&src,&[2,8,32,64],|n|word(sum(n)),0);
}

#[test]
fn rolling_digest() {
    let src="bytes state=bytes(uint(0));uint i=0;while{if(i==callvalue()){break;}
        state=keccak(concat(state,bytes(i)));i=i+1;}halt state;";
    bounded(src,&[2,8,32,64],|n|{
        let mut state=word(0);
        for i in 0..n { state=Keccak256::digest([state,word(i)].concat()).to_vec(); }
        bytes(&state)
    },0);
}

fn varying_width(width: usize, rounds: u128) {
    let src=format!("bytes seed={};uint i=0;uint total=0;while{{if(i==callvalue()){{break;}}
        bytes tmp=concat(seed,bytes(i));total=total+uint(slice(tmp,len(seed),32));i=i+1;}}halt total;",
        blob(&pattern(width)));
    bounded(&src,&[2,rounds],|n|word(sum(n)),0);
}

#[test]
fn alignment_boundaries_and_large_payloads() {
    for width in [0,1,19,20,31,32,33,63,64,65,255,256,257,1024,4096] {
        varying_width(width,16);
    }
}

#[test]
fn occasional_large_temporary_sets_high_water_mark_only_once() {
    let src=format!("bytes big={};uint i=0;uint total=0;while{{if(i==callvalue()){{break;}}
        bytes payload='x';if(i%4==0){{payload=big;}}bytes tmp=concat(payload,bytes(i));
        total=total+uint(slice(tmp,len(payload),32));i=i+1;}}halt total;",blob(&pattern(2049)));
    bounded(&src,&[4,8,32,64],|n|word(sum(n)),0);
}

#[test]
fn straight_line_temporary_churn() {
    let cost=|n:usize| {
        let src=format!("uint x=callvalue();{}halt x;","{bytes b=bytes(x+1);x=uint(b);}".repeat(n));
        measure(&compile(&src),&src,7,word(7+n as u128),0,false)
    };
    let small=cost(2);
    let large=cost(48);
    assert!(large.peak<=small.peak+FOUR_WORDS,"{small:?} -> {large:?}");
}

const IDENTITY: &str = "0x0000000000000000000000000000000000000004";

fn echo_loop(consume: &str, expected: impl Fn(u128)->Vec<u8>) {
    let body=format!("(bool ok,bytes reply)=call({IDENTITY},0,bytes(i));{consume}");
    bounded(&counted(&body),&[2,8,32,64],expected,1);
}

#[test]
fn external_status_only() {
    echo_loop("if(ok){total=total+1;}",word);
}

#[test]
fn external_length_only() {
    echo_loop("total=total+len(reply);",|n|word(32*n));
}

#[test]
fn external_checked_word() {
    echo_loop("if(!ok){revert;}total=total+uint(reply);",|n|word(sum(n)));
}

#[test]
fn external_discard_with_fresh_input() {
    let src=counted(&format!("call({IDENTITY},0,concat(bytes(i),'abc'));total=total+i;"));
    bounded(&src,&[2,8,32,64],|n|word(sum(n)),1);
}

#[test]
fn retained_reply_and_nonterminal_decode() {
    let src=format!("bytes saved=0x;uint total=0;uint i=0;while{{if(i==callvalue()){{break;}}
        (bool ok,bytes b)=call({IDENTITY},0,bytes(i));if(!ok){{revert;}}
        if(i==1){{saved=b;}}uint x=(uint256).decode(b);total=total+x;i=i+1;}}halt total+uint(saved);");
    bounded(&src,&[3,8,32,64],|n|word(sum(n)+1),1);
}

#[test]
fn constant_number_of_retained_values_with_growing_scratch_volume() {
    let src="bytes[] keep=bytes[]();uint i=0;uint total=0;while{if(i==callvalue()){break;}
        bytes b=concat('!',bytes(i));if(i<3){push(keep,b);}total=total+uint(slice(b,1,32));i=i+1;}
        push(keep,bytes(total));halt keep;";
    bounded(src,&[4,8,32,64],|n|blobs(&[
        [vec![33],word(0)].concat(),[vec![33],word(1)].concat(),[vec![33],word(2)].concat(),word(sum(n))
    ]),0);
}

#[test]
fn terminal_failure_does_not_retain_prior_iterations() {
    let src="uint i=0;uint total=0;while{bytes b=concat('!',bytes(i));if(i==callvalue()){
        revert concat(b,bytes(total));}total=total+uint(slice(b,1,32));i=i+1;}";
    let code=compile(src);
    let sample=|n|measure(&code,src,n,bytes(&[vec![33],word(n),word(sum(n))].concat()),0,true);
    let warm=sample(2);
    let long=sample(64);
    assert!(long.peak<=warm.peak+FOUR_WORDS,"{warm:?} -> {long:?}");
}

fn m13_code(case: &Case, src: &str) -> Vec<u8> {
    let imports: Vec<_> = fixture().imports.iter().map(|(k,v)|(k.as_str(),v.as_str())).collect();
    mulc::codegen::generate_typed(&checked(src,&imports)).unwrap_or_else(|e|panic!("{}: {e:#}",case.name))
}

fn m13_cost(case: &Case, src: &str) -> Cost {
    let f=fixture();
    let (_,hand)=f.env.measure(case,"handwritten",Some(&case.hand));
    let (_,native)=f.env.measure(case,"Solidity",None);
    let (metrics,effects)=f.env.measure(case,"Mul",Some(&m13_code(case,src)));
    assert_eq!(effects,hand,"{} V1 effects",case.name);
    assert_eq!(effects,native,"{} Solidity effects",case.name);
    Cost::read(&metrics)
}

#[test]
fn repeated_balance_reads_keep_one_working_set() {
    let sample=|n| {
        let case=&fixture().cases[&format!("reads/{n}")];
        m13_cost(case,&case.source)
    };
    let small=sample(2);
    for n in [4,8,16] {
        let cost=sample(n);
        assert!(cost.peak<=small.peak+FOUR_WORDS,"reads/{n}: {small:?} -> {cost:?}");
    }
}

#[test]
fn repeated_balance_reads_retain_execution_budget() {
    let case=&fixture().cases["reads/16"];
    let cost=m13_cost(case,&case.source);
    assert!(cost.gas<=1_400_000 && cost.steps<=420_000,"reads/16: {cost:?}");
}

fn transfer_churn(rollback: bool) {
    let case=&fixture().cases[if rollback {"rollback"} else {"transfer"}];
    let exit=if rollback {"revert;"} else {"halt uint(reply);"};
    let prefix=case.source.strip_suffix(exit).expect("M13 transfer exit");
    let sample=|n:u128| {
        let src=format!("{prefix}uint i=0;uint total=0;while{{if(i=={n}){{break;}}
            bytes tmp=concat(bytes(i),'x');total=total+uint(slice(tmp,0,32));i=i+1;}}
            if(total!={}){{revert 'sum';}}{exit}",sum(n));
        m13_cost(case,&src)
    };
    let first=sample(2);
    let last=sample(32);
    assert!(last.peak<=first.peak+FOUR_WORDS,"{}: {first:?} -> {last:?}",case.name);
}

#[test]
fn retained_token_reply_and_effects_survive_churn() {
    transfer_churn(false);
}

#[test]
fn late_revert_rolls_back_transfer_after_churn() {
    transfer_churn(true);
}

#[test]
fn late_invalid_width_rolls_back_real_transfer() {
    let case=&fixture().cases["rollback"];
    let prefix=case.source.strip_suffix("revert;").unwrap();
    let src=format!("{prefix}uint i=0;uint total=0;while{{if(i==17){{break;}}
        bytes tmp=slice(bytes(i),0,32-i/16);total=total+uint(tmp);i=i+1;}}halt total;");
    m13_cost(case,&src);
}

#[test]
fn reclamation_preserves_real_world_call_and_state_equivalence() {
    for name in ["half","swap_v2","swap_v3","batch/1","batch/4","batch/8"] {
        let case=&fixture().cases[name];
        m13_cost(case,&case.source);
    }
}

fn linear_cost(body: &str, expected: impl Fn(u128)->Vec<u8>, gas_per_round: u64) {
    let src=counted(body);
    let code=compile(&src);
    let sample=|n|measure(&code,&src,n,expected(n),0,false);
    let (start,mid,end)=(sample(0),sample(16),sample(64));
    for (metric,zero,short,long,cap) in [
        ("execution gas",start.gas,mid.gas,end.gas,gas_per_round),
        ("EVM steps",start.steps,mid.steps,end.steps,gas_per_round/3)
    ] {
        let early=short.saturating_sub(zero);
        let later=long.saturating_sub(short);
        assert!(later<=early*3*11/10+1024,"{src} {metric} per iteration increased: {early}/16 -> {later}/48");
        assert!(long<=zero+64*cap,"{src} {metric}: {long} exceeds {}",zero+64*cap);
    }
}

#[test]
fn reclamation_does_not_rescan_all_past_allocations() {
    linear_cost("bytes b=bytes(i);total=total+uint(b);",|n|word(sum(n)),100_000);
}

#[test]
fn repeated_slices_keep_linear_execution_cost() {
    linear_cost("bytes b=concat('prefix',bytes(i));total=total+uint(slice(b,6,32));",|n|word(sum(n)),350_000);
}

#[test]
fn repeated_hashes_keep_linear_execution_cost() {
    linear_cost("bytes digest=keccak(bytes(i));total=total^uint(digest);",|n|{
        let mut result=vec![0u8;32];
        for i in 0..n {
            for (dst,src) in result.iter_mut().zip(Keccak256::digest(word(i)).iter()) {
                *dst^=*src;
            }
        }
        result
    },250_000);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 12, max_shrink_iters: 8, failure_persistence: None, ..Default::default() })]

    #[test]
    fn random_scratch_sizes_are_bounded(width in 0usize..1025, rounds in 12u128..49) {
        varying_width(width,rounds);
    }

    #[test]
    fn branch_period_does_not_change_lifetime(period in 2u128..8, cycles in 4u128..9) {
        let body=format!("if(i%{period}==0){{bytes a=concat(bytes(i),'tag');total=total+uint(slice(a,0,32));}}
            else{{bytes b=bytes(i);total=total+uint(b);}}");
        bounded(&counted(&body),&[period,period*cycles],|n|word(sum(n)),0);
    }

    #[test]
    fn retained_snapshot_at_arbitrary_iteration(pick in 0u128..8, n in 16u128..49) {
        let src=format!("bytes saved=0x;uint i=0;uint total=0;while{{if(i==callvalue()){{break;}}
            bytes x=concat('!',bytes(i));if(i=={pick}){{saved=x;}}total=total+uint(slice(x,1,32));i=i+1;}}
            halt concat(saved,bytes(total));");
        bounded(&src,&[pick+2,n],|k|bytes(&[vec![33],word(pick),word(sum(k))].concat()),0);
    }

    #[test]
    fn repeated_external_payloads(width in 1usize..513, n in 10u128..33) {
        let body=format!("(bool ok,bytes data)=call({IDENTITY},0,{});if(!ok){{revert;}}total=total+len(data);",
            blob(&pattern(width)));
        bounded(&counted(&body),&[2,n],|k|word(k*width as u128),1);
    }
}

