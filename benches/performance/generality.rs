#[allow(dead_code)]
mod catalog {
    include!("main.rs");

    pub(super) use engine::{Effects, Env as Fixture};
    pub(super) use workloads::Case as Input;
    pub(super) mod reference {
        #[allow(unused_imports)]
        pub(crate) use super::hand::*;
    }

    pub(super) fn changes(candidate: &Value, reference: &Value) -> Value {
        delta(candidate, reference)
    }
}

use catalog::{Effects, Fixture, Input, reference as hand};
use hand::Tape;
use ethabi::{Token, encode};
use revm::primitives::{Address, SpecId, U256, hex};
use serde_json::{Value, json};
use sha3::{Digest, Keccak256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, OnceLock};

#[path = "array_variants.rs"]
mod array_variants;
#[path = "layout_variants.rs"]
mod layout_variants;
#[path = "reply_variants.rs"]
mod reply_variants;
#[path = "scalar_variants.rs"]
mod scalar_variants;

const FAMILIES: &[&str] = &[
    "opaque", "staged", "scratch", "growth", "packing",
    "ragged", "consecutive", "snapshot", "cyclic", "deferred", "projection",
    "digest", "scalar_bytes", "addition", "reduction", "recursion", "input_bits",
    "dispatch", "array_reduction",
];

fn num(value: u128) -> Token {
    Token::Uint(value.into())
}

fn word(value: u128) -> Vec<u8> {
    encode(&[num(value)])
}

fn frame(data: &[u8]) -> Vec<u8> {
    [u32::try_from(data.len()).unwrap().to_le_bytes().as_slice(), data].concat()
}

#[derive(Clone, Debug)]
struct Variant {
    family: &'static str,
    name: String,
    source: String,
    control: String,
    value: u128,
    expected: Vec<u8>,
    revert: bool,
    calls: usize,
    contracts: Vec<([u8; 20], Vec<u8>)>,
    trace: Option<Vec<([u8; 20], u128, Vec<u8>)>>,
    hand: Option<Vec<u8>>,
    control_hand: Option<Vec<u8>>,
    held_out: bool,
    stage: Option<(String, &'static str)>,
}

impl Variant {
    fn new(
        family: &'static str, name: impl Into<String>, source: impl Into<String>,
        control: impl Into<String>, value: u128, expected: Vec<u8>,
    ) -> Self {
        Self {
            family, name: name.into(), source: source.into(), control: control.into(),
            value, expected, revert: false, calls: 0, contracts: Vec::new(), trace: None,
            hand: None, control_hand: None, held_out: false, stage: None,
        }
    }

    fn held_out(mut self) -> Self {
        self.held_out = true;
        self
    }

    fn reverting(mut self) -> Self {
        self.revert = true;
        self
    }


    fn trace(mut self, calls: Vec<([u8; 20], u128, Vec<u8>)>) -> Self {
        self.calls = calls.len();
        self.trace = Some(calls);
        self
    }

    fn hand(mut self, code: Vec<u8>) -> Self {
        assert!(!code.is_empty());
        self.hand = Some(code);
        self
    }

    fn stage(mut self, group: impl Into<String>, stage: &'static str) -> Self {
        self.stage = Some((group.into(), stage));
        self
    }

    fn contract(mut self, address: [u8; 20], code: Vec<u8>) -> Self {
        assert!(!self.contracts.iter().any(|(a, _)| *a == address));
        self.contracts.push((address, code));
        self
    }

    fn reply(self, target: [u8; 20], data: Vec<u8>, success: bool) -> Self {
        let [hi, lo] = u16::try_from(data.len()).unwrap().to_be_bytes();
        let mut code = vec![0x61, hi, lo, 0x80, 0x60, 10, 0x5f, 0x39, 0x5f, if success { 0xf3 } else { 0xfd }];
        code.extend(data);
        self.contract(target, code)
    }

    fn key(&self) -> String {
        format!("{}/{}", self.family, self.name)
    }
}

fn fixture() -> &'static Fixture {
    static VM: OnceLock<Fixture> = OnceLock::new();
    VM.get_or_init(|| Fixture::fixture().0)
}

