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
