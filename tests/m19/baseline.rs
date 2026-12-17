include!("budgets.rs");

fn violations(input: &Value, caps: [u64;6]) -> String {
    super::budgets("M19", super::cost(input), caps).join(", ")
}

#[test]
fn cached_sample_retains_independent_baseline_and_reference() {
    let sample = super::sample("identity");
    let original = include_str!("../m14_1/m13.txt").lines()
        .find(|line| line.starts_with("identity ")).unwrap();
    let values: Vec<u64> = original.split_whitespace().skip(1).map(|s| s.parse().unwrap()).collect();
    assert_eq!(sample.baseline.as_slice(), values);
    let before = (sample.current, sample.baseline, sample.hand);
    let _ = super::sample("rollback");
    let after = super::sample("identity");
    assert_eq!(before, (after.current, after.baseline, after.hand));
}
