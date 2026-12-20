use proptest::prelude::*;
use std::process::Command;

fn check(name: &str, args: &[String]) {
    let result = Command::new("python3")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["-B", "tests/reference_docs.py", name])
        .args(args)
        .output().expect("Python 3 required for documentation tests");
    assert!(result.status.success(), "{name} {args:?}\n{}{}",
        String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
}

macro_rules! scenarios {
    ($($name:ident),+ $(,)?) => {
        $(#[test] fn $name() { check(stringify!($name), &[]); })+
    };
}

scenarios!(
    integration_targets_are_flat_and_descriptively_named,
    public_guides_link_only_to_published_local_documents,
    public_names_and_prose_use_functional_labels,
    grammar_describes_unary_scalar_casts,
    empty_constructor_requires_dynamic_outer_dimension,
    hashing_explains_evaluation_and_output,
    limits_explain_depth_and_expansion,
    compilation_limits_are_distinct_from_input_budgets_and_gas,
    current_call_and_snapshot_instructions,
    historical_guidance_is_distinguished_from_current_results,
    release_guidance_matches_publication_order,
    only_successful_checks_allow_asset_publication,
    upload_failure_is_visible,
);

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn release_asset_targets_exact_created_tag(
        major in 0u16..1000, minor in any::<u16>(), patch in any::<u16>(),
        prerelease in prop::option::of(0u16..1000),
    ) {
        let mut tag = format!("v{major}.{minor}.{patch}");
        if let Some(n) = prerelease {
            tag.push_str(&format!("-rc.{n}"));
        }
        check("asset_target", &[tag]);
    }
}
