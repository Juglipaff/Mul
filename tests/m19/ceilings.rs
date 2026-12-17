use proptest::prelude::*;
use serde_json::json;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn per_workload_caps_use_the_requested_metric(
        gas in any::<u64>(), peak in any::<u64>(), cap in any::<u64>()
    ) {
        let m = json!({"execution_gas":gas,"peak_frame_bytes":peak});
        for (key, actual) in [("execution_gas",gas),("peak_frame_bytes",peak)] {
            let result = std::panic::catch_unwind(|| super::ceiling("M19", &m, key, cap));
            prop_assert_eq!(result.is_err(), actual > cap);
            if let Err(err) = result {
                let message = err.downcast_ref::<String>().unwrap();
                prop_assert!(message.contains("M19") && message.contains(key));
            }
        }
    }
}

#[test]
fn missing_metric_does_not_satisfy_a_ceiling() {
    assert!(std::panic::catch_unwind(|| super::ceiling("M19",&json!({}),"steps",99)).is_err());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn marginal_budget_scales_with_count_gap_and_adds_slack_once(
        start in 0usize..50, gap in 1usize..30, rate in 1u64..1000, slack in 1u64..1000
    ) {
        let allowed = rate * gap as u64 + slack;
        for change in [0,allowed,allowed+1] {
            let rows = [(start, json!({"steps":100})),(start+gap,json!({"steps":100+change}))];
            let result = std::panic::catch_unwind(|| super::slope("M19",&rows,"steps",rate,slack));
            prop_assert_eq!(result.is_ok(), change <= allowed);
        }
        let cheaper = [(start,json!({"steps":40})),(start+gap,json!({"steps":1}))];
        super::slope("M19",&cheaper,"steps",rate,slack);
    }
}
