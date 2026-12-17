use super::*;
use crate::m19_dependencies::report;
use proptest::prelude::*;

#[test]
fn filtered_run_keeps_real_workloads_metadata_and_reference_pairs() {
    let result = report("affine");
    assert_eq!(result["schema"],1);
    assert_eq!(result["evm"],"Cancun");
    assert_eq!(result["chain_id"],31337);
    assert_eq!(result["gas_limit"],100_000_000);
    assert_eq!(result["solc"],"0.8.36+commit.8a079791");
    assert_eq!(result["optimizer_runs"],200);
    assert_eq!(result["filter"],"affine");
    let cases = result["cases"].as_object().unwrap();
    assert_eq!(result["count"],5);
    assert_eq!(cases.len(),5);
    assert_eq!(result["mul_pairs"].as_object().unwrap().len(),4);
    for name in ["affine","affine_locals","affine_function","affine_guarded","affine_folded"] {
        let row = &cases[name];
        assert_eq!(row["value_wei"],17);
        assert_eq!(row["payload_bytes"],32);
        assert_eq!(row["revert"],false);
        if name != "affine" {
            assert_eq!(result["mul_pairs"][name]["relative_to"],"affine");
        }
        for (key, reference) in [("vs_hand","hand"),("vs_solidity","solidity")] {
            for field in ["tx_gas","execution_gas","calldata_bytes","calldata_gas","steps","peak_frame_bytes"] {
                let a = row["mul"][field].as_i64().unwrap();
                let b = row[reference][field].as_i64().unwrap();
                assert_eq!(row[key][field],a-b);
            }
            assert_eq!(row[key].get("program_bytes").is_some(),reference=="hand");
        }
    }
    for label in ["multicall4","solidity"] {
        let deployment = &result["deployment"][label];
        assert!(deployment["gas"].as_u64().unwrap() > 0);
        assert!(deployment["runtime_bytes"].as_u64().unwrap() > 0);
        assert_eq!(deployment["runtime_keccak"].as_str().unwrap().len(),64);
    }
    for (name, ranking) in result["rankings"].as_object().unwrap() {
        let rows = ranking.as_array().unwrap();
        assert_eq!(rows.len(),cases.len(),"{name}");
        let names: std::collections::BTreeSet<_> = rows.iter().map(|v| v["case"].as_str().unwrap()).collect();
        assert!(names.into_iter().eq(cases.keys().map(String::as_str)));
        assert!(rows.windows(2).all(|w|
            w[0]["excess"].as_i64().unwrap() >= w[1]["excess"].as_i64().unwrap()));
    }
}

#[test]
fn filtering_out_the_base_removes_only_the_derived_pair() {
    let result = report("recursive/32");
    assert_eq!(result["count"],1);
    assert!(result["cases"]["recursive/32"].is_object());
    assert_eq!(result["mul_pairs"],json!({}));
}

fn metrics(gas: u32, execution: u32, size: Option<u32>) -> Value {
    json!({"tx_gas":gas,"execution_gas":execution,"program":size.map(|n|json!({"bytes":n})),
        "calldata_gas":99,"calldata_bytes":120,"steps":234,"peak_frame_bytes":320,"refund":0})
}

#[test]
fn zero_reference_cost_has_no_ratio_or_fabricated_program_size() {
    let result = delta(&metrics(7,4,Some(16)),&metrics(0,0,None));
    assert_eq!(result["tx_gas"],7);
    assert_eq!(result["execution_gas"],4);
    for key in ["tx_gas_ratio","execution_gas_ratio","program_bytes"] {
        assert!(result.get(key).is_none(),"{key}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn signed_deltas_and_ratios_distinguish_savings_from_regressions(
        a in any::<u32>(), b in 1u32..u32::MAX, left in any::<u32>(), right in any::<u32>()
    ) {
        let x = metrics(a,b,Some(left));
        let y = metrics(b,a,Some(right));
        let diff = delta(&x,&y);
        let reverse = delta(&y,&x);
        prop_assert_eq!(diff["tx_gas"].as_i64(),Some(i64::from(a)-i64::from(b)));
        prop_assert_eq!(diff["execution_gas"].as_i64(),Some(i64::from(b)-i64::from(a)));
        prop_assert_eq!(diff["program_bytes"].as_i64(),Some(i64::from(left)-i64::from(right)));
        prop_assert_eq!(diff["tx_gas_ratio"].as_f64(),Some(f64::from(a)/f64::from(b)));
        for key in ["tx_gas","execution_gas","program_bytes","refund","calldata_gas","steps"] {
            prop_assert_eq!(diff[key].as_i64().unwrap(),-reverse[key].as_i64().unwrap());
        }
    }

    #[test]
    fn ranking_retains_ties_and_negative_deltas(values in prop::collection::vec(-20i64..=20,0..40)) {
        let cases = values.iter().enumerate().map(|(i,n)|
            (format!("sample/{i}"),json!({"vs_hand":{"steps":n}}))).collect();
        let ranked = ranking(&cases,"vs_hand","steps");
        let mut sorted = values.clone();
        sorted.sort_by(|a,b| b.cmp(a));
        prop_assert_eq!(ranked.len(),values.len());
        let mut seen = std::collections::BTreeSet::new();
        for (row, n) in ranked.iter().zip(sorted) {
            let name = row["case"].as_str().unwrap();
            prop_assert!(seen.insert(name));
            prop_assert_eq!(row["excess"].as_i64(),Some(n));
            prop_assert_eq!(cases[name]["vs_hand"]["steps"].as_i64(),Some(n));
        }
    }
}
