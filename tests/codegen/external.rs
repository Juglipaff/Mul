use super::*;
use runtime::{VM, USER, MINER, ECHO, ECHO_CODE, FAIL, COUNTER};

returns! {
    self_address: "halt self();", 0 => VM.to_vec();
    caller: "halt caller();", 0 => USER.to_vec();
    origin: "halt origin();", 0 => USER.to_vec();
    call_value: "halt callvalue();", 91 => word(91);
    coinbase: "halt coinbase();", 0 => MINER.to_vec();
    block_number: "halt number();", 0 => word(1000);
    chain_id: "halt chainid();", 0 => word(31337);
    base_fee: "halt basefee();", 0 => word(7);
    gas_price: "halt gasprice();", 0 => word(11);
    remaining_gas: "halt gas()>0 && gas()<gaslimit();", 0 => vec![1];
    gas_limit: "halt gaslimit();", 0 => word(30_000_000);
    timestamp: "halt timestamp();", 0 => word(1_700_000_000);
    randomness: "halt prevrandao();", 0 => vec![0x88;32];
    previous_hash: "halt blockhash(number()-1);", 0 => bytes(&[0x77;32]);
    unavailable_hash: "halt blockhash(number());", 0 => bytes(&[0;32]);
    self_balance: "halt balance(self());", 73 => word(73);
    account_balance: &format!("halt balance({});",literal(&ECHO)), 0 => word(123);
    code_length: &format!("halt extcodesize({});",literal(&ECHO)), 0 => word(7);
    code_hash: &format!("halt extcodehash({});",literal(&ECHO)), 0 => bytes(&Keccak256::digest(revm::primitives::hex::decode(ECHO_CODE).unwrap()));
    partial_code_zero_fill: &format!("halt extcodecopy({},5,4);",literal(&ECHO)), 0 => bytes(&[0x5f,0xf3,0,0]);
    successful_call: &format!("(bool ok,bytes data)=call({},0,0x001122); if(!ok){{revert;}} halt data;",literal(&ECHO)), 0 => bytes(&[0,17,34]);
    failed_call_returns_payload: &format!("(bool ok,bytes data)=call({},0,'reason'); if(ok){{revert;}} halt data;",literal(&FAIL)), 0 => bytes(b"reason");
    empty_return: "(bool ok,bytes data)=call(coinbase(),0,0x); if(!ok){revert;} halt data;", 0 => bytes(&[]);
    value_forwarded: &format!("address target={}; call(target,callvalue(),0x); halt balance(target);",literal(&ECHO)), 19 => word(142);
    reverted_value_restored: &format!("call({},callvalue(),0x); halt balance(self());",literal(&FAIL)), 19 => word(19);
    dependent_calls: &format!("address target={}; (bool ok,bytes a)=call(target,0,bytes(callvalue())); (bool success,bytes b)=call(target,0,concat(a,'!')); halt b;",literal(&ECHO)), 12 => bytes(&[word(12),vec![33]].concat());
    stateful_calls_execute_in_order: &format!("address t={}; (bool ok,bytes a)=call(t,0,0x); (bool done,bytes b)=call(t,0,0x); halt uint(a)*10+uint(b);",literal(&COUNTER)), 0 => word(12);
    create_installs_code: "(bool ok,address a)=create(0,0x60015ff3); if(!ok){revert;} halt extcodesize(a);", 0 => word(1);
    create_forwards_value: "(bool ok,address a)=create(callvalue(),0x60015ff3); if(!ok){revert;} halt balance(a);", 7 => word(7);
    create_failure: "(bool ok,address a)=create(0,0x5f5ffd); halt !ok && uint(a)==0;", 0 => vec![1];
    create2_collision: "bytes salt=bytes(callvalue()); (bool ok,address a)=create2(salt,0,0x60015ff3); (bool again,address b)=create2(salt,0,0x60015ff3); halt ok && !again && uint(b)==0;", 1 => vec![1];
}

#[test]
fn create2_address_uses_vm_salt_and_initcode_hash() {
    let mut input = vec![0xff];
    input.extend(VM);
    input.extend(word(42));
    input.extend(Keccak256::digest([0x60,1,0x5f,0xf3]));
    let expected = Keccak256::digest(input)[12..].to_vec();
    expect("(bool ok,address a)=create2(bytes(callvalue()),0,0x60015ff3); if(!ok){revert;} halt a;", 42, Returned(expected));
}

#[test]
fn invalid_dynamic_salt_reverts() {
    expect("bytes salt=slice(bytes(self()),0,callvalue()); create2(salt,0,0x00);", 20, Reverted(vec![]));
}

#[test]
fn short_circuit_skips_external_side_effects() {
    let source = format!("fn bump()->bool{{(bool ok,bytes data)=call({},0,0x); return ok;}}
        bool flag=callvalue()>0 && bump(); (bool ok,bytes ret)=call({},0,0x); halt uint(ret);",
        literal(&COUNTER),literal(&COUNTER));
    let program = emit(&source);
    assert_eq!(execute(&program, 0), Returned(word(1)));
    assert_eq!(execute(&program, 1), Returned(word(2)));
}