#[derive(Default)]
struct Programs(Mutex<BTreeMap<String, Arc<[u8]>>>);

impl Programs {
    fn get(&self, source: &str, key: &str) -> Arc<[u8]> {
        if let Some(code) = self.0.lock().unwrap().get(source) {
            return code.clone();
        }
        let code: Arc<[u8]> = mulc::compile(source)
            .unwrap_or_else(|err| panic!("{key}: {err:#}\n{source}")).into();
        self.0.lock().unwrap().insert(source.to_owned(), code.clone());
        code
    }
}

fn measure(
    programs: &Programs, variant: &Variant, spec: SpecId,
) -> (Value, Effects) {
    let input = Input {
        name: variant.key(), value: variant.value, expected: variant.expected.clone(),
        calls: variant.calls, revert: variant.revert, source: variant.source.clone(),
        native: Vec::new(), hand: Vec::new(),
    };
    let env = fixture();
    let run = |role: &str, program: &[u8]| {
        env.measure_on(&input, role, Some(program), spec, &variant.contracts)
    };
    let candidate = programs.get(&variant.source, &input.name);
    let control = programs.get(&variant.control, &input.name);
    let (actual, effects) = run("candidate", &candidate);
    let (baseline, other) = run("control", &control);
    assert_eq!(effects, other, "{}: observable effects", input.name);
    if let Some(trace) = &variant.trace {
        let expected: Vec<_> = trace.iter().map(|(target, amount, data)|
            (env.executor, Address::from(*target), U256::from(*amount), data.clone())).collect();
        assert_eq!(effects.calls, expected, "{}: ordered external calls", input.name);
    }
    let mut row = json!({
        "candidate": actual, "control": baseline,
        "vs_control": catalog::changes(&actual, &baseline),
        "revert": input.revert, "output_bytes": input.expected.len(),
        "value": variant.value.to_string(), "stage": variant.stage,
    });
    if let Some(hand) = &variant.hand {
        let (reference, observed) = run("hand", hand);
        assert_eq!(effects, observed, "{}: handwritten effects", input.name);
        row["vs_hand"] = catalog::changes(&actual, &reference);
        if let Some(standalone) = &variant.control_hand {
            let (direct, observed) = run("control_hand", standalone);
            assert_eq!(effects, observed, "{}: standalone effects", input.name);
            row["control_vs_hand"] = catalog::changes(&baseline, &direct);
            row["control_hand"] = direct;
        } else {
            row["control_vs_hand"] = catalog::changes(&baseline, &reference);
        }
        row["hand"] = reference;
    }
    (row, effects)
}

#[cfg(test)]
fn check(variant: &Variant) {
    measure(&Programs::default(), variant, SpecId::PRAGUE);
}

#[cfg(test)]
fn replay(from: &Variant, to: &Variant) {
    assert_eq!(from.source, to.source);
    assert_eq!(from.control, to.control);
    assert!(from.hand.is_some());
    assert_eq!(from.hand, to.hand, "{}: reference changes with input", from.key());
    assert_eq!(from.control_hand, to.control_hand);
    let programs = Programs::default();
    measure(&programs, from, SpecId::PRAGUE);
    measure(&programs, to, SpecId::PRAGUE);
}

fn inventory() -> &'static [Variant] {
    static ROWS: OnceLock<Vec<Variant>> = OnceLock::new();
    ROWS.get_or_init(|| {
        let mut cases = array_variants::cases();
        cases.extend(layout_variants::cases());
        cases.extend(reply_variants::cases());
        cases.extend(scalar_variants::cases());
        let mut names = BTreeSet::new();
        for row in &cases {
            assert!(FAMILIES.contains(&row.family), "unknown family {}", row.family);
            assert!(names.insert((row.held_out, row.key())), "duplicate {}", row.key());
            assert_ne!(row.source.trim(), row.control.trim(), "{}: identical controls", row.key());
        }
        for family in FAMILIES {
            for held_out in [false, true] {
                let rows = || cases.iter().filter(|v| v.held_out == held_out && v.family == *family);
                assert!(rows().count() >= 2, "missing cases for {family}, held_out={held_out}");
                assert!(rows().any(|v| v.hand.is_some()), "missing V1 for {family}, held_out={held_out}");
            }
        }
        cases
    })
}

