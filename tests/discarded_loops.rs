use proptest::prelude::*;
use runtime::{execute, execute_measured, Outcome::{Returned, Reverted}};

mod runtime {
    include!("common/runtime.rs");
    include!("common/observe.rs");

    pub fn exhausts_gas(program: Vec<u8>) -> bool {
        let mut data = ethabi::short_signature("multicall", &[ParamType::Bytes]).to_vec();
        data.extend(ethabi::encode(&[Token::Bytes(program)]));
        let mut evm = Evm::builder()
            .with_db(snapshot())
            .with_spec_id(SpecId::PRAGUE)
            .modify_tx_env(|tx| {
                tx.caller = Address::from(USER);
                tx.transact_to = TxKind::Call(Address::from(VM));
                tx.data = data.into();
                tx.gas_limit = 1_000_000;
            }).build();
        matches!(evm.transact().unwrap().result, ExecutionResult::Halt {
            reason: revm::primitives::HaltReason::OutOfGas(_), ..
        })
    }
}

fn word(n: u128) -> Vec<u8> {
    [[0;16],n.to_be_bytes()].concat()
}

fn helper(guard: &str, body: &str, tail: &str) -> Vec<u8> {
    mulc::compile(&format!("fn sum(uint n)->uint {{
        uint total=0; uint i=0;
        while {{ if(i{guard}n){{break;}} {body} i=i+1; }}
        return total;
    }} {tail}")).unwrap()
}

#[test]
fn unused_reductions_have_constant_cost_even_through_a_wrapper() {
    let base = mulc::compile("halt 9;").unwrap();
    for guard in ["==",">="] {
        let code = helper(guard,"if(i==13){return total;} total=total+i;",
            "fn wrap(uint n)->uint{return sum(n);} wrap(callvalue()); halt 9;");
        for n in [0,1,12,40] {
            let (out,gas) = execute_measured(&code,n,20_000_000);
            assert_eq!(out,Returned(word(9)));
            let (_,control) = execute_measured(&base,n,20_000_000);
            assert!(gas <= control + 1000,"guard={guard} n={n} {gas} vs {control}");
        }
    }
}

#[test]
fn discarded_result_preserves_argument_and_iteration_effects() {
    let tick = format!("(bool ok,bytes b)=call(0x{},0,0x); if(!ok){{revert;}}",
        revm::primitives::hex::encode(runtime::COUNTER));
    let code = helper("==",&tick,&format!("sum(callvalue());{tick}halt uint(b);"));
    assert_eq!(execute(&code,3),Returned(word(4)));
    let argument = helper(">=","total=total+i;",&format!(
        "fn tick()->uint{{{tick}return uint(b);}} sum(tick());halt tick();"));
    assert_eq!(execute(&argument,0),Returned(word(2)));
}

#[test]
fn discarded_loop_preserves_first_trap_or_early_return() {
    let code = helper("==","if(n==4){return i;} total=total+10/(2-i);",
        "sum(callvalue());halt 7;");
    for n in [0,2,4] { assert_eq!(execute(&code,n),Returned(word(7))); }
    assert_eq!(execute(&code,3),Reverted(vec![]));
    let stop = helper(">=","if(i==1){revert 42;}","sum(callvalue());halt 7;");
    assert_eq!(execute(&stop,2),Reverted(word(42)));
}

#[test]
fn unproven_progress_cannot_turn_divergence_into_success() {
    let recursive = helper("==","if(n==1){revert 8;} total=sum(n-1);","sum(3);halt 9;");
    assert_eq!(execute(&recursive,0),Reverted(word(8)));
    for body in ["n=n+1;", "if(i==1){continue;}", "i=0;","i=i+1;"] {
        let code = helper("==",body,"sum(3);halt 9;");
        assert!(runtime::exhausts_gas(code),"{body}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn nested_discarded_calls_preserve_argument_order_and_rollback(
        count in 0u64..8, stop in 0u64..9, skip in any::<bool>(),
    ) {
        let addr = revm::primitives::hex::encode(runtime::COUNTER);
        let source = format!("fn tick(uint marker)->uint{{
            (bool ok,bytes data)=call(0x{addr},1,bytes(marker));
            if(!ok){{revert 99;}}return uint(data);
        }}
        fn work(uint x,uint y,uint n,uint stop)->bool{{
            uint i=0;while{{if(i>=n){{break;}}if(i==stop){{revert 77;}}
            tick(i+3);i=i+1;}}return x<y;
        }}
        bool ignored=callvalue()%2==0 && work(tick(1),tick(2),(callvalue()/2)%16,(callvalue()/32)%16);
        halt tick(100);");
        let value = 512 + count*2 + stop*32 + u64::from(skip);
        let fail = !skip && stop < count;
        let mut markers: Vec<_> = if skip { vec![] } else { (1..=2+count.min(stop)).collect() };
        if !fail { markers.push(100); }
        let calls = markers.iter().map(|&i|
            serde_json::json!([addr,1,revm::primitives::hex::encode(word(i.into()))])
        ).collect::<Vec<_>>();
        let result = if fail { 77 } else { calls.len() as u128 };
        let expected = serde_json::json!({
            "calls":calls,"value":value,"revert":fail,"payload":revm::primitives::hex::encode(word(result))
        });
        let code = mulc::compile(&source).unwrap();
        prop_assert_eq!(runtime::observe(&code,value).0, runtime::model(&expected));
    }

    #[test]
    fn live_and_discarded_reductions_share_return_semantics(n in 0u128..32, limit in 0u128..32) {
        let body = format!("if(i=={limit}){{return total;}} total=total+i;");
        let live = helper("==",&body,"halt sum(callvalue());");
        let both = helper("==",&body,"sum(callvalue());halt sum(callvalue());");
        let m = n.min(limit);
        let expected = word(m*m.saturating_sub(1)/2);
        let (a,gas) = execute_measured(&live,n,20_000_000);
        let (b,twice) = execute_measured(&both,n,20_000_000);
        prop_assert_eq!(a,Returned(expected.clone()));
        prop_assert_eq!(b,Returned(expected));
        prop_assert!(twice <= gas+1000);
    }
}
