#[path = "codegen/runtime.rs"]
mod runtime;

use ethabi::{Token, encode};
use revm::primitives::hex;
use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};
use sha3::{Digest, Keccak256};

fn num(n: u128) -> Token {
    Token::Uint(n.into())
}

fn word(n: u128) -> Vec<u8> {
    encode(&[num(n)])
}

fn bytes(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(),data.to_vec()].concat()
}

fn literal(data: &[u8]) -> String {
    format!("0x{}",hex::encode(data))
}

fn compile(source: &str) -> Vec<u8> {
    mulc::compile(source).unwrap_or_else(|e| panic!("rejected {source}: {e:#}"))
}

fn check(source: &str, input: u128, expected: Outcome) {
    assert_eq!(execute(&compile(source),input),expected,"{source} with callvalue={input}");
}

fn counter(body: &str) -> String {
    format!("fn tick()->uint{{
        (bool ok,bytes data)=call({},0,0x);
        if(!ok){{revert 'counter';}}
        return uint(data);
    }} {body}",literal(&runtime::COUNTER))
}

macro_rules! cases {
    ($($name:ident: $source:expr, $input:expr => $result:expr;)+) => {$(
        #[test]
        fn $name() {
            check($source,$input,$result);
        }
    )+};
}

#[path = "m14_2/lifetimes.rs"]
mod lifetimes;
#[path = "m14_2/boundaries.rs"]
mod boundaries;
#[path = "m14_2/properties.rs"]
mod properties;
#[path = "m14_2/performance.rs"]
mod performance;
