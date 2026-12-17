use proptest::prelude::*;
use serde_json::json;

proptest! {
    #[test]
    fn workspace_cost_keeps_gross_gas_steps_and_peak_separate(
        gas in any::<u64>(), steps in any::<u64>(), peak in any::<u64>()
    ) {
        let value = json!({"execution_gas":gas, "tx_gas":0, "steps":steps, "peak_frame_bytes":peak});
        let cost = super::Cost::read(&value);
        prop_assert_eq!((cost.gas,cost.steps,cost.peak), (gas,steps,peak));
    }
}

#[test]
fn missing_workspace_measurement_is_not_a_free_sample() {
    let value = json!({"execution_gas":1,"steps":2});
    assert!(std::panic::catch_unwind(|| super::Cost::read(&value)).is_err());
}
