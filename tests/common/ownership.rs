#![allow(dead_code)]

#[path = "performance.rs"]
pub mod performance;

use performance::metrics::{Cost, measured};
use revm::primitives::SpecId;

pub(crate) use performance::{Case, engine::Effects, fixture, hand::Tape};

pub fn word(value: u128) -> Vec<u8> {
    ethabi::encode(&[performance::num(value)])
}

fn prefixed(count: usize, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + data.len());
    out.extend(u32::try_from(count).unwrap().to_le_bytes());
    out.extend(data);
    out
}

pub fn frame(data: &[u8]) -> Vec<u8> {
    prefixed(data.len(), data)
}

pub fn sequence(rows: &[Vec<u8>]) -> Vec<u8> {
    prefixed(rows.len(), &rows.concat())
}

pub fn compile(source: &str) -> Vec<u8> {
    mulc::compile(source).unwrap_or_else(|err| panic!("{err:#}\n{source}"))
}

pub fn case(label: &str, value: u128, expected: Vec<u8>, revert: bool, calls: usize) -> Case {
    Case {
        name: format!("{label} input={value}"),
        source: String::new(),
        value,
        expected,
        revert,
        calls,
        native: Vec::new(),
        hand: Vec::new(),
    }
}

type Contracts = [([u8; 20], Vec<u8>)];

pub fn behavior(input: &Case, code: &[u8], contracts: &Contracts) -> Effects {
    let env = &fixture().env;
    let (_, effects) = env.measure_on(input, "behavior", Some(code), SpecId::PRAGUE, contracts);
    if input.calls == 0 {
        assert!(
            effects.calls.is_empty() && effects.storage.is_empty() && effects.logs.is_empty(),
            "{}: unexpected effects {effects:?}", input.name
        );
    }
    effects
}

pub fn check(source: &str, value: u128, expected: Vec<u8>) {
    behavior(&case(source, value, expected, false, 0), &compile(source), &[]);
}

pub fn reject(source: &str, value: u128, revert: Vec<u8>) {
    behavior(&case(source, value, revert, true, 0), &compile(source), &[]);
}

#[derive(Clone, Copy, Debug)]
pub struct Stats {
    pub tx: u64,
    pub gas: u64,
    pub bytes: u64,
    pub peak: u64,
    pub copied: u64,
    pub mcopy: u64,
}

fn measure(input: &Case, code: &[u8], contracts: &Contracts, label: &str) -> (Stats, Effects) {
    let env = &fixture().env;
    let (row, effects) = env.measure_on(input, label, Some(code), SpecId::CANCUN, contracts);
    let calldata = performance::abi("multicall(bytes)", &[ethabi::Token::Bytes(code.to_vec())]);
    let [tx, gas, bytes, _, _, peak] = Cost::checked_program(&row, code, &calldata).0;
    let copied = measured(label, &row, "copied_bytes");
    let mcopy = measured(label, &row, "root_mcopy_bytes");
    (Stats { tx, gas, bytes, peak, copied, mcopy }, effects)
}

pub fn cost(input: &Case, code: &[u8], contracts: &Contracts) -> Stats {
    measure(input, code, contracts, "candidate").0
}

pub fn compare(input: &Case, candidate: &[u8], reference: &[u8], contracts: &Contracts) -> Stats {
    let (actual, effects) = measure(input, candidate, contracts, "candidate");
    let (baseline, expected) = measure(input, reference, contracts, "reference");
    assert_eq!(effects, expected, "{}: different observable effects", input.name);
    assert!(
        actual.gas <= 3 * baseline.gas && actual.tx <= 3 * baseline.tx,
        "{}: 3× execution and transaction gas limit, candidate {actual:?}, reference {baseline:?}",
        input.name
    );
    actual
}

pub fn manual(label: &str, source: &str, reference: &[u8], value: u128, expected: Vec<u8>) -> Stats {
    let input = case(label, value, expected, false, 0);
    compare(&input, &compile(source), reference, &[])
}

pub fn budget(label: &str, source: &str, equivalent: &str, value: u128, expected: Vec<u8>) -> Stats {
    assert_ne!(source.trim(), equivalent.trim(), "{label}: identical source");
    manual(label, source, &compile(equivalent), value, expected)
}
