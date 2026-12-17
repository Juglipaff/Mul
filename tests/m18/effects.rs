use super::*;
use runtime::{COUNTER, ECHO, FAIL, REJECT, USER, VM};
use serde_json::json;

type Call = ([u8;20], u64, Vec<u8>);

fn transaction(src: &str, value: u64, calls: &[Call], outcome: Outcome) {
    let revert = matches!(&outcome, Reverted(_));
    let data = match outcome { Returned(b) | Reverted(b) => b };
    let trace: Vec<_> = calls.iter().map(|(target, amount, payload)|
        json!([hex::encode(target), amount, hex::encode(payload)])).collect();
    let case = json!({"value":value, "payload":hex::encode(data), "revert":revert, "calls":trace});
    let (observed, _) = runtime::observe(&emit(src),value);
    assert_eq!(observed, runtime::model(&case), "{src}");
}

#[test]
fn environmental_reads_preserve_width_and_order_in_one_program() {
    let source = "struct Info {address here;address sender;address originator;address miner;
        uint network;uint height;uint time;uint limit;uint base;uint price;uint random;uint funds;}
        halt Info(self(),caller(),origin(),coinbase(),chainid(),number(),timestamp(),
            gaslimit(),basefee(),gasprice(),prevrandao(),balance(self()));";
    let data = [VM.to_vec(),USER.to_vec(),USER.to_vec(),runtime::MINER.to_vec(),
        word(31337),word(1000),word(1_700_000_000),word(30_000_000),word(7),word(11),
        vec![0x88;32],word(99)].concat();
    expect(source,99,Returned(data));
}

#[test]
fn blockhash_and_gas_are_read_at_execution_time() {
    let src = "uint before=gas();bytes prev=blockhash(number()-1);bytes now=blockhash(number());
        if(gas()>=before){revert;}halt concat(prev,now);";
    expect(src,0,Returned(frame(&[vec![0x77;32],vec![0;32]].concat())));
}

#[test]
fn side_effecting_target_amount_and_payload_are_evaluated_left_to_right() {
    let src = format!("fn tick()->uint{{(bool ok,bytes raw)=call({},0,0x);return uint(raw);}}
        fn target(uint n)->address{{if(n!=1){{revert 'order';}}return {};}}
        (bool ok,bytes reply)=call(target(tick()),tick(),bytes(tick()));
        if(!ok){{revert reply;}}halt concat(reply,bytes(balance(self())));",
        literal(&COUNTER), literal(&ECHO));
    let mut calls = vec![(COUNTER,0,vec![]);3];
    calls.push((ECHO,2,word(3)));
    transaction(&src,8,&calls,Returned(frame(&[word(3),word(6)].concat())));
}

#[test]
fn eager_function_arguments_and_lazy_logical_rhs_have_distinct_call_traces() {
    let src = format!("fn tick()->bool{{(bool ok,bytes r)=call({},0,0x);return uint(r)>0;}}
        fn both(bool x,bool y)->bool{{return x&&y;}}
        bool lhs=callvalue()>0;bool eager=both(lhs,tick());bool lazy=lhs&&tick();
        halt concat(bytes(eager),bytes(lazy));",literal(&COUNTER));
    for value in 0..=1u64 {
        let calls = vec![(COUNTER,0,vec![]);1+value as usize];
        transaction(&src,value,&calls,Returned(frame(&[value as u8;2])));
    }
}

#[test]
fn failing_decode_rolls_back_prior_call_and_skips_next_call() {
    let src = format!("call({},1,'first');(bool ok,bytes data)=call({},2,bytes(callvalue()));
        bool b=(bool).decode(data);call({},1,'last');halt b;",
        literal(&COUNTER),literal(&ECHO),literal(&COUNTER));
    transaction(&src,5,&[(COUNTER,1,b"first".to_vec()),(ECHO,2,word(5))],Reverted(vec![]));
}

#[test]
fn loop_local_counters_and_aliased_replies_survive_intervening_reverts() {
    let src = format!("bytes[] saved=bytes[]();uint i=0;while{{if(i==callvalue()){{break;}}
        (bool ok,bytes data)=call({},0,bytes(i));if(!ok){{revert;}}bytes alias=data;
        (bool bad,bytes reason)=call({},0,alias);if(bad){{revert;}}
        push(saved,concat(alias,reason));i=i+1;}}halt saved;",
        literal(&COUNTER),literal(&REJECT));
    let mut calls = Vec::new();
    let mut result = 4u32.to_le_bytes().to_vec();
    for i in 0..4 {
        calls.push((COUNTER,0,word(i)));
        calls.push((REJECT,0,word(i+1)));
        result.extend(frame(&[word(i+1),word(1)].concat()));
    }
    transaction(&src,4,&calls,Returned(result));
}

