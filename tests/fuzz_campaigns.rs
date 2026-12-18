use proptest::prelude::*;
use std::process::Command;

fn check(scenario: &str, args: &[String]) {
    let result = Command::new("python3")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fuzz_campaigns.py"))
        .arg(scenario)
        .args(args)
        .output()
        .expect("Python 3 is required for campaign tests");
    assert!(
        result.status.success(),
        "{scenario} {args:?}\n{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr),
    );
}

macro_rules! scenarios {
    ($($name:ident),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                check(stringify!($name), &[]);
            }
        )+
    };
}

scenarios! {
    main_updates_release_pr_for_root_crate,
    pull_requests_run_full_suite_without_release_workloads,
    only_created_releases_validate_and_fuzz_the_same_tag,
    publishing_requires_both_release_checks,
    extended_fuzzing_has_no_periodic_or_direct_trigger,
    release_job_bounds_runtime_and_parallelism,
    release_job_prepares_fixtures_before_fuzzing,
    release_job_retains_reports_even_after_failure,
    defaults_extend_normal_campaigns_and_rotate_seeds,
    seed_and_budget_recorded_before_cargo_starts,
    replay_uses_same_seed_and_case_count,
    lower_bounds_are_valid,
    upper_bounds_are_valid,
    invalid_arguments_never_launch_cargo,
    inherited_worker_input_cannot_replace_generated_cases,
    compiler_failure_is_reported_without_a_counterexample,
    minimized_failures_survive_unsuccessful_runs,
    replaced_regression_is_retained_even_if_name_already_existed,
    timeout_stops_descendants_and_retains_partial_evidence,
    missing_cargo_produces_actionable_failure,
    previous_run_evidence_cannot_be_overwritten,
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn arbitrary_u64_seeds_and_supported_budgets_replay_exactly(
        seed in any::<u64>(), cases in 1u32..=4096, seconds in 5u32..=3600,
    ) {
        check("round_trip", &[seed.to_string(), cases.to_string(), seconds.to_string()]);
    }

    #[test]
    fn out_of_range_values_are_rejected_before_work(
        value in any::<u64>(), field in 0usize..3,
    ) {
        let (option, maximum) = [
            ("--seed", u64::MAX as u128),
            ("--cases", 4096),
            ("--timeout-seconds", 3600),
        ][field];
        check("reject", &[option.into(), (maximum + 1 + u128::from(value)).to_string()]);
    }

    #[test]
    fn any_unsuccessful_exit_fails_the_campaign(
        code in 1u8..=125, seed in any::<u64>(),
    ) {
        check("unsuccessful", &[code.to_string(), seed.to_string()]);
    }
}
