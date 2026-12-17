use super::*;
use proptest::prelude::*;
use std::sync::OnceLock;

fn env() -> &'static Env {
    static INSTANCE: OnceLock<Env> = OnceLock::new();
    INSTANCE.get_or_init(|| {
        let artifacts = crate::m19_dependencies::artifacts("benches/m13/compile.cjs");
        Env::new(artifacts)
    })
}

fn custom(expected: Vec<u8>, value: u128, revert: bool, calls: usize) -> Case {
    Case {
        name: "M19 sample".into(), expected, value, revert, calls,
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
fn baseline_and_workload_catalog_are_in_one_to_one_correspondence() {
    let cases = workloads::all(env());
    let mut names = std::collections::BTreeSet::new();
    for case in &cases {
        assert!(names.insert(case.name.as_str()), "duplicate case {}", case.name);
        assert!(!case.source.is_empty() && !case.hand.is_empty() && case.native.len() >= 4);
    }
    let mut rows = include_str!("../m14_1/m13.txt").lines();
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
    let artifacts = crate::m19_dependencies::artifacts("benches/m13/compile.cjs");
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
