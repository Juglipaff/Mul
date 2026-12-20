mod common;
use ethabi::{Token, encode};
use sha3::{Digest, Keccak256};

#[allow(dead_code)]
#[path = "common/chain.rs"]
mod chain;
#[path = "common/runtime.rs"]
mod runtime;

mod benchmark {
    include!("../benches/performance/main.rs");

    pub(super) fn run() { main(); }

    mod measurements {
        use super::*;
        use proptest::prelude::*;
        use std::sync::OnceLock;

        fn env() -> &'static Env {
            static INSTANCE: OnceLock<Env> = OnceLock::new();
            INSTANCE.get_or_init(|| {
                let artifacts = crate::dependencies::artifacts("benches/performance/compile.cjs");
                Env::from_artifacts(artifacts).0
            })
        }

        mod release_reports {
            use super::*;
            use crate::dependencies::report;
            use std::io::Write;
            use std::process::{Command, Stdio};

            fn fixture() -> &'static [u8] {
                static INPUT: OnceLock<Vec<u8>> = OnceLock::new();
                INPUT.get_or_init(|| {
                    let cases = catalog(env()).0.into_iter().map(|c| c.name).collect::<Vec<_>>();
                    let pairs = comparisons(env()).into_iter().map(|p| p.name).collect::<Vec<_>>();
                    let standard = report("affine");
                    let paired = report("scalar_path/reassign/17");
                    serde_json::to_vec(&json!({
                        "cases": cases,
                        "comparisons": pairs,
                        "standard": standard,
                        "paired": paired["comparisons"]["scalar_path/reassign/17"],
                    })).unwrap()
                })
            }

            fn check(scenario: &str, args: &[usize]) {
                let input = fixture();
                let mut child = Command::new("python3")
                    .args(["-B", "tests/release_reports.py", scenario])
                    .args(args.iter().map(usize::to_string))
                    .current_dir(env!("CARGO_MANIFEST_DIR"))
                    .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
                    .spawn().expect("Python 3 required for release workflow tests");
                child.stdin.take().unwrap().write_all(input).unwrap();
                let result = child.wait_with_output().unwrap();
                assert!(result.status.success(), "{scenario} {args:?}\n{}{}",
                    String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
            }

            macro_rules! scenarios {
                ($($name:ident),+ $(,)?) => {
                    $(#[test] fn $name() { check(stringify!($name), &[]); })+
                };
            }

            scenarios!(
                accepts_complete_catalog,
                enforces_exact_gas_ceiling,
                rejects_historical_catalog,
                rejects_incomplete_or_filtered_runs,
                requires_both_collections_and_exact_counts,
                rejects_inventory_drift_even_with_matching_counts,
                requires_every_implementation,
                rejects_malformed_measurements,
                propagates_runner_and_json_failures,
            );

            proptest! {
                #![proptest_config(ProptestConfig::with_cases(16))]

                #[test]
                fn order_independent_but_sensitive_to_one_changed_name(
                    seed in any::<u32>(), section in 0usize..2, index in 0usize..597,
                ) {
                    check("permuted_inventory", &[seed as usize, section, index]);
                }

                #[test]
                fn one_invalid_measurement_anywhere_invalidates_report(
                    section in 0usize..2, index in 0usize..597, role in 0usize..4,
                    metric in 0usize..10, corruption in 0usize..7,
                ) {
                    check("corrupt_measurement", &[section, index, role, metric, corruption]);
                }
            }
        }

        fn custom(expected: Vec<u8>, value: u128, revert: bool, calls: usize) -> Case {
            Case {
                name: "benchmark sample".into(), expected, value, revert, calls,
                source: String::new(), native: vec![], hand: vec![],
            }
        }

        fn sample(case: &Case, code: &[u8]) -> (Value, engine::Effects) {
            env().measure(case, "candidate", Some(code))
        }

        fn accounting(metrics: &Value, input: &[u8]) {
            let zero = input.iter().filter(|&&b| b == 0).count();
            let calldata = input.iter().map(|b| if *b == 0 {4u64} else {16}).sum::<u64>();
            assert_eq!(metrics["calldata_bytes"], input.len());
            assert_eq!(metrics["zero_bytes"], zero);
            assert_eq!(metrics["calldata_gas"], calldata);
            let gross = metrics["tx_gas"].as_u64().unwrap() + metrics["refund"].as_u64().unwrap();
            assert_eq!(gross, 21_000 + calldata + metrics["execution_gas"].as_u64().unwrap());
            assert!(metrics["steps"].as_u64().unwrap() > 0);
            let peak = metrics["peak_frame_bytes"].as_u64().unwrap();
            assert!(peak > 0 && peak % 32 == 0);
        }

        fn input(code: &[u8]) -> Vec<u8> {
            let method = ethabi::short_signature("multicall", &[ethabi::ParamType::Bytes]);
            [method.to_vec(), encode(&[Token::Bytes(code.to_vec())])].concat()
        }

        #[test]
        fn measurement_contract_fork_specific_block_fields_never_leak_between_fixtures() {
            for (expression,cancun,prague) in [("basefee()",0u128,7u128),("gaslimit()",100_000_000,30_000_000)] {
                let code = mulc::compile(&format!("halt {expression};")).unwrap();
                let case = custom(word(cancun),0,false,0);
                let first = sample(&case,&code);
                let outcome = crate::runtime::execute(&code,0);
                assert_eq!(outcome,crate::runtime::Outcome::Returned(word(prague)));
                assert_eq!(sample(&case,&code),first);
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(8))]

            #[test]
            fn measurement_contract_prague_calldata_floor_does_not_change_cancun_execution(
                width in 2048u32..4097, revert in any::<bool>(),
            ) {
                let code = copy_program(width,0,revert);
                let payload = vec![0x5e;width as usize];
                let (row,_) = sample(&custom(payload.clone(),0,revert,0),&code);
                let data = input(&code);
                accounting(&row,&data);
                let tokens: u64 = data.iter().map(|&b| if b==0 {1u64} else {4}).sum();
                let floor = 21_000+10*tokens;
                let tx = row["tx_gas"].as_u64().unwrap();
                prop_assert!(tx < floor);
                let (outcome,gas) = crate::runtime::execute_measured(&code,0,25_000_000);
                let expected = if revert { crate::runtime::Outcome::Reverted(payload) }
                               else { crate::runtime::Outcome::Returned(payload) };
                prop_assert_eq!(outcome,expected);
                prop_assert_eq!(gas,floor);
            }
        }

