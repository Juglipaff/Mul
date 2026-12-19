#[path = "common/runtime.rs"]
mod runtime;

use proptest::prelude::*;
use runtime::{execute_measured, Outcome::{Returned,Reverted}};

fn measure(source: &str, input: u128, answer: u128) -> (usize, u64) {
    let code = mulc::compile(source).unwrap_or_else(|err| panic!("{source}: {err:#}"));
    let (out, gas) = execute_measured(&code, input, 20_000_000);
    assert_eq!(out, Returned([vec![0;16],answer.to_be_bytes().to_vec()].concat()), "{source}");
    (code.len(), gas)
}

fn scalar(n: usize, input: u128) {
    let updates = "x=x+1;".repeat(n);
    let answer = input*2+n as u128;
    let direct = measure(&format!("uint live=callvalue();uint x=callvalue();{updates}halt x+live;"),input,answer);
    let helper = measure(&format!("fn bump(uint x)->uint{{{updates}return x;}}
        uint live=callvalue();uint y=bump(callvalue());halt y+live;"),input,answer);
    assert!(helper.0 <= direct.0+192 && helper.1 <= direct.1+15000,
        "{n} updates, bytes and gas {helper:?} vs {direct:?}");
}

fn dynamic(n: usize, input: u128) {
    let expr = std::iter::repeat_n("len(b)",n).collect::<Vec<_>>().join("+");
    let data = "bytes b=slice(bytes(callvalue()),0,callvalue());";
    let answer = n as u128*input;
    let direct = measure(&format!("{data}halt {expr};"),input,answer);
    let helper = measure(&format!("fn score(bytes b)->uint{{return {expr};}}
        {data}halt score(b);"),input,answer);
    assert!(helper.0 <= direct.0+64 && helper.1 <= direct.1+4000,
        "{n} terms, bytes and gas {helper:?} vs {direct:?}");
}

#[test]
fn scalar_single_site_with_live_caller() {
    for n in [10,11,12,13,16] { scalar(n,17); }
}

#[test]
fn single_dynamic_argument() {
    for n in [10,11,12,16] { dynamic(n,32); }
}

#[test]
fn shared_large_body_stays_shared() {
    let updates = "x=x+1;".repeat(20);
    let source = |n| format!("fn bump(uint x)->uint{{{updates}return x;}}
        uint a=callvalue();{}halt a;", "a=bump(a);".repeat(n));
    let pair = measure(&source(2), 11, 51);
    let many = measure(&source(8), 11, 171);
    assert!(many.0 < pair.0*4, "bytes and gas {pair:?} vs {many:?}");
}

#[test]
fn checked_argument_still_evaluates_before_body() {
    let source = format!("fn score(bytes b)->uint{{return len(b){};}}
        halt score(slice(bytes(callvalue()),0,callvalue()));", "+1".repeat(12));
    let code = mulc::compile(&source).unwrap();
    assert_eq!(runtime::execute(&code,33), Reverted(vec![]));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10))]

    #[test]
    fn scalar_cost_scales_with_updates(n in 9usize..18, input in 0u128..10000) {
        scalar(n,input);
    }

    #[test]
    fn dynamic_cost_scales_with_reads(n in 9usize..18, input in 0u128..=32) {
        dynamic(n,input);
    }
}
