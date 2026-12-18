mod common;
#[allow(dead_code)]
#[path = "common/chain.rs"]
mod chain;

mod runtime {
    include!("common/runtime.rs");
    include!("common/observe.rs");
}

use common::Workspace;
use ethabi::{Token, encode};
use revm::primitives::hex;
use sha3::{Digest, Keccak256};
use std::{fs, path::{Path, PathBuf}, sync::OnceLock};

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples")
}

fn snapshots() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots")
}

fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn library(root: &Path, name: &str) -> Vec<u8> {
    let dir = Workspace::new();
    let entry = root.join(format!("{name}.mul"));
    let out = dir.0.join("output.bin");
    mulc::SourcePolicy {
        import_root: Some(root.to_owned()),
        ..Default::default()
    }.compile_to_file(&entry, &out).unwrap_or_else(|e| panic!("{}: {e:#}", entry.display()));
    let code = read(&out);
    assert!(!code.is_empty(), "{name} emitted empty bytecode");
    code
}

macro_rules! catalog {
    ($($name:ident => [$($dep:literal),*]),+ $(,)?) => {
        const NAMES: &[&str] = &[$(stringify!($name)),+];

        $(
            fn $name() -> &'static [u8] {
                static CODE: OnceLock<Vec<u8>> = OnceLock::new();
                CODE.get_or_init(|| library(&examples(), stringify!($name)))
            }

            mod $name {
                #[test]
                fn portable_cli_and_library_output() {
                    super::portable(stringify!($name), &[$($dep),*], super::$name());
                }

                #[test]
                fn exact_v1_bytecode() {
                    let expected = super::golden(stringify!($name));
                    assert_eq!(super::$name(), expected.as_slice(), "{}", stringify!($name));
                }
            }
        )+
    };
}

catalog! {
    empty => [],
    answer => [],
    hello => [],
    rejected => [],
    value => [],
    sender => [],
    chain_id => [],
    affine => [],
    fibonacci => [],
    factorial => [],
    hash_suffix => [],
    checked_add => ["lib/math.mul"],
    orders => [],
    transfer => ["abi/ERC20.json"],
    atomic => [],
}

fn golden(name: &str) -> Vec<u8> {
    let file = snapshots().join(format!("{name}.hex"));
    let data = read(&file);
    let text = std::str::from_utf8(&data).expect("snapshot must contain ASCII hex").trim();
    assert!(!text.is_empty() && text.bytes().all(|b| b.is_ascii_hexdigit()), "{}", file.display());
    hex::decode(text).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

fn portable(name: &str, deps: &[&str], expected: &[u8]) {
    let dir = Workspace::new();
    let root = dir.0.join("Mul examples λ");
    fs::create_dir(&root).unwrap();
    let file = format!("{name}.mul");
    let source = String::from_utf8(read(&examples().join(&file))).unwrap();
    assert!(!source.trim().is_empty(), "{name} missing source");
    fs::write(root.join(&file), &source).unwrap();
    for dep in deps {
        let target = root.join(dep);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, read(&examples().join(dep))).unwrap();
    }
    if deps.is_empty() {
        assert_eq!(mulc::compile(&source).unwrap(), expected, "{name}");
    }
    assert_eq!(library(&root, name), expected, "{name}");
    let input = format!("Mul examples λ/{file}");
    for args in [
        vec![input.as_str(), "plain.bin"],
        vec!["--import-root", "Mul examples λ", input.as_str(), "restricted.bin"],
    ] {
        let result = dir.run(&args);
        assert!(result.status.success(), "{name}: {}", String::from_utf8_lossy(&result.stderr));
        assert_eq!(read(&dir.0.join(*args.last().unwrap())), expected, "{name}");
    }
}

fn inventory(root: &Path, extension: &str) -> Vec<String> {
    let mut names = Vec::new();
    for entry in fs::read_dir(root).unwrap_or_else(|e| panic!("{}: {e}", root.display())) {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == extension) {
            names.push(path.file_stem().unwrap().to_str().unwrap().to_owned());
        }
    }
    names.sort();
    names
}

#[test]
fn every_top_level_program_has_a_catalog_entry() {
    let mut names = NAMES.to_vec();
    names.sort();
    assert_eq!(inventory(&examples(), "mul"), names);
}

#[test]
fn every_catalog_entry_has_one_snapshot_and_no_orphans() {
    let mut names = NAMES.to_vec();
    names.sort();
    assert_eq!(inventory(&snapshots(), "hex"), names);
}