#[test]
fn failed_creation_restores_funds_and_successful_creation_installs_code() {
    for create in ["create(callvalue(),", "create2(bytes(callvalue()),callvalue(),"] {
        let src = format!("(bool bad,address a)={create}0x5f5ffd);
            if(bad||uint(a)!=0||balance(self())!=callvalue()){{revert 'failure';}}
            (bool ok,address b)={create}0x60015ff3);
            halt ok&&balance(b)==callvalue()&&extcodesize(b)==1&&balance(self())==0;");
        expect(&src,17,Returned(vec![1]));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn dependent_calls_preserve_exact_replies_balances_and_outer_rollback(
        data in payloads(), amount in 0u64..12, success in any::<bool>(), rollback in any::<bool>()
    ) {
        let target = if success { ECHO } else { FAIL };
        let exit = if rollback { "revert" } else { "halt" };
        let src = format!("fn relay(address to,uint n,bytes p)->(bool status,bytes output){{
                (bool ok,bytes r)=call(to,n,p);return (ok,r);}}
            bytes input={};(bool ok,bytes first)=relay({},{amount},input);
            bytes request=concat(bytes(ok),first);(bool next,bytes reply)=relay({},1,request);
            call({},0,reply);{exit} concat(first,concat(reply,bytes(balance(self()))));",
            literal(&data),literal(&target),literal(&ECHO),literal(&COUNTER));
        let request = [vec![success as u8],data.clone()].concat();
        let calls = [(target,amount,data.clone()),(ECHO,1,request.clone()),(COUNTER,0,request.clone())];
        let remaining = 15 - if success { amount } else { 0 };
        let bytes = frame(&[data,request,word(remaining.into())].concat());
        transaction(&src,16,&calls,if rollback {Reverted(bytes)} else {Returned(bytes)});
    }

    #[test]
    fn code_copy_and_hash_use_exact_lengths(offset in 0usize..12, size in 0usize..40) {
        let src = format!("address a={};bytes p=extcodecopy(a,callvalue(),{size});
            halt concat(p,concat(extcodehash(a),bytes(extcodesize(a))));",literal(&ECHO));
        let code = hex::decode(runtime::ECHO_CODE).unwrap();
        let mut copied = code.iter().skip(offset).take(size).copied().collect::<Vec<_>>();
        copied.resize(size,0);
        copied.extend(Keccak256::digest(&code));
        copied.extend(word(code.len() as u128));
        expect(&src,offset as u128,Returned(frame(&copied)));
    }

    #[test]
    fn deterministic_creation_uses_full_salt_and_rejects_collision(salt in any::<[u8;32]>()) {
        let src = format!("bytes salt={};(bool ok,address a)=create2(salt,0,0x60015ff3);
            (bool again,address b)=create2(salt,0,0x60015ff3);
            if(!ok||again||uint(b)!=0){{revert;}}halt a;", literal(&salt));
        let mut input = vec![0xff];
        input.extend(VM);
        input.extend(salt);
        input.extend(Keccak256::digest([0x60,1,0x5f,0xf3]));
        expect(&src,0,Returned(Keccak256::digest(input)[12..].to_vec()));
    }
}
