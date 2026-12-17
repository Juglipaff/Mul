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