fn missing_dependency(name: &str, dep: &str) {
    let dir = Workspace::new();
    let file = format!("{name}.mul");
    fs::write(dir.0.join(&file), read(&examples().join(&file))).unwrap();
    fs::write(dir.0.join("out.bin"), b"previous").unwrap();
    let out = dir.run(&["--import-root", ".", &file, "out.bin"]);
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && error.contains(dep), "{name}: {error}");
    assert_eq!(read(&dir.0.join("out.bin")), b"previous");
}

#[test]
fn checked_add_requires_its_math_module() {
    missing_dependency("checked_add", "math.mul");
}

#[test]
fn transfer_requires_its_abi() {
    missing_dependency("transfer", "ERC20.json");
}

mod behavior {
    use super::*;
    use chain::{bytes, num, word};
    use ethabi::Uint;
    use proptest::prelude::*;
    use runtime::{Outcome::{Returned, Reverted}, execute};

    #[test]
    fn empty_exit_has_no_payload() {
        assert_eq!(execute(empty(), 0), Returned(vec![]));
    }

    #[test]
    fn answer_is_one_big_endian_word() {
        assert_eq!(execute(answer(), 0), Returned(word(42)));
    }

    #[test]
    fn greeting_is_length_prefixed_utf8() {
        assert_eq!(execute(hello(), 1), Returned(bytes(b"Mul")));
    }

    #[test]
    fn explicit_revert_preserves_reason() {
        assert_eq!(execute(rejected(), 1), Reverted(bytes(b"stop")));
    }

    #[test]
    fn sender_is_the_external_caller() {
        assert_eq!(execute(sender(), 17), Returned(runtime::USER.to_vec()));
    }

    #[test]
    fn local_chain_identifier_is_a_word() {
        assert_eq!(execute(chain_id(), 0), Returned(word(31337)));
    }

    fn check_value(n: u128) {
        assert_eq!(execute(super::value(), n), Returned(word(n)), "input {n}");
    }

    fn check_affine(n: u128) {
        let result = Uint::from(n) * Uint::from(3u64) + Uint::from(7u64);
        assert_eq!(execute(affine(), n), Returned(encode(&[Token::Uint(result)])), "input {n}");
    }

    #[test]
    fn arithmetic_preserves_carry_beyond_128_bits() {
        for n in [0, 1, 1 << 127, u128::MAX] {
            check_value(n);
            check_affine(n);
        }
    }

    const FIB: [u128; 31] = [
        0, 1, 1, 2, 3, 5, 8, 13, 21, 34, 55, 89, 144, 233, 377, 610, 987,
        1597, 2584, 4181, 6765, 10946, 17711, 28657, 46368, 75025, 121393,
        196418, 317811, 514229, 832040,
    ];

    #[test]
    fn fibonacci_matches_entire_plan_domain_on_one_binary() {
        for (n, result) in FIB.into_iter().enumerate() {
            assert_eq!(execute(fibonacci(), n as u128), Returned(word(result)), "fib({n})");
        }
    }

    #[test]
    fn recursive_factorial_handles_both_base_cases_and_larger_products() {
        for n in 0u128..=20 {
            assert_eq!(execute(factorial(), n), Returned(word((1..=n).product())), "{n}!");
        }
    }

    #[test]
    fn bounded_examples_reject_large_inputs_before_iteration_or_recursion() {
        for (code, limit) in [(fibonacci(), 30u128), (factorial(), 20), (orders(), 8)] {
            for n in [limit + 1, u128::MAX] {
                assert_eq!(execute(code, n), Reverted(bytes(b"range")), "limit {limit}, n={n}");
            }
        }
    }

    fn check_sum(n: u128) {
        let (sum, overflow) = (Uint::MAX - Uint::from(10u64)).overflowing_add(Uint::from(n));
        let expected = if overflow {
            Reverted(bytes(b"add"))
        } else {
            Returned(encode(&[Token::Uint(sum)]))
        };
        assert_eq!(execute(checked_add(), n), expected, "MAX - 10 + {n}");
    }

    #[test]
    fn imported_math_distinguishes_maximum_from_wraparound() {
        for n in [0, 9, 10, 11, u128::MAX, 1] {
            check_sum(n);
        }
    }

    fn check_hash(n: u128) {
        let data = word(n);
        let len = (n % 33) as usize;
        let digest = Keccak256::digest(&data[32 - len..]);
        assert_eq!(execute(hash_suffix(), n), Returned(bytes(&digest)), "n={n}, length={len}");
    }

    #[test]
    fn keccak_hashes_only_the_selected_bytes_including_leading_zeros() {
        for n in 0..=33 {
            check_hash(n);
        }
    }

    fn batch(n: u128, maker: Token) -> Vec<u8> {
        let items = (0..n).map(|i| {
            let memo = word(i + 1)[32 - i as usize..].to_vec();
            Token::Tuple(vec![maker.clone(), num(i + 1), Token::Bytes(memo)])
        }).collect();
        bytes(&encode(&[Token::Array(items)]))
    }

