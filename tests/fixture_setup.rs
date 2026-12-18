use proptest::prelude::*;
use std::process::Command;

fn scenario(name: &str, args: &[usize]) {
    let output = Command::new("python3")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture_setup.py"))
        .arg(name)
        .args(args.iter().map(usize::to_string))
        .output()
        .expect("Python 3 is required for fixture setup tests");
    assert!(
        output.status.success(),
        "{name} {args:?}\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

macro_rules! scenarios {
    ($($name:ident),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                scenario(stringify!($name), &[]);
            }
        )+
    };
}

scenarios! {
    cold_offline_cache,
    missing_cached_package,
    corrupt_cached_package,
    wrong_download_digest,
    invalid_lock_digest,
    unavailable_package,
    interrupted_download,
    invalid_gzip,
    invalid_tar,
    missing_interpreter,
    missing_interface,
    missing_token,
    missing_permit,
    missing_compiler,
    missing_node,
    compiler_diagnostic,
    invalid_runtime,
    edited_source,
    removed_runtime,
    unexpected_file,
    linked_source,
    linked_output,
    concurrent_initial_setup,
    concurrent_offline_rebuild,
    concurrent_success_and_failure,
    changed_package_preserves_previous_output,
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(8))]

    #[test]
    fn any_cached_byte_change_requires_verified_repair(
        package in 0usize..3, offset in 0usize..65536, mask in 1usize..256,
    ) {
        scenario("cache_mutation", &[package, offset, mask]);
    }

    #[test]
    fn partial_responses_never_become_cached_packages(
        package in 0usize..3, cut in 0usize..65536,
    ) {
        scenario("partial_download", &[package, cut]);
    }

    #[test]
    fn changes_to_any_required_file_block_reuse(
        file in 0usize..6, offset in 0usize..65536, mask in 1usize..256,
    ) {
        scenario("tree_mutation", &[file, offset, mask]);
    }
}