        fn copy_program(width: u32, repeats: usize, revert: bool) -> Vec<u8> {
            let mut code = vec![0];
            code.extend(width.to_be_bytes());
            code.extend(vec![0x5e; width as usize]);
            for _ in 0..repeats {
                code.extend([0,0,0,0,8,0,0,0,0]);
                code.extend(width.to_be_bytes());
                code.push(8);
            }
            code.extend([0,0,0,0,8,0,0,0,0]);
            code.extend(width.to_be_bytes());
            code.push(if revert { 3 } else { 2 });
            code
        }

        #[test]
        fn copy_counters_exclude_swap_pop_and_final_output() {
            let mut code = copy_program(32, 1, false);
            let exit = code.split_off(code.len()-14);
            for op in [9, 10] {
                code.extend([0,0,0,0,8,0,0,0,0,0,0,0,32,op]);
            }
            code.extend(exit);
            let (row, _) = sample(&custom(vec![0x5e;32],0,false,0), &code);
            assert_eq!(row["copied_bytes"],32);
            assert_eq!(row["dup_count"],1);
            assert!(row["root_mcopy_bytes"].as_u64().unwrap() >= 32*6);
        }

        #[test]
        fn copy_counters_follow_executed_branches_on_one_program() {
            let mut code = vec![22,0,0,0,0,32];
            code.extend([0;32]);
            code.push(40);
            let target = code.len()+10+14;
            code.extend([0,0,0,0,4]);
            code.extend((target as u32).to_be_bytes());
            code.push(1);
            code.extend([0,0,0,0,8,0,0,0,0,0,0,0,0,2]);
            code.extend(copy_program(13, 3, true));
            let (taken, _) = sample(&custom(vec![0x5e;13],0,true,0), &code);
            let (skipped, _) = sample(&custom(vec![],1,false,0), &code);
            assert_eq!(taken["copied_bytes"],39);
            assert_eq!(skipped["copied_bytes"],0);
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(24))]
            #[test]
            fn duplicate_volume_tracks_executed_widths(width in 1u32..513, repeats in 0usize..11, revert in any::<bool>()) {
                let code = copy_program(width, repeats, revert);
                let (row, _) = sample(&custom(vec![0x5e;width as usize],0,revert,0), &code);
                prop_assert_eq!(&row["copied_bytes"], &json!(width as usize * repeats));
                prop_assert_eq!(&row["dup_count"], &json!(repeats));
            }
        }

        #[test]
        fn baseline_and_workload_catalog_are_in_one_to_one_correspondence() {
            let cases = workloads::all(env());
            let mut names = std::collections::BTreeSet::new();
            for case in &cases {
                assert!(names.insert(case.name.as_str()), "duplicate case {}", case.name);
                assert!(!case.source.is_empty() && !case.hand.is_empty() && case.native.len() >= 4);
            }
            let mut rows = include_str!("fixtures/benchmark_baseline.txt").lines();
            assert_eq!(rows.next().unwrap().split_whitespace().collect::<Vec<_>>(),
                ["case","tx_gas","execution_gas","program_bytes","calldata_gas","steps","peak_frame_bytes"]);
            assert_eq!(names.len(), 88);
            for line in rows {
                let mut cells = line.split_whitespace();
                let name = cells.next().unwrap();
                assert!(names.remove(name), "unexpected or repeated baseline {name}");
                let values = cells.map(|s| s.parse::<u64>().unwrap()).collect::<Vec<_>>();
                assert_eq!(values.len(), 6, "{name}");
                assert!(values.iter().all(|v| *v > 0), "{name}");
            }
            assert!(names.is_empty(), "missing baselines: {names:?}");
        }

        #[test]
        fn native_and_v1_cases_use_separate_input_accounting_and_equal_effects() {
            let env = env();
            let artifacts = crate::dependencies::artifacts("benches/performance/compile.cjs");
            let imports = ["Asset","Router","Book"].into_iter().map(|name|
                (format!("{name}.json"),artifacts[name]["abi"].to_string())).collect();
            let mut seen = 0;
            for case in workloads::all(env) {
                let code = compile(&case, &imports);
                let (native, expected) = env.measure(&case, "native", None);
                accounting(&native, &case.native);
                assert!(native["program"].is_null());
                for program in [&code, &case.hand] {
                    let (metrics, effects) = sample(&case, program);
                    accounting(&metrics, &input(program));
                    assert_eq!(effects, expected, "{}", case.name);
                    assert_eq!(metrics["program"]["bytes"],program.len());
                    assert_eq!(metrics["program"]["keccak"],hex::encode(Keccak256::digest(program)));
                    assert_eq!(metrics["direct_calls"],case.calls);
                    assert!(metrics["all_calls"].as_u64().unwrap() >= case.calls as u64);
                    if case.revert {
                        assert_eq!(metrics["logs"],0);
                        assert_eq!(metrics["storage_changes"],0);
                    }
                }
                seen += 1;
            }
            assert_eq!(seen,88);
        }

        #[test]
        fn committed_and_reverted_transactions_do_not_warm_or_mutate_next_sample() {
            let cases = workloads::all(env());
            let find = |name: &str| cases.iter().find(|c| c.name == name).unwrap();
            let transfer = find("transfer");
            let first = sample(transfer, &transfer.hand);
            assert!(first.0["logs"].as_u64().unwrap() > 0);
            assert!(first.0["storage_changes"].as_u64().unwrap() > 0);
            for name in ["half", "rollback", "reads/16", "swap_v2", "batch/4"] {
                let case = find(name);
                let _ = sample(case, &case.hand);
                assert_eq!(sample(transfer, &transfer.hand), first, "after {name}");
            }
        }

        #[test]
        fn parallel_samples_start_from_the_same_cold_snapshot() {
            let transfer = workloads::all(env()).into_iter().find(|c| c.name == "transfer").unwrap();
            let expected = sample(&transfer, &transfer.hand);
            std::thread::scope(|scope| {
                for _ in 0..4 {
                    scope.spawn(|| assert_eq!(sample(&transfer, &transfer.hand), expected));
                }
            });
        }

        #[test]
        fn ordered_calls_and_native_value_are_observable_even_on_rollback() {
            let case = custom(vec![], 7, true, 2);
            let measure = |a: u8, b: u8, first: u8, second: u8| {
                let source = format!("call(0x0000000000000000000000000000000000000004,{first},0x{a:02x});
            call(0x0000000000000000000000000000000000000004,{second},0x{b:02x});revert;");
                sample(&case, &mulc::compile(&source).unwrap()).1
            };
            let original = measure(1,2,1,2);
            assert_eq!(original,measure(1,2,1,2));
            assert_ne!(original,measure(2,1,1,2));
            assert_ne!(original,measure(1,2,2,1));
        }

        fn mismatch(case: Case, source: &str, cause: &str) {
            let code = mulc::compile(source).unwrap();
            let env = env();
            let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(||
                env.measure(&case,"independent reference",Some(&code)))).expect_err("bad sample accepted");
            let msg = error.downcast_ref::<String>().map(String::as_str)
                .or_else(|| error.downcast_ref::<&str>().copied()).unwrap_or("");
            assert!(msg.contains(&case.name) && msg.contains("independent reference") && msg.contains(cause), "{msg}");
        }

        #[test]
        fn wrong_success_payload_is_rejected() {
            mismatch(custom(word(1),0,false,0),"halt 2;","result");
        }

        #[test]
        fn wrong_revert_payload_is_rejected() {
            mismatch(custom(vec![],0,true,0),"revert 'reason';","revert");
        }

        #[test]
        fn wrong_exit_kind_is_rejected_in_both_directions() {
            mismatch(custom(vec![],0,false,0),"revert;","unexpected");
            mismatch(custom(vec![],0,true,0),"halt;","unexpected");
        }

        #[test]
        fn missing_and_extra_direct_calls_are_rejected() {
            mismatch(custom(vec![],0,false,1),"halt;","call count");
            mismatch(custom(vec![],0,false,0),
                "call(0x0000000000000000000000000000000000000004,0,0x);halt;","call count");
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(24))]

            #[test]
            fn inline_data_is_counted_as_payload_even_when_it_looks_like_instructions(
                data in prop::collection::vec(any::<u8>(),0..257), revert in any::<bool>()
            ) {
                let n = (data.len() as u32).to_be_bytes();
                let exit = if revert { 3 } else { 2 };
                let code = [vec![0],n.to_vec(),data.clone(),vec![0,0,0,0,8,0,0,0,0],n.to_vec(),vec![exit]].concat();
                let (metrics, _) = sample(&custom(data,0,revert,0), &code);
                accounting(&metrics, &input(&code));
                let stats = &metrics["program"];
                prop_assert_eq!(stats["bytes"].as_u64(),Some(code.len() as u64));
                prop_assert_eq!(stats["instructions"].as_u64(),Some(3));
                prop_assert_eq!(stats["push_payload_bytes"].as_u64(),Some(u32::from_be_bytes(n) as u64 + 8));
                let mut expected = json!({"0x00":2});
                expected[format!("0x{exit:02x}")] = json!(1);
                prop_assert_eq!(&stats["static_opcodes"], &expected);
            }

            #[test]
            fn identical_names_do_not_cache_different_inputs_or_programs(
                a in 0u128..10000, b in 0u128..10000, bias in 1u128..1000
            ) {
                let first = custom(word(a),a,false,0);
                let last = custom(word(b+bias),b,false,0);
                let x = mulc::compile("halt callvalue();").unwrap();
                let y = mulc::compile(&format!("halt callvalue()+{bias};")).unwrap();
                let original = sample(&first,&x);
                let alternate = sample(&last,&y);
                prop_assert_ne!(&original.0["program"]["keccak"], &alternate.0["program"]["keccak"]);
                prop_assert_eq!(original, sample(&first,&x));
            }
        }
    }


    mod reports {
        use super::*;
        use crate::dependencies::report;
        use proptest::prelude::*;

        #[test]
        fn paired_workload_filter_reports_both_costs_and_signed_differences() {
            let result = report("scalar_path/");
            assert_eq!(result["count"], 0);
            let pairs = result["comparisons"].as_object().unwrap();
            assert_eq!(result["comparison_count"], pairs.len());
            assert!(pairs.len() >= 4);
            for (name, row) in pairs {
                assert!(name.starts_with("scalar_path/"));
                assert_ne!(row["source"], row["control_source"]);
                assert_eq!(row["candidate"]["direct_calls"], row["control"]["direct_calls"]);
                for key in ["tx_gas", "execution_gas", "steps", "peak_frame_bytes", "calldata_gas",
                            "refund", "calldata_bytes"] {
                    let actual = row["candidate"][key].as_i64().unwrap();
                    let base = row["control"][key].as_i64().unwrap();
                    assert_eq!(row["delta"][key], actual - base, "{name}: {key}");
                }
                let size = |label: &str| row[label]["program"]["bytes"].as_i64().unwrap();
                assert_eq!(row["delta"]["program_bytes"], size("candidate") - size("control"));
            }
            let staged = &pairs["scalar_path/reassign/17"];
            for label in ["hand", "solidity"] {
                assert!(staged[label]["execution_gas"].is_u64(), "{label}");
            }
        }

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
        fn runtime_reports_separate_incremental_costs_for_each_implementation() {
            let result = report("decode/records/");
            for implementation in ["mul", "hand", "solidity"] {
                let pairs = &result[format!("{implementation}_pairs")];
                for (action, control) in [("validate","forward"), ("reencode","validate"),
                    ("middle","control_middle"), ("mutate","reencode")] {
                    let name = format!("decode/records/{action}/6/65");
                    let base = format!("decode/records/{control}/6/65");
                    assert_eq!(pairs[&name]["relative_to"], base);
                    for metric in ["execution_gas", "tx_gas", "steps", "peak_frame_bytes"] {
                        let cost = |key: &str| result["cases"][key][implementation][metric].as_i64().unwrap();
                        assert_eq!(pairs[&name]["delta"][metric], cost(&name) - cost(&base));
                    }
                }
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
    }

}

mod dependencies {
    use serde_json::Value;
    use std::{env, fs, path::{Path, PathBuf}, process::{Command, Output}, sync::OnceLock};
    use tempfile::tempdir;

    const CHAIN_SCRIPT: &str = "tests/fixtures/compile.cjs";
    const BENCH_SCRIPT: &str = "benches/performance/compile.cjs";
    const ROOT: &str = "MUL_MULTICALL4_ROOT";
    const SOLJSON: &str = "soljson-v0.8.36+commit.8a079791.js";

    fn compiler(script: &str) -> Command {
        let mut cmd = Command::new("node");
        cmd.arg(Path::new(env!("CARGO_MANIFEST_DIR")).join(script));
        cmd
    }

    pub(super) fn artifacts(script: &str) -> &'static Value {
        static CHAIN: OnceLock<Value> = OnceLock::new();
        static BENCH: OnceLock<Value> = OnceLock::new();
        let cell = match script { CHAIN_SCRIPT => &CHAIN, BENCH_SCRIPT => &BENCH, _ => panic!("unknown fixture {script}") };
        cell.get_or_init(|| {
            let cwd = tempdir().unwrap();
            let result = compiler(script).current_dir(cwd.path()).output().expect("Node.js required");
            assert!(result.status.success(), "{script}: {}",String::from_utf8_lossy(&result.stderr));
            serde_json::from_slice(&result.stdout).expect("fixture must emit one JSON object")
        })
    }

    #[test]
    fn independent_compilers_agree_on_fixture_interfaces_and_solidity_version() {
        let chain = artifacts(CHAIN_SCRIPT);
        let bench = artifacts(BENCH_SCRIPT);
        for name in ["Multicall4V1", "Asset", "Router", "Book", "Runner"] {
            let contracts = if name == "Runner" { vec![bench] } else { vec![chain,bench] };
            for contracts in contracts {
                let object = contracts[name]["evm"]["bytecode"]["object"].as_str().expect(name);
                let code = revm::primitives::hex::decode(object).unwrap();
                let end = code.len();
                let size = u16::from_be_bytes(code[end-2..].try_into().unwrap()) as usize;
                let metadata = &code[end-2-size..end-2];
                assert!(metadata.windows(9).any(|w| w == b"\x64solc\x43\x00\x08\x24"),
                    "{name}: expected Solidity 0.8.36 metadata");
            }
            if matches!(name, "Asset" | "Router" | "Book") {
                assert!(!bench[name]["abi"].as_array().unwrap().is_empty());
                assert_eq!(chain[name]["abi"],bench[name]["abi"],"{name}");
            }
        }
    }

    #[test]
    fn isolated_probe() {
        match env::var("MUL_TEST_PROBE").as_deref() {
            Ok("benchmark") => crate::benchmark::run(),
            Ok("chain") => crate::chain::scenario(|c| {
                assert_eq!(c.simulate(&c.compile("halt;"), 0), Ok(vec![]));
            }),
            Ok("runtime") | Err(_) => {
                let bytes = mulc::compile("halt 1;").unwrap();
                assert_eq!(crate::runtime::execute(&bytes,0),crate::runtime::Outcome::Returned(crate::chain::word(1)));
            }
            Ok(other) => panic!("unknown test probe {other}"),
        }
    }

    fn probe(kind: &str) -> Command {
        let mut command = Command::new(env::current_exe().unwrap());
        command.args(["--exact","dependencies::isolated_probe","--nocapture","--test-threads=1"])
            .env("MUL_TEST_PROBE",kind).env("MUL_BENCH_FILTER","identity").env("RUST_BACKTRACE","0");
        command
    }

    fn failure(out: Output, required: &[&str]) {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let summary: String = stderr.chars().take(1600).collect();
        assert!(out.status.code().is_some() && !out.status.success(), "expected explicit failure: {summary}");
        let diagnostic = stderr.to_lowercase();
        for term in required {
            assert!(diagnostic.contains(&term.to_lowercase()), "missing {term:?}: {summary}");
        }
    }

    pub(super) fn report(filter: &str) -> Value {
        let dir = tempdir().unwrap();
        let result = probe("benchmark").env("MUL_BENCH_FILTER",filter).current_dir(dir.path()).output().unwrap();
        assert!(result.status.success(),"{}",String::from_utf8_lossy(&result.stderr));
        let stdout = String::from_utf8(result.stdout).unwrap();
        let start = stdout.find('{').expect("missing benchmark JSON report");
        let mut stream = serde_json::Deserializer::from_str(&stdout[start..]).into_iter::<Value>();
        let report = stream.next().unwrap().unwrap();
        assert!(!stdout[start+stream.byte_offset()..].contains('{'),"multiple reports");
        report
    }

    #[test]
    fn empty_selection_is_not_a_successful_benchmark() {
        failure(probe("benchmark").env("MUL_BENCH_FILTER","unknown-workload").output().unwrap(),
            &["no workloads","unknown-workload"]);
    }

    #[test]
    fn missing_node_names_prerequisite_for_both_consumers() {
        let empty = tempdir().unwrap();
        for kind in ["chain","benchmark"] {
            failure(probe(kind).env("PATH",empty.path()).output().unwrap(),&["node"]);
        }
    }

    #[cfg(unix)]
    fn with_node_only() -> tempfile::TempDir {
        let dir = tempdir().unwrap();
        let node = env::split_paths(&env::var_os("PATH").unwrap()).map(|dir| dir.join("node"))
            .find(|p| p.is_file()).expect("Node.js required");
        std::os::unix::fs::symlink(node.canonicalize().unwrap(),dir.path().join("node")).unwrap();
        dir
    }

    #[cfg(unix)]
    #[test]
    fn missing_anvil_is_explicit_for_chain_but_not_required_by_revm() {
        let dir = with_node_only();
        failure(probe("chain").env("PATH",dir.path()).output().unwrap(),&["anvil"]);
        for kind in ["runtime","benchmark"] {
            let result = probe(kind).env("PATH",dir.path()).output().unwrap();
            assert!(result.status.success(),"{kind}: {}",String::from_utf8_lossy(&result.stderr));
            assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
        }
    }

    #[cfg(unix)]
    fn fake_node(script: &str) -> tempfile::TempDir {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir().unwrap();
        let node = dir.path().join("node");
        fs::write(&node,format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(node,fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }

    #[cfg(unix)]
    #[test]
    fn failing_compiler_keeps_original_stderr_even_with_json_on_stdout() {
        let dir = fake_node("echo '{}'; echo 'fixture compiler failure' >&2; exit 17");
        for kind in ["chain","benchmark"] {
            failure(probe(kind).env("PATH",dir.path()).output().unwrap(), &["fixture compiler failure"]);
        }
    }

    #[cfg(unix)]
    #[test]
    fn malformed_compiler_output_identifies_fixture_stage_and_format() {
        let dir = fake_node("echo 'not json'");
        for kind in ["benchmark","chain"] {
            failure(probe(kind).env("PATH",dir.path()).output().unwrap(),&["fixture","json"]);
        }
    }

    #[cfg(unix)]
    #[test]
    fn missing_contract_is_reported_by_name_before_deployment() {
        let dir = fake_node("echo '{}'");
        for kind in ["benchmark","chain"] {
            let out = probe(kind).env("PATH",dir.path()).output().unwrap();
            let diagnostic = String::from_utf8_lossy(&out.stderr);
            assert!(["Asset","Router","Book","Multicall4V1","Runner"].iter()
                .any(|name| diagnostic.contains(*name)), "missing contract name: {diagnostic}");
            failure(out, &["contract"]);
        }
    }

    #[test]
    fn missing_soljson_in_explicit_checkout_never_falls_back_to_sibling() {
        let dir = tempdir().unwrap();
        for script in [CHAIN_SCRIPT,BENCH_SCRIPT] {
            failure(compiler(script).env(ROOT,dir.path()).output().unwrap(),
                &[SOLJSON,dir.path().file_name().unwrap().to_str().unwrap()]);
        }
    }

    #[test]
    fn explicit_checkout_is_used_even_if_its_runtime_is_missing() {
        let dir = tempdir().unwrap();
        failure(probe("runtime").env(ROOT,dir.path()).output().unwrap(),
            &["Multicall4V1.json",dir.path().file_name().unwrap().to_str().unwrap()]);
    }

    fn fixture_path(dir: &Path) -> PathBuf {
        dir.join("out/Multicall4V1.sol/Multicall4V1.json")
    }

    #[test]
    fn invalid_runtime_artifacts_name_path_and_reason() {
        let dir = tempdir().unwrap();
        let path = fixture_path(dir.path());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        for (data,reason) in [
            ("{","json"),
            ("{}","deployedBytecode"),
            (r#"{"deployedBytecode":{"object":"0x"}}"#,"empty"),
            (r#"{"deployedBytecode":{"object":"0xgg"}}"#,"hex"),
        ] {
            fs::write(&path,data).unwrap();
            failure(probe("runtime").env(ROOT,dir.path()).output().unwrap(),&["Multicall4V1.json",reason]);
        }
    }

    fn checkout() -> PathBuf {
        env::var_os(ROOT).map(PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../multicall4"))
    }

    #[cfg(unix)]
    #[test]
    fn checkout_missing_contract_sources_names_the_missing_source() {
        let dir = tempdir().unwrap();
        std::os::unix::fs::symlink(checkout().join(SOLJSON).canonicalize().unwrap(),
            dir.path().join(SOLJSON)).unwrap();
        for script in [CHAIN_SCRIPT,BENCH_SCRIPT] {
            failure(compiler(script).env(ROOT,dir.path()).output().unwrap(), &["Multicall4V1.sol"]);
        }
    }

    #[cfg(unix)]
    #[test]
    fn missing_openzeppelin_submodule_is_identifiable_for_both_compilers() {
        let dir = tempdir().unwrap();
        for name in [SOLJSON,"src"] {
            std::os::unix::fs::symlink(checkout().join(name).canonicalize().unwrap(),
                dir.path().join(name)).unwrap();
        }
        for script in [CHAIN_SCRIPT,BENCH_SCRIPT] {
            failure(compiler(script).env(ROOT,dir.path()).output().unwrap(), &["openzeppelin"]);
        }
    }

    #[test]
    fn relocated_runtime_needs_neither_anvil_nor_solidity_sources() {
        let root = checkout();
        let dir = tempfile::Builder::new().prefix("fixture checkout with spaces ").tempdir().unwrap();
        let target = fixture_path(dir.path());
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(fixture_path(&root),target).unwrap();
        let result = probe("runtime").env(ROOT,dir.path()).env("PATH",dir.path())
            .current_dir(dir.path()).output().unwrap();
        assert!(result.status.success(),"{result:?}");
        assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
    }
}

mod backends {
    use super::{chain, runtime};
    use proptest::prelude::*;
    use runtime::Outcome::{Returned, Reverted};

    #[test]
    fn revm_snapshots_do_not_leak_counters_balances_or_reverts() {
        let source = format!("(bool ok,bytes r)=call({},1,0x);if(!ok){{revert 'call';}}
        if(callvalue()==1){{revert r;}}halt uint(r)+balance(self());",
            chain::hexdata(&runtime::COUNTER));
        let code = mulc::compile(&source).unwrap();
        let first = runtime::execute_measured(&code,3,20_000_000);
        assert_eq!(first.0,Returned(chain::word(3)));
        for _ in 0..3 {
            assert_eq!(runtime::execute(&code,1),Reverted(chain::bytes(&chain::word(1))));
            assert_eq!(runtime::execute_measured(&code,3,20_000_000),first);
        }
    }

    #[test]
    fn local_anvil_restores_post_deployment_state_between_scenarios() {
        let mut addresses = None;
        chain::scenario(|c| {
            let code = c.compile("halt chainid();");
            assert_eq!(c.simulate(&code,0),Ok(chain::word(31337)));
            c.mint(&c.token,&c.vm,51);
            c.balance(&c.token,&c.vm,51);
            addresses = Some((c.vm.clone(),c.token.clone()));
        });
        chain::scenario(|c| {
            assert_eq!(addresses.as_ref().unwrap(), &(c.vm.clone(),c.token.clone()));
            c.balance(&c.token,&c.vm,0);
            assert_eq!(c.read(&c.token,"totalSupply()",&[]),chain::word(0));
        });
    }

    #[test]
    fn local_simulation_never_commits_and_reverted_submission_retains_no_logs() {
        chain::scenario(|c| {
            c.mint(&c.token,&c.vm,20);
            let transfer = "import t from 'Asset.json';
            (bool ok,bytes reply)=call($TOKEN,0,t.transfer(address,uint256).encode($TO,7));
            if(!ok){revert 'transfer';}";
            let success = c.compile(&format!("{transfer}halt uint(reply);"));
            let failure = c.compile(&format!("{transfer}revert 'undo';"));
            assert_eq!(c.simulate(&success,0),Ok(chain::word(1)));
            c.balance(&c.token,&c.vm,20);
            c.balance(&c.token,&c.recipient,0);
            let receipt = c.submit(&failure,Err(&chain::bytes(b"undo")));
            assert_eq!(receipt["logs"],serde_json::json!([]));
            c.balance(&c.token,&c.vm,20);
            c.balance(&c.token,&c.recipient,0);
            let receipt = c.submit(&success,Ok(&chain::word(1)));
            assert_eq!(receipt["logs"].as_array().unwrap().len(),1);
            c.balance(&c.token,&c.vm,13);
            c.balance(&c.token,&c.recipient,7);
        });
    }

    #[test]
    fn runtime_only_tests_do_not_require_solidity_or_chain_tools() {
        let code = mulc::compile("halt callvalue()+1;").unwrap();
        assert_eq!(runtime::execute(&code, 17),Returned(chain::word(18)));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(12))]

        #[test]
        fn anvil_and_revm_preserve_identical_raw_payloads(
            data in prop::collection::vec(any::<u8>(),0..80), n in 0u128..1024, revert in any::<bool>()
        ) {
            let exit = if revert { "revert" } else { "halt" };
            let src = format!("bytes p={};{exit} concat(p,bytes(callvalue()));",chain::hexdata(&data));
            let code = mulc::compile(&src).unwrap();
            let expected = chain::bytes(&[data,chain::word(n)].concat());
            let outcome = if revert { Reverted(expected.clone()) } else { Returned(expected.clone()) };
            prop_assert_eq!(runtime::execute(&code,n),outcome);
            chain::scenario(|c| {
                let published = c.compile(&src);
                assert_eq!(published,code);
                assert_eq!(c.simulate(&published,n),if revert {Err(expected)} else {Ok(expected)});
            });
        }

        #[test]
        fn reverting_with_empty_bytes_differs_from_empty_success_and_empty_trap(n in 0u128..16) {
            let code = mulc::compile("if(callvalue()==0){halt;}if(callvalue()==1){revert;}revert 0x;").unwrap();
            let expected = match n {
                0 => Returned(vec![]),
                1 => Reverted(vec![]),
                _ => Reverted(vec![0;4]),
            };
            prop_assert_eq!(runtime::execute(&code,n),expected);
        }
    }
}