fn selected_set() -> bool {
    match std::env::var("MUL_GENERALITY_SET").as_deref() {
        Ok("development") | Err(std::env::VarError::NotPresent) => false,
        Ok("held_out") => true,
        _ => panic!("MUL_GENERALITY_SET must be development or held_out"),
    }
}

fn budget_failures(name: &str, row: &Value) -> Vec<String> {
    let mut failures = Vec::new();
    if let Some(hand) = row.get("hand") {
        for metric in ["execution_gas", "tx_gas"] {
            for (role, matched) in [("candidate", hand), ("control", row.get("control_hand").unwrap_or(hand))] {
                let reference = matched[metric].as_u64().unwrap();
                let gas = row[role][metric].as_u64().unwrap();
                if gas > 3 * reference {
                    failures.push(format!("{name}/{role} {metric}: {gas} > 3 × {reference}"));
                }
            }
        }
    }
    failures
}

fn increments(rows: &BTreeMap<String, Value>) -> Value {
    let mut groups = BTreeMap::<&str, BTreeMap<&str, &Value>>::new();
    for row in rows.values() {
        let Some(stage) = row["stage"].as_array() else { continue };
        let key = stage[0].as_str().unwrap();
        let name = stage[1].as_str().unwrap();
        assert!(groups.entry(key).or_default().insert(name, row).is_none(), "duplicate {key}/{name}");
    }
    let mut result = json!({});
    for (group, stages) in groups {
        result[group] = json!({"stages": stages.keys().collect::<Vec<_>>()});
        for (after, before) in [
            ("construct", "literal"), ("finalize", "construct"), ("validate", "forward"),
            ("project", "validate"), ("memo", "validate"), ("two_reads", "validate"),
            ("iterate", "validate"), ("encode", "validate"), ("edit", "encode"),
        ] {
            if let (Some(a), Some(b)) = (stages.get(after), stages.get(before)) {
                result[group][after]["relative_to"] = json!(before);
                for role in ["candidate", "control", "hand", "control_hand"] {
                    if a.get(role).is_none() || b.get(role).is_none() { continue; }
                    result[group][after][role] = catalog::changes(&a[role], &b[role]);
                }
            }
        }
    }
    result
}

fn capture(programs: &Programs, variant: &Variant, spec: SpecId) -> Result<Value, String> {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        measure(programs, variant, spec).0
    }));
    result.map_err(|err| {
        let reason = err.downcast_ref::<String>().map(String::as_str)
            .or_else(|| err.downcast_ref::<&str>().copied()).unwrap_or("workload panicked");
        format!("{}: {reason}", variant.key())
    })
}

fn main() {
    let held_out = selected_set();
    let filter = std::env::var("MUL_BENCH_FILTER").unwrap_or_default();
    let programs = Programs::default();
    let mut rows = BTreeMap::new();
    let mut failures = Vec::new();
    let mut invalid = BTreeMap::new();
    for variant in inventory().iter().filter(|v| v.held_out == held_out && v.key().contains(&filter)) {
        let name = variant.key();
        match capture(&programs, variant, SpecId::CANCUN) {
            Ok(row) => {
                failures.extend(budget_failures(&name, &row));
                rows.insert(name, row);
            }
            Err(message) => { invalid.insert(name, message); }
        }
    }
    assert!(!rows.is_empty() || !invalid.is_empty(), "no matching generality workloads for {filter:?}");
    let references = rows.values().filter(|row| row.get("hand").is_some()).count();
    let report = json!({
        "set": if held_out { "held_out" } else { "development" },
        "filter": filter, "count": rows.len(), "handwritten_count": references,
        "gas_spec": "Cancun", "maximum_ratio": 3,
        "reference_scope": "Staged programs include dispatch. Standalone controls use control_hand when present. Other comparisons share one handwritten program.",
        "increments": increments(&rows), "over_budget": failures, "invalid": invalid, "cases": rows,
    });
    serde_json::to_writer(std::io::stdout().lock(), &report).unwrap();
    println!();
    assert!(invalid.is_empty(), "{} workloads failed before measurement", invalid.len());
}
