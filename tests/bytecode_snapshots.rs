#[allow(dead_code)]
mod common;
#[path = "common/snapshots.rs"]
mod snapshot;

#[allow(dead_code)]
mod runtime {
    include!("common/runtime.rs");
    include!("common/observe.rs");
}

use ethabi::{Token, encode};
use proptest::prelude::*;
use revm::primitives::hex;
use runtime::{COUNTER, ECHO, USER, VM, Outcome::{Returned, Reverted}, execute};
use serde_json::json;
use sha3::{Digest, Keccak256};
use std::sync::OnceLock;

macro_rules! catalog {
    ($($name:ident),+ $(,)?) => {
        const NAMES: &[&str] = &[$(stringify!($name)),+];

        $(
            fn $name() -> &'static [u8] {
                static CODE: OnceLock<Vec<u8>> = OnceLock::new();
                CODE.get_or_init(|| snapshot::library(&snapshot::fixtures(), stringify!($name)))
            }

            mod $name {
                #[test]
                fn exact_v1_bytecode() {
                    super::snapshot::assert_code(stringify!($name), super::$name());
                }

                #[test]
                fn cli_and_library_agree() {
                    super::check_cli(stringify!($name), super::$name());
                }
            }
        )+
    };
}

catalog! {
    composite_mutation,
    create2_address,
    create_value,
    custom_error,
    module_imports,
    mutual_recursion,
    nested_dynamic_decode,
    overloaded_selectors,
    short_circuit_calls,
    signed_arithmetic,
}

fn check_cli(name: &str, expected: &[u8]) {
    let dir = common::Workspace::new();
    let root = snapshot::fixtures();
    let entry = root.join(format!("{name}.mul"));
    let result = dir.run(&[
        "--import-root", root.to_str().unwrap(), entry.to_str().unwrap(), "result.bin",
    ]);
    assert!(result.status.success(), "{name}: {}", String::from_utf8_lossy(&result.stderr));
    let actual = snapshot::read(&dir.0.join("result.bin"));
    assert!(actual == expected, "{name}: CLI output differs from library output");
}

#[test]
fn every_fixture_has_a_catalog_entry() {
    let mut names = NAMES.to_vec();
    names.sort();
    assert_eq!(snapshot::inventory(&snapshot::fixtures(), "mul"), names);
}

fn num(n: u128) -> Token {
    Token::Uint(n.into())
}

fn word(n: u128) -> Vec<u8> {
    encode(&[num(n)])
}

fn signed(n: i128) -> Vec<u8> {
    let mut bytes = vec![if n < 0 { 0xff } else { 0 }; 16];
    bytes.extend(n.to_be_bytes());
    bytes
}

fn framed(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(), data.to_vec()].concat()
}

fn selector(signature: &str) -> Vec<u8> {
    Keccak256::digest(signature.as_bytes())[..4].to_vec()
}

fn check_create(value: u128) {
    let payload = encode(&[num(1), num(value), num(0)]);
    assert_eq!(execute(create_value(), value), Returned(framed(&payload)));
}

fn check_create2(salt: u128) {
    let init_hash = Keccak256::digest([0x60, 0x01, 0x5f, 0xf3]);
    let preimage = [vec![0xff], VM.to_vec(), word(salt), init_hash.to_vec()].concat();
    let address = Keccak256::digest(preimage)[12..].to_vec();
    assert_eq!(execute(create2_address(), salt), Returned(address));
}

fn check_signed(value: u64) {
    let n = i128::from(value) - 17;
    let payload = [signed(n / 3), signed(n % 3), signed(n >> 1), word((n < 0) as u128)].concat();
    assert_eq!(execute(signed_arithmetic(), value.into()), Returned(framed(&payload)));
}

fn check_nested(value: u64) {
    let rows = Token::Array(vec![
        Token::Array(vec![]),
        Token::Array(vec![num(value.into()), num(42)]),
        Token::Array(vec![num(9)]),
    ]);
    let mut input = encode(&[rows, Token::Bytes(b"tail".to_vec())]);
    let payload = if value == 0 {
        input.push(0);
        vec![]
    } else {
        [2u32.to_le_bytes().to_vec(), word(value.into()), word(42)].concat()
    };
    let expected = runtime::model(&json!({
        "value": value, "revert": value == 0, "payload": hex::encode(payload),
        "calls": [[hex::encode(ECHO), 0, hex::encode(input)]]
    }));
    assert_eq!(runtime::observe(nested_dynamic_decode(), value).0, expected);
}

