use std::collections::BTreeMap;

use mulc::{codegen::generate_typed, lexer::lex, parser::parse, sema::analyze};
use sha3::{Digest, Keccak256};

#[path = "codegen/runtime.rs"]
mod runtime;
use runtime::{Outcome, execute};
use Outcome::{Returned, Reverted};

fn emit_with(source: &str, imports: &[(&str, &str)]) -> Vec<u8> {
    let files: BTreeMap<String, String> = imports.iter()
        .map(|(path, content)| (path.to_string(), content.to_string()))
        .collect();
    let tokens = lex(source).unwrap_or_else(|e| panic!("invalid lexer fixture {source:?}: {e}"));
    let program = parse(&tokens, source.len())
        .unwrap_or_else(|e| panic!("invalid parser fixture {source:?}: {e}"));
    let analysis = analyze(&program, "main.mul", &files)
        .unwrap_or_else(|e| panic!("invalid semantic fixture {source:?}: {e}"));
    generate_typed(&analysis)
        .unwrap_or_else(|e| panic!("generation failed for {source:?}: {e}"))
}

fn emit(source: &str) -> Vec<u8> {
    emit_with(source, &[])
}

fn expect(source: &str, value: u128, expected: Outcome) {
    let program = emit(source);
    assert_eq!(execute(&program, value), expected, "{source}\nbytecode: {program:02x?}");
}

fn word(n: u128) -> Vec<u8> {
    let mut data = vec![0; 16];
    data.extend(n.to_be_bytes());
    data
}

fn signed(n: i128) -> Vec<u8> {
    let mut data = vec![if n < 0 { 255 } else { 0 }; 16];
    data.extend(n.to_be_bytes());
    data
}

fn prefixed(count: usize, payload: &[u8]) -> Vec<u8> {
    let mut data = u32::try_from(count).unwrap().to_le_bytes().to_vec();
    data.extend(payload);
    data
}

fn bytes(payload: &[u8]) -> Vec<u8> {
    prefixed(payload.len(), payload)
}

fn literal(payload: &[u8]) -> String {
    format!("0x{}", revm::primitives::hex::encode(payload))
}

macro_rules! returns {
    ($($name:ident: $source:expr, $value:expr => $result:expr);+ $(;)?) => {
        $(
            #[test]
            fn $name() {
                expect($source, $value, Returned($result));
            }
        )+
    };
}

macro_rules! traps {
    ($($name:ident: $source:expr, $value:expr);+ $(;)?) => {
        $(
            #[test]
            fn $name() {
                expect($source, $value, Reverted(vec![]));
            }
        )+
    };
}

#[path = "codegen/scalars.rs"]
mod scalars;
#[path = "codegen/control.rs"]
mod control;
#[path = "codegen/values.rs"]
mod values;
#[path = "codegen/external.rs"]
mod external;
#[path = "codegen/abi.rs"]
mod abi;
#[path = "codegen/properties.rs"]
mod properties;
