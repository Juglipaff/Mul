use proptest::prelude::*;
use serde_json::Value;
use std::panic::{AssertUnwindSafe, catch_unwind};

fn diagnostic(error: Box<dyn std::any::Any + Send>) -> String {
    error.downcast_ref::<String>().cloned()
        .or_else(|| error.downcast_ref::<&str>().map(|s| s.to_string()))
        .expect("measurement failures need a readable diagnostic")
}

fn workload(value: u128, revert: bool) -> Case {
    Case {
        name: "shared label".into(),
        source: String::from(if revert { "revert callvalue();" } else { "halt callvalue();" }),
        value, expected: [vec![0;16], value.to_be_bytes().to_vec()].concat(),
        calls: 0, revert, hand: vec![], native: vec![],
    }
}

fn check_input(row: &Value, code: &[u8]) {
    let mut input = ethabi::short_signature("multicall", &[ethabi::ParamType::Bytes]).to_vec();
    input.extend(ethabi::encode(&[ethabi::Token::Bytes(code.to_vec())]));
    let zeros = input.iter().filter(|&&byte| byte == 0).count();
    let calldata = (zeros * 4 + (input.len()-zeros) * 16) as u64;
    assert_eq!(row["program"]["bytes"], code.len());
    assert_eq!(row["calldata_bytes"], input.len());
    assert_eq!(row["zero_bytes"], zeros);
    assert_eq!(row["calldata_gas"], calldata);
    let number = |field: &str| u128::from(row[field].as_u64().unwrap_or_else(|| panic!("{field}")));
    assert_eq!(number("tx_gas") + number("refund"),
               21_000 + u128::from(calldata) + number("execution_gas"));
    assert!(number("steps") > 0);
    assert!(number("peak_frame_bytes") > 0);
    assert_eq!(number("peak_frame_bytes") % 32, 0);
}

#[test]
fn cached_imports_resolve_real_interfaces_in_any_order() {
    for (file, item, signature) in [
        ("Asset.json", "balanceOf(address)", "balanceOf(address)"),
        ("Book.json", "submitBatch(Order[])", "submitBatch((address,uint256,bytes)[])"),
        ("Asset.json", "transfer(address,uint256)", "transfer(address,uint256)"),
    ] {
        use sha3::{Digest, Keccak256};
        let (env, imports) = context();
        let mut case = workload(0,false);
        case.source = format!("import a from '{file}';struct Order {{address maker;uint amount;bytes memo;}}
                               halt a.{item}.selector;");
        case.expected = [4u32.to_le_bytes().as_slice(), &Keccak256::digest(signature.as_bytes())[..4]].concat();
        let tokens = mulc::lexer::lex(&case.source).unwrap();
        let ast = mulc::parser::parse(&tokens, case.source.len()).unwrap();
        let typed = mulc::sema::analyze(&ast, "main.mul", imports).unwrap();
        let code = mulc::codegen::generate_typed(&typed).unwrap();
        let (row,_) = env.measure(&case,"linked",Some(&code));
        check_input(&row,&code);
    }
}

#[test]
fn successful_sample_never_masks_a_bad_expectation_or_poison_next_run() {
    let case = workload(19,false);
    let code = mulc::compile(&case.source).unwrap();
    let run = |input: &Case| context().0.measure(input,"candidate",Some(&code));
    let expected = run(&case);
    for kind in 0..3 {
        let mut bad = workload(19,false);
        match kind {
            0 => bad.expected[31] ^= 1,
            1 => bad.revert = true,
            _ => bad.calls = 1,
        }
        let error = catch_unwind(AssertUnwindSafe(|| run(&bad))).expect_err("invalid measurement accepted");
        let text = diagnostic(error);
        assert!(text.contains("shared label") && text.contains("candidate"), "{text}");
        assert_eq!(run(&case),expected);
    }
}

#[test]
fn concurrent_readers_observe_independent_cold_transactions() {
    let env = context().0;
    let source = format!("import t from 'Asset.json';(bool ok,bytes r)=call({:#x},0,
        t.transfer(address,uint256).encode(caller(),1));if(!ok){{revert r;}}halt callvalue();",env.asset);
    let tokens = mulc::lexer::lex(&source).unwrap();
    let ast = mulc::parser::parse(&tokens,source.len()).unwrap();
    let typed = mulc::sema::analyze(&ast,"main.mul",context().1).unwrap();
    let code = mulc::codegen::generate_typed(&typed).unwrap();
    let mut case = workload(0,false);
    case.source = source;
    case.calls = 1;
    let run = || context().0.measure(&case,"transfer",Some(&code));
    let expected = run();
    assert!(expected.0["storage_changes"].as_u64().unwrap() > 0);
    assert!(expected.0["logs"].as_u64().unwrap() > 0);
    std::thread::scope(|scope| {
        let other = scope.spawn(&run);
        assert_eq!(run(),expected);
        assert_eq!(other.join().unwrap(),expected);
    });
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(6))]

    #[test]
    fn labels_do_not_alias_programs_inputs_or_exit_kinds(value in 0u64..=65535, revert in any::<bool>()) {
        let first = workload(value.into(),revert);
        let code = mulc::compile(&first.source).unwrap();
        let before = context().0.measure(&first,"sample",Some(&code));
        check_input(&before.0,&code);
        for case in [workload((value+1).into(),revert), workload(value.into(),!revert)] {
            let other = mulc::compile(&case.source).unwrap();
            let actual = context().0.measure(&case,"sample",Some(&other));
            check_input(&actual.0,&other);
            if case.revert != revert {
                prop_assert_ne!(&before.0["program"]["keccak"], &actual.0["program"]["keccak"]);
            }
        }
        prop_assert_eq!(context().0.measure(&first,"sample",Some(&code)),before);
    }
}