fn check_error(value: u128) {
    let expected = if value == 0 {
        vec![]
    } else {
        let mut reason = selector("Denied(address,uint256)");
        reason.extend(encode(&[Token::Address(USER.into()), num(value)]));
        framed(&reason)
    };
    assert_eq!(execute(custom_error(), value), Reverted(expected));
}

#[test]
fn overloads_and_error_use_canonical_signatures() {
    let bytes = [
        selector("lookup(uint256)"),
        selector("lookup(address)"),
        selector("Denied(address,uint256)"),
    ].concat();
    assert_eq!(execute(overloaded_selectors(), 0), Returned(framed(&bytes)));
}

fn check_recursion(n: u128) {
    let expected = if n > 12 {
        Reverted(framed(b"depth"))
    } else {
        let sum = (0..n).map(|i| (n - i) * if i % 2 == 0 { 1 } else { 2 }).sum();
        Returned(word(sum))
    };
    assert_eq!(execute(mutual_recursion(), n), expected);
}

fn check_mutation(value: u128) {
    let batch = |amounts: Vec<Token>, memo: &[u8]| {
        Token::Array(vec![Token::Tuple(vec![Token::Array(amounts), Token::Bytes(memo.to_vec())])])
    };
    let payload = encode(&[
        batch(vec![num(value), num(7)], b"old"),
        batch(vec![num(value + 1), num(7), num(9)], b"old!"),
    ]);
    assert_eq!(execute(composite_mutation(), value), Returned(framed(&payload)));
}

fn check_modules(value: u128) {
    assert_eq!(execute(module_imports(), value), Returned(word(value * 3 + value / 4)));
}

fn check_calls(value: u64) {
    let markers = match value {
        0 => vec![2],
        1 => vec![1],
        _ => vec![1, 2],
    };
    let calls: Vec<_> = markers.into_iter()
        .map(|marker| json!([hex::encode(COUNTER), 0, hex::encode(word(marker))]))
        .collect();
    let payload = encode(&[Token::Bool(value != 0), Token::Bool(value != 0)]);
    let expected = runtime::model(&json!({
        "value": value, "revert": false, "payload": hex::encode(framed(&payload)), "calls": calls
    }));
    assert_eq!(runtime::observe(short_circuit_calls(), value).0, expected);
}

#[test]
fn create_transfers_endowment_and_create2_uses_full_salt() {
    for value in [0, 1, 256, u128::MAX] {
        check_create(value);
        check_create2(value);
    }
}

#[test]
fn signed_quotients_remainders_and_shifts_cross_zero() {
    for value in [0, 1, 14, 15, 16, 17, 18, 19, 20, u64::MAX] {
        check_signed(value);
    }
}

#[test]
fn nested_arrays_round_trip_and_trailing_byte_reverts() {
    for value in [0, 1, u64::MAX] {
        check_nested(value);
    }
}

#[test]
fn error_preserves_arguments_and_rejects_wrong_selector() {
    for value in [0, 1, u64::MAX as u128] {
        check_error(value);
    }
}

#[test]
fn both_recursive_paths_and_depth_guard() {
    for n in 0..=13 {
        check_recursion(n);
    }
}

#[test]
fn nested_writes_preserve_saved_batch() {
    for value in [0, 255, u64::MAX as u128] {
        check_mutation(value);
    }
}

#[test]
fn transitive_imports_share_order_type_and_round_fee_down() {
    for value in [0, 3, 4, 5, u64::MAX as u128] {
        check_modules(value);
    }
}

#[test]
fn short_circuit_skips_each_side_effect_independently() {
    for value in [0, 1, 2] {
        check_calls(value);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn creation_matches_endowment_and_address_rules(value in any::<u128>()) {
        check_create(value);
        check_create2(value);
    }

    #[test]
    fn arithmetic_matches_integer_model(value in prop_oneof![0u64..35, any::<u64>()]) {
        check_signed(value);
        check_modules(value.into());
    }

    #[test]
    fn dynamic_values_match_independent_abi_encoding(value in any::<u64>()) {
        check_mutation(value.into());
        check_nested(value);
        check_error(value.into());
    }

    #[test]
    fn conditional_effects_match_call_model(value in prop_oneof![0u64..3, any::<u64>()]) {
        check_calls(value);
    }
}
