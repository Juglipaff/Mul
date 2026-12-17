use super::*;

cases! {
    divisor_expression_runs_once: &counter("halt 12/tick()+tick();"), 0 => Returned(word(14));
    separate_calls_are_not_same_divisor: &counter("uint a=10/tick();halt a+10/(tick()-2);"), 0 => Reverted(vec![]);
    same_syntax_different_divisors: &counter("uint a=10/(2-tick());halt a+10/(2-tick());"), 0 => Reverted(vec![]);
    nonzero_guard_does_not_cache_call: &counter("if(tick()==0){revert;}halt 12/tick()+tick();"), 0 => Returned(word(9));
    effectful_index_is_evaluated_once: &counter("uint[] a=[3,7];halt a[tick()-1]*10+tick();"), 0 => Returned(word(32));
    equivalent_index_syntax_different_values: &counter("uint[] a=[3,7];halt a[tick()]+a[tick()];"), 0 => Reverted(vec![]);
    read_write_effect_order: &counter("uint[] a=[0];a[tick()-1]=tick();halt a[0]*10+tick();"), 0 => Returned(word(23));
    checked_slice_inputs_run_once: &counter("bytes b=slice('abcd',tick(),tick());halt concat(b,bytes(tick()));"), 0 =>
        Returned(bytes(&[b"bc".to_vec(),word(3)].concat()));
    cast_keeps_effect: &counter("halt uint(bytes(tick()))*10+tick();"), 0 => Returned(word(12));
    checked_concatenation_keeps_effect: &counter("halt uint(concat(0x,bytes(tick())))+tick();"), 0 => Returned(word(3));
    checked_hash_keeps_effect: &counter("uint x=uint(keccak(bytes(tick())));halt tick();"), 0 => Returned(word(2));
    abi_argument_effects: &counter("bytes b=(uint8,uint8).encode(tick(),tick());halt concat(b,bytes(tick()));"), 0 =>
        Returned(bytes(&[word(1),word(2),word(3)].concat()));
    abi_second_argument_can_fail: &counter("bytes b=(uint8,uint8).encode(tick()+254,tick()+254);halt b;"), 0 => Reverted(vec![]);
    later_revert_cannot_preempt_bounds_failure: "fn fail()->uint{revert 'rhs';}uint[] a=[9];a[callvalue()]=fail();halt;", 1 => Reverted(vec![]);
    earlier_revert_preempts_bad_width: "fn fail()->bytes{revert 'first';}halt uint(fail())+uint('a');", 0 => Reverted(bytes(b"first"));
    earlier_revert_preempts_division: "fn fail()->uint{revert 'left';}halt fail()/callvalue();", 0 => Reverted(bytes(b"left"));
    failed_divisor_preempts_user_revert: "fn fail()->uint{revert 'right';}halt 9/callvalue()+fail();", 0 => Reverted(vec![]);
    dynamic_target_preempts_rhs: "fn fail()->uint{revert 'late';}uint[][] a=[[1]];uint i=0;uint x=a[i][i];pop(a[i]);a[i][i]=fail();halt x;", 0 => Reverted(vec![]);
    skipped_rhs_cannot_hoist_guard: &counter("bool ok=callvalue()==0 || tick()/callvalue()>0;halt uint(ok)*10+tick();"), 0 => Returned(word(11));
    eager_rhs_cannot_drop_guard: "halt false & (9/callvalue()>0);", 0 => Reverted(vec![]);
    no_speculative_loop_check: &counter("while{if(callvalue()==0){break;}uint x=1/tick();break;}halt tick();"), 0 => Returned(word(1));
    discarded_division_still_traps: "uint x=1/callvalue();x=9;halt x;", 0 => Reverted(vec![]);
    discarded_slice_still_traps: "slice('abc',callvalue(),2);halt 1;", 2 => Reverted(vec![]);
    unused_abi_input_still_traps: "bytes a=(uint8).encode(callvalue());halt 9;", 256 => Reverted(vec![]);
    unused_cast_still_traps: "uint x=uint('a');halt 1;", 0 => Reverted(vec![]);
    create2_known_salt: "(bool ok,address a)=create2(bytes(callvalue()),0,0x60015ff3);halt ok && extcodesize(a)==1;", 3 => Returned(vec![1]);
    create2_wrong_literal: "create2('bad',0,0x60015ff3);halt 1;", 0 => Reverted(vec![]);
    create2_salt_changed: "bytes salt=bytes(callvalue());create2(salt,0,0x60015ff3);salt='x';create2(salt,0,0x60015ff3);halt 1;", 0 => Reverted(vec![]);
    create2_collision_is_not_a_failed_guard: "bytes salt=keccak(bytes(callvalue()));create2(salt,0,0x60015ff3);
        (bool ok,address a)=create2(salt,0,0x60015ff3);halt !ok && uint(a)==0;", 4 => Returned(vec![1]);
    changed_balance_is_not_still_nonzero: &format!("uint n=8/balance(self());call({},callvalue(),0x);halt n+8/balance(self());",
        literal(&runtime::ECHO)), 2 => Reverted(vec![]);
    return_data_must_be_checked_each_time: &format!("address t={};(bool ok,bytes b)=call(t,0,bytes(uint(9)));uint x=uint(b);
        (bool again,bytes data)=call(t,0,0x01);halt x+uint(data);",literal(&runtime::ECHO)), 0 => Reverted(vec![]);
    canonical_decode_on_external_data: &format!("(bool ok,bytes b)=call({},0,bytes(uint(2)));if(!ok || len(b)!=32){{revert 'call';}}
        bool flag=(bool).decode(b);halt flag;",literal(&runtime::ECHO)), 0 => Reverted(vec![]);
    revert_data_is_not_necessarily_a_word: &format!("(bool ok,bytes b)=call({},0,'x');if(ok){{revert 'call';}}halt uint(b);",literal(&runtime::FAIL)), 0 => Reverted(vec![]);
}

#[test]
fn salt_width_check_runs_after_argument_evaluation() {
    run("fn fail()->uint{revert 'value';}bytes salt=slice(bytes(uint(1)),0,callvalue());
        create2(salt,fail(),0x60015ff3);halt 1;",
        &[(31,Reverted(bytes(b"value"))),(32,Reverted(bytes(b"value")))]);
}

#[test]
fn checked_external_input_and_output_have_independent_obligations() {
    let src = format!("bytes b=slice(bytes(uint(7)),0,callvalue());
        (bool ok,bytes out)=call({},0,b);if(!ok){{revert 'call';}}halt uint(out);",literal(&runtime::ECHO));
    run(&src,&[(31,Reverted(vec![])),(32,Returned(word(7))),(33,Reverted(vec![]))]);
}
