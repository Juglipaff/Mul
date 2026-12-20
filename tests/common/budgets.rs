use proptest::prelude::*;
use serde_json::{Value, json};

const LABELS: [&str;6] = ["transaction gas", "execution gas", "program bytes",
    "calldata gas", "EVM steps", "peak frame bytes"];

fn metrics(v: [u64;6]) -> Value {
    json!({"tx_gas":v[0], "execution_gas":v[1], "program":{"bytes":v[2]},
        "calldata_gas":v[3], "steps":v[4], "peak_frame_bytes":v[5],
        "calldata_bytes":77, "refund":9, "peak":1, "bytes":42})
}

#[test]
fn exact_caps_and_zero_costs_pass() {
    for values in [[0;6], [u64::MAX;6], [1,2,3,4,5,6]] {
        assert!(violations(&metrics(values),values).is_empty());
    }
}

#[test]
fn every_metric_can_fail_independently_by_one() {
    let limits = [91_101, 69_999, 70, 102, 8_000, 992];
    for (i, field) in LABELS.iter().enumerate() {
        let mut v = limits;
        v[i] += 1;
        let msg = violations(&metrics(v), limits);
        assert!(msg.contains(field) && msg.contains(&v[i].to_string())
            && msg.contains(&limits[i].to_string()), "{msg}");
        assert_eq!(LABELS.iter().filter(|label| msg.contains(**label)).count(),1);
    }
}

#[test]
fn malformed_metrics_never_default_to_zero() {
    for key in ["tx_gas","execution_gas","program","calldata_gas","steps","peak_frame_bytes"] {
        let mut v = metrics([1;6]);
        v.as_object_mut().unwrap().remove(key);
        assert!(std::panic::catch_unwind(|| violations(&v,[u64::MAX;6])).is_err(), "{key}");
    }
    for bad in [json!(null), json!(-1), json!("1"), json!(1.5), json!(true)] {
        let mut v = metrics([1;6]);
        v["program"]["bytes"] = bad;
        assert!(std::panic::catch_unwind(|| violations(&v,[u64::MAX;6])).is_err());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn all_and_only_exceeded_caps_are_reported(
        actual in any::<[u64;6]>(), caps in any::<[u64;6]>()
    ) {
        let input = metrics(actual);
        let msg = violations(&input,caps);
        for (i, field) in LABELS.iter().enumerate() {
            prop_assert_eq!(msg.contains(*field),actual[i] > caps[i], "field {} in {}",field,msg);
        }
        let relaxed = std::array::from_fn(|i| caps[i].max(actual[i]));
        prop_assert!(violations(&input,relaxed).is_empty());
    }
}

mod measurement_contract {
    use super::{LABELS, metrics, violations};
    use super::super::{Case, Env, fixture};

    fn context() -> (&'static Env, &'static std::collections::BTreeMap<String,String>) {
        let f = fixture();
        (&f.env, &f.imports)
    }

    include!("measurement_checks.rs");

    const PATHS: [&str;6] = ["tx_gas","execution_gas","program.bytes","calldata_gas","steps","peak_frame_bytes"];

    fn invalid_field(index: usize, replacement: Option<Value>) {
        let mut row = metrics([0;6]);
        let path = PATHS[index];
        let (parent,key) = match path.split_once('.') {
            Some((outer,inner)) => (&mut row[outer],inner),
            None => (&mut row,path),
        };
        if let Some(value) = replacement {
            parent[key] = value;
        } else {
            parent.as_object_mut().unwrap().remove(key);
        }
        let error = catch_unwind(|| violations(&row,[u64::MAX;6])).expect_err("bad field accepted");
        let text = diagnostic(error);
        assert!(text.contains(path) || text.contains(LABELS[index]), "expected {path} in {text}");
    }

    #[test]
    fn missing_or_malformed_metrics_identify_the_field_even_under_unlimited_caps() {
        for i in 0..6 {
            invalid_field(i,None);
            for bad in [serde_json::json!(null),serde_json::json!(-1),serde_json::json!(true),
                        serde_json::json!(0.0),serde_json::json!("0"),serde_json::json!([]),serde_json::json!({})] {
                invalid_field(i,Some(bad));
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(32))]

        #[test]
        fn unrelated_metrics_cannot_change_budget_decisions(
            actual in any::<[u64;6]>(), caps in any::<[u64;6]>(), noise in any::<u64>(),
        ) {
            let mut row = metrics(actual);
            let expected = violations(&row,caps);
            for key in ["bytes","peak","refund","calldata_bytes","copied_bytes","direct_calls","gas"] {
                row[key] = Value::from(noise);
            }
            row["program"]["instructions"] = Value::from(noise);
            prop_assert_eq!(violations(&row,caps),expected);
        }

        #[test]
        fn numeric_strings_cannot_replace_integer_metrics(i in 0usize..6, n in any::<u64>()) {
            invalid_field(i,Some(Value::from(n.to_string())));
        }
    }
}
