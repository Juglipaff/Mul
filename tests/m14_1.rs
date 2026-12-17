#[path = "codegen/runtime.rs"]
mod runtime;
#[path = "../benches/m13/engine.rs"]
mod engine;
#[path = "../benches/m13/hand.rs"]
mod hand;
#[path = "../benches/m13/workloads.rs"]
mod workloads;

use engine::Env;
use workloads::Case;
use ethabi::{Token, encode};
use revm::primitives::{Address, hex};
use serde_json::{Value, json};
use sha3::{Digest, Keccak256};
use std::collections::BTreeMap;
use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};

const FUNDS: u128 = 100_001;
const RESERVE_IN: u128 = 1_000_000;
const RESERVE_OUT: u128 = 2_000_000;

fn num(n: u128) -> Token {
    Token::Uint(n.into())
}

fn word(n: u128) -> Vec<u8> {
    encode(&[num(n)])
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

fn signed(n: i128) -> Vec<u8> {
    [vec![if n < 0 {255} else {0};16],n.to_be_bytes().to_vec()].concat()
}

fn bytes(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(),data.to_vec()].concat()
}

fn hex_literal(data: &[u8]) -> String {
    format!("0x{}",hex::encode(data))
}

fn compile(source: &str) -> Vec<u8> {
    mulc::compile(source).unwrap_or_else(|e| panic!("rejected {source}: {e:#}"))
}

fn run(source: &str, cases: &[(u128,Outcome)]) {
    let code = compile(source);
    for (input,expected) in cases {
        assert_eq!(&execute(&code,*input),expected,"{source} with callvalue={input}");
    }
}

fn counter(body: &str) -> String {
    format!("fn tick()->uint{{
        (bool ok,bytes data)=call({},0,0x);
        if(!ok){{revert 'counter';}}
        return uint(data);
    }} {body}",hex_literal(&runtime::COUNTER))
}

macro_rules! examples {
    ($($name:ident: $source:expr, $input:expr => $result:expr;)+) => {$(
        #[test]
        fn $name() {
            run($source,&[($input,$result)]);
        }
    )+};
}

#[path = "m14_1/scalars.rs"]
mod scalars;
#[path = "m14_1/boundaries.rs"]
mod boundaries;
#[path = "m14_1/properties.rs"]
mod properties;
#[path = "m14_1/performance.rs"]
mod performance;