    #[test]
    fn dynamic_order_array_matches_independent_abi_encoder() {
        let maker = Token::Address(runtime::USER.into());
        for n in 0..=8 {
            assert_eq!(execute(orders(), n), Returned(batch(n, maker.clone())), "count={n}");
        }
    }

    #[test]
    fn deployed_interpreter_runs_the_published_binaries() {
        let fib = fibonacci();
        let batch_code = orders();
        let sum = checked_add();
        chain::scenario(|c| {
            for (n, expected) in FIB.into_iter().enumerate() {
                assert_eq!(c.simulate(fib, n as u128), Ok(word(expected)));
            }
            assert_eq!(c.simulate(fib, 31), Err(bytes(b"range")));
            assert_eq!(c.simulate(sum, 10), Ok(vec![255; 32]));
            assert_eq!(c.simulate(sum, 11), Err(bytes(b"add")));
            assert_eq!(c.simulate(sender(), 0), Ok(chain::raw(&c.user)));
            assert_eq!(c.simulate(batch_code, 4), Ok(batch(4, chain::addr(&c.user))));
            assert_eq!(c.simulate(rejected(), 0), Err(bytes(b"stop")));
        });
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 48, failure_persistence: None, ..Default::default()
        })]

        #[test]
        fn arbitrary_call_values_round_trip(n in any::<u128>()) {
            check_value(n);
        }

        #[test]
        fn affine_expression_uses_word_arithmetic(n in any::<u128>()) {
            check_affine(n);
        }

        #[test]
        fn arbitrary_slices_match_keccak(n in any::<u128>()) {
            check_hash(n);
        }

        #[test]
        fn checked_math_matches_unsigned_overflow(n in prop_oneof![0u128..=11, any::<u128>()]) {
            check_sum(n);
        }

        #[test]
        fn repeated_calls_keep_independent_results(inputs in prop::collection::vec(0usize..=31, 1..9)) {
            for n in inputs {
                let expected = FIB.get(n).map_or_else(|| Reverted(bytes(b"range")), |x| Returned(word(*x)));
                prop_assert_eq!(execute(fibonacci(), n as u128), expected);
            }
        }
    }
}

mod effects {
    use super::*;
    use chain::{bytes, num, word};
    use proptest::prelude::*;
    use runtime::{COUNTER, ECHO, FAIL, USER};
    use serde_json::{Value, json};

    fn call(target: [u8; 20], amount: u64, input: &[u8]) -> Value {
        json!([hex::encode(target), amount, hex::encode(input)])
    }

    fn check(code: &[u8], value: u64, revert: bool, payload: &[u8], calls: Vec<Value>) {
        let expected = runtime::model(&json!({
            "value": value,
            "revert": revert,
            "payload": hex::encode(payload),
            "calls": calls,
        }));
        assert_eq!(runtime::observe(code, value).0, expected, "value={value}");
    }

    fn check_transfer(amount: u64) {
        let mut calldata = vec![0xa9, 0x05, 0x9c, 0xbb];
        calldata.extend(encode(&[Token::Address(USER.into()), num(amount.into())]));
        check(transfer(), amount, false, &bytes(&calldata), vec![call(ECHO, 0, &calldata)]);
    }

    #[test]
    fn erc20_transfer_echoes_exact_selector_recipient_and_amount_without_sending_eth() {
        for amount in [0, 1, 255, 256, u64::MAX] {
            check_transfer(amount);
        }
    }

    fn check_atomic(value: u64) {
        let abort = value % 2 == 1;
        let mut calls = vec![call(COUNTER, value / 2, b"first")];
        if abort {
            calls.push(call(FAIL, 0, b"cancel"));
            check(atomic(), value, true, &bytes(b"cancel"), calls);
        } else {
            calls.push(call(COUNTER, value / 2, b"second"));
            check(atomic(), value, false, &word(2), calls);
        }
    }

    #[test]
    fn even_payment_commits_both_transfers_writes_and_logs_in_order() {
        for value in [0, 2, 100, u64::MAX - 1] {
            check_atomic(value);
        }
    }

    #[test]
    fn odd_payment_bubbles_failure_and_rolls_back_first_call() {
        for value in [1, 3, 101, u64::MAX] {
            check_atomic(value);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 48, failure_persistence: None, ..Default::default()
        })]

        #[test]
        fn arbitrary_transfer_amounts_preserve_full_calldata(amount in any::<u64>()) {
            check_transfer(amount);
        }

        #[test]
        fn adjacent_payments_commit_or_roll_back_as_one_unit(half in 0u64..=u64::MAX / 2) {
            check_atomic(half * 2);
            check_atomic(half * 2 + 1);
        }
    }
}

