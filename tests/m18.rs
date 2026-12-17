use mulc::{codegen::generate_typed, compile, lexer, parser, sema};
use proptest::prelude::*;
use revm::primitives::{U256, hex};
use sha3::{Digest, Keccak256};
use std::collections::BTreeMap;

mod runtime {
    include!("codegen/runtime.rs");
    include!("m16/observe.rs");
}

use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};

fn typed(source: &str, files: &BTreeMap<String, String>) -> sema::Analysis {
    let tokens = lexer::lex(source).unwrap();
    let ast = parser::parse(&tokens, source.len()).unwrap();
    sema::analyze(&ast, "main.mul", files).unwrap_or_else(|e| panic!("{source}\n{e}"))
}

fn emit(source: &str) -> Vec<u8> {
    let program = typed(source, &BTreeMap::new());
    let code = generate_typed(&program).unwrap_or_else(|e| panic!("{source}\n{e:#}"));
    assert_eq!(compile(source).unwrap(), code, "driver and typed emitter disagree: {source}");
    code
}

fn word(n: u128) -> Vec<u8> {
    U256::from(n).to_be_bytes::<32>().to_vec()
}

fn signed(n: i128) -> Vec<u8> {
    [vec![if n < 0 { 255 } else { 0 }; 16], n.to_be_bytes().to_vec()].concat()
}

fn frame(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(), data.to_vec()].concat()
}

fn literal(data: &[u8]) -> String {
    format!("0x{}", hex::encode(data))
}

fn expect(source: &str, value: u128, expected: Outcome) {
    let code = emit(source);
    assert_eq!(execute(&code, value), expected, "{source} at value {value}");
}

fn payloads() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        prop::sample::select(vec![0usize, 1, 19, 20, 21, 31, 32, 33, 63, 64, 65, 129]),
        0usize..96,
    ].prop_flat_map(|n| prop::collection::vec(any::<u8>(), n))
}

#[path = "m18/callers.rs"]
mod callers;
#[path = "m18/operators.rs"]
mod operators;
#[path = "m18/control.rs"]
mod control;
#[path = "m18/data.rs"]
mod data;
#[path = "m18/effects.rs"]
mod effects;
