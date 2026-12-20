use ethabi::{Token, encode};
use revm::primitives::{Address, hex};
use serde_json::{Value, json};
use sha3::{Digest, Keccak256};
use std::{collections::BTreeMap, sync::OnceLock};

#[path = "metrics.rs"]
pub mod metrics;
pub use metrics::Cost;

pub mod engine {
    include!("../../benches/performance/engine.rs");

    pub fn trace(effects: &Effects, sender: Address, calls: &[(Address, Vec<u8>)]) {
        let expected = calls.iter().map(|(to, data)| (sender, *to, U256::ZERO, data.clone())).collect::<Vec<_>>();
        assert_eq!(effects.calls, expected, "ordered targets, value and exact calldata");
    }
}

#[path = "../../benches/performance/hand.rs"]
pub mod hand;
#[path = "../../benches/performance/workloads.rs"]
mod workloads;

pub use engine::Env;
pub use workloads::Case;

pub const FUNDS: u128 = 100_001;
const RESERVE_IN: u128 = 1_000_000;
const RESERVE_OUT: u128 = 2_000_000;

pub fn num(n: u128) -> Token {
    Token::Uint(n.into())
}

fn word(n: u128) -> Vec<u8> {
    encode(&[num(n)])
}

pub fn address(a: Address) -> Token {
    Token::Address(ethabi::Address::from_slice(a.as_slice()))
}

pub fn selector(signature: &str) -> Vec<u8> {
    Keccak256::digest(signature.as_bytes())[..4].to_vec()
}

pub fn abi(signature: &str, args: &[Token]) -> Vec<u8> {
    [selector(signature), encode(args)].concat()
}

pub struct Fixture {
    pub env: Env,
    pub imports: BTreeMap<String, String>,
    pub cases: BTreeMap<String, Case>,
    pub baseline: BTreeMap<String, Cost>,
    samples: BTreeMap<String, OnceLock<Comparison>>,
}

pub struct Comparison {
    pub actual: Value,
    pub manual: Value,
    pub effects: engine::Effects,
}

pub fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let (env, imports, _) = Env::fixture();
        let mut cases = BTreeMap::new();
        for case in workloads::all(&env) {
            let name = case.name.clone();
            assert!(cases.insert(name.clone(), case).is_none(), "duplicate workload {name}");
        }
        let baseline = metrics::references(
            include_str!("../fixtures/benchmark_baseline.txt"),
            "case tx_gas execution_gas program_bytes calldata_gas steps peak_frame_bytes",
        ).into_iter().map(|(name, values)| (name, Cost(values))).collect::<BTreeMap<_, _>>();
        assert_eq!(baseline.len(), 88);
        assert!(baseline.keys().eq(cases.keys()), "benchmark workload manifest changed");
        let samples = cases.keys().map(|name| (name.clone(), OnceLock::new())).collect();
        Fixture { env, imports, cases, baseline, samples }
    })
}

impl Fixture {
    fn compare(&self, name: &str, source: &str) -> Comparison {
        let case = &self.cases[name];
        let tokens = mulc::lexer::lex(source).unwrap_or_else(|e| panic!("{name}: {e}"));
        let ast = mulc::parser::parse(&tokens, source.len()).unwrap_or_else(|e| panic!("{name}: {e}"));
        let typed = mulc::sema::analyze(&ast, "main.mul", &self.imports)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let code = mulc::codegen::generate_typed(&typed).unwrap_or_else(|e| panic!("{name}: {e:#}"));
        let (_, native) = self.env.measure(case, "Solidity", None);
        let (manual, reference) = self.env.measure(case, "handwritten", Some(&case.hand));
        let (actual, effects) = self.env.measure(case, "Mul", Some(&code));
        assert_eq!(effects, reference, "{name}: handwritten V1 effects");
        assert_eq!(effects, native, "{name}: Solidity effects");
        Comparison { actual, manual, effects }
    }

    pub fn sample(&self, name: &str) -> &Comparison {
        let slot = self.samples.get(name).unwrap_or_else(|| panic!("unknown workload {name}"));
        slot.get_or_init(|| self.compare(name, &self.cases[name].source))
    }
}

pub fn workload(name: &str, source: Option<&str>) -> Cost {
    let f = fixture();
    match source {
        Some(src) => Cost::read(&f.compare(name, src).actual),
        None => Cost::read(&f.sample(name).actual),
    }
}

pub fn sample(source: &str, value: u128, expected: &[u8], calls: usize) -> (Cost, engine::Effects) {
    let case = Case {
        name: format!("{source} (value {value}, calls {calls})"),
        source: source.into(), value, expected: expected.to_vec(), calls,
        native: vec![], hand: vec![], revert: false,
    };
    let code = mulc::compile(source).unwrap_or_else(|e| panic!("{}: {e:#}", case.name));
    let (row, effects) = fixture().env.measure(&case, "Mul", Some(&code));
    (Cost::read(&row), effects)
}

pub fn measure(source: &str, value: u128, expected: &[u8]) -> (Cost, engine::Effects) {
    sample(source, value, expected, 0)
}

pub fn within(name: &str, actual: Cost, control: Cost, allowance: [u64; 6]) {
    let cap = Cost(std::array::from_fn(|i| control.0[i] + allowance[i]));
    let issues = actual.excess(cap);
    assert!(issues.is_empty(), "{name}: {}\nactual {actual:?}, reference {control:?}", issues.join(", "));
}

pub fn equivalent(source: &str, control: &str, value: u128, expected: Vec<u8>, allowance: [u64; 6]) {
    let (actual, effects) = measure(source, value, &expected);
    let (baseline, reference) = measure(control, value, &expected);
    assert_eq!(effects, reference, "{source}");
    within(source, actual, baseline, allowance);
}
