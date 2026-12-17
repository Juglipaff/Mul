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
