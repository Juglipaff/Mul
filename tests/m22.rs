#[path = "codegen/runtime.rs"]
mod runtime;
#[path = "m11/support.rs"]
mod support;

use ethabi::{ParamType as P, Token as T, decode, encode, short_signature};
use mulc::sema::ErrorKind;
use proptest::prelude::*;
use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};
use serde_json::Value;
use sha3::{Digest, Sha3_256};
use support::{literal, resolve, word};

#[path = "corpus/sweep.rs"]
mod sweep;
#[path = "corpus/scenarios.rs"]
mod scenarios;
#[path = "corpus/invalid.rs"]
mod invalid;
#[path = "corpus/properties.rs"]
mod properties;

macro_rules! fixtures {
    ($($key:literal),+) => {
        const ABIS: &[(&str, &str)] = &[$(
            ($key, include_str!(concat!("corpus/abis/", $key, ".json")))
        ),+];
    };
}

fixtures!("USDC", "USDT", "BAYC", "WETH", "Router02", "SwapRouter", "Pool", "ENS");

fn abi(key: &str) -> &'static str {
    ABIS.iter().find(|(name, _)| *name == key).unwrap().1
}

fn compile(source: &str, files: &[(&str, &str)]) -> Vec<u8> {
    let analysis = resolve("main.mul", source, files)
        .unwrap_or_else(|e| panic!("{source}\n{e}"));
    mulc::codegen::generate_typed(&analysis).unwrap_or_else(|e| panic!("{source}\n{e:#}"))
}

fn run(key: &str, body: &str, value: u128, expected: Outcome) {
    let source = format!("import api from 'item.json';{body}");
    let code = compile(&source, &[("item.json", abi(key))]);
    assert_eq!(execute(&code, value), expected, "{key}: {body}");
}

fn num(n: u128) -> T {
    T::Uint(n.into())
}

fn addr(byte: u8) -> T {
    T::Address([byte; 20].into())
}

fn framed(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(), data.to_vec()].concat()
}

fn calldata(name: &str, types: &[P], args: &[T]) -> Vec<u8> {
    let mut result = short_signature(name, types).to_vec();
    result.extend(encode(args));
    result
}

fn check_input(data: &[u8], name: &str, types: &[P], args: &[T]) {
    assert_eq!(data, calldata(name, types, args), "{name}");
    assert_eq!(decode(types, &data[4..]).unwrap(), args, "{name}");
}

fn unframe(result: Outcome) -> Vec<u8> {
    let Returned(raw) = result else { panic!("expected bytes, got {result:?}") };
    assert_eq!(raw[..4], ((raw.len() - 4) as u32).to_le_bytes());
    raw[4..].to_vec()
}

#[test]
fn pinned_mainnet_abi_files_match_manifest() {
    let entries: Value = serde_json::from_str(include_str!("corpus/manifest.json")).unwrap();
    assert_eq!(entries.as_object().unwrap().len(), ABIS.len());
    for &(key, text) in ABIS {
        let m = &entries[key];
        assert_eq!(m["chain_id"], 1);
        assert!(m["deployment_block"].as_u64().unwrap() > 0);
        for field in ["contract", "compiler", "source", "license"] {
            assert!(!m[field].as_str().unwrap().is_empty(), "{key}: {field}");
        }
        for (field, size) in [("endpoint", 20), ("abi_address", 20), ("deployment_tx", 32)] {
            let hex = m[field].as_str().unwrap().strip_prefix("0x").unwrap();
            assert_eq!(revm::primitives::hex::decode(hex).unwrap().len(), size);
        }
        assert!(m["source"].as_str().unwrap().ends_with(m["abi_address"].as_str().unwrap()));
        assert_eq!(m["abi_sha3_256"], format!("{:x}", Sha3_256::digest(text.as_bytes())), "{key}");
    }
}
