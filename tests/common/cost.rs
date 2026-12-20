include!("budgets.rs");

fn violations(input: &Value, caps: [u64;6]) -> String {
    super::Cost::read(input).excess(super::Cost(caps)).join(", ")
}

#[test]
fn measurement_contract_historical_names_resolve_to_the_right_cold_workloads() {
    let f = super::fixture();
    let names = include_str!("../fixtures/benchmark_baseline.txt").lines().skip(1)
        .map(|line| line.split_whitespace().next().unwrap())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(names.len(),88);
    assert_eq!(names.len(),f.cases.len());
    for name in names {
        assert_eq!(f.cases[name].name,name);
    }
    for name in ["transfer","rollback","identity"] {
        let case = &f.cases[name];
        let (hand,reference) = f.env.measure(case,"handwritten",Some(&case.hand));
        let (native,effects) = f.env.measure(case,"Solidity",None);
        assert_eq!(reference,effects,"{name}");
        assert!(native["program"].is_null());
        assert_eq!(native["calldata_bytes"],case.native.len());
        let caps = [hand["tx_gas"].as_u64().unwrap(),hand["execution_gas"].as_u64().unwrap(),
                    case.hand.len() as u64,hand["calldata_gas"].as_u64().unwrap(),
                    hand["steps"].as_u64().unwrap(),hand["peak_frame_bytes"].as_u64().unwrap()];
        assert!(violations(&hand,caps).is_empty(),"{name}");
        assert!(std::panic::catch_unwind(|| violations(&native,caps)).is_err(),"{name}");
    }
}
