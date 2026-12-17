use super::*;
use sha3::{Digest,Keccak256};

cases! {
    nonzero_literal: "halt callvalue()/7+callvalue()%7;", 23 => Returned(word(5));
    negative_divisor: "halt -15/(-sint(3));", 0 => Returned(word(5));
    known_zero_still_traps: "halt callvalue()/(2-2);", 5 => Reverted(vec![]);
    zero_numerator_still_traps: "halt 0%callvalue();", 0 => Reverted(vec![]);
    high_bit_nonzero: "uint d=1<<255;halt d/d+d%d;", 0 => Returned(word(1));
    signed_min_divided_by_minus_one: "sint x=sint(uint(1)<<255);sint d= -sint(callvalue());halt x/d;", 1 =>
        Returned([vec![128],vec![0;31]].concat());
    negative_quotient: "sint d= -sint(callvalue());halt uint(-(sint(15)/d));", 3 => Returned(word(5));
    wrapped_denominator: "uint d=callvalue();uint x=9/d;d=d+~uint(0);halt x+1/d;", 1 => Reverted(vec![]);
    known_word_cast: "halt uint(bytes(callvalue()));", u128::MAX => Returned(word(u128::MAX));
    signed_word_cast: "halt sint(bytes(-sint(callvalue())));", 1 => Returned(vec![255;32]);
    address_round_trip: "bytes b=bytes(caller());halt address(b);", 0 => Returned(runtime::USER.to_vec());
    boolean_width: "halt bool(bytes(callvalue()>0));", 2 => Returned(vec![1]);
    noncanonical_boolean_cast_is_nonzero: "bytes b=0xff;halt bool(b);", 0 => Returned(vec![1]);
    exact_concat_width: "bytes b=concat(bytes(caller()),0x000102030405060708090a0b);halt uint(b);", 0 =>
        Returned([runtime::USER.to_vec(),(0u8..12).collect()].concat());
    exact_hash_width: "bytes b=keccak(bytes(callvalue()));halt uint(b);", 19 => Returned(Keccak256::digest(word(19)).to_vec());
    exact_slice_width: "bytes b=concat('a',bytes(callvalue()));halt uint(slice(b,1,32));", 11 => Returned(word(11));
    exact_code_copy_width: "halt uint(extcodecopy(caller(),0,32));", 0 => Returned(word(0));
    mismatched_known_cast: "halt address(bytes(callvalue()));", 0 => Reverted(vec![]);
    successful_cast_does_not_prove_other_width: "bytes b=bytes(callvalue());uint x=uint(b);halt address(b);", 4 => Reverted(vec![]);
    length_proof_does_not_prove_value: "bytes b=bytes(callvalue());uint x=uint(b);halt 10/x;", 0 => Reverted(vec![]);
    loop_invariant_divisor_not_used_on_empty_path: "uint d=callvalue();uint s=0;while{if(s==d){break;}s=s+d/d;}halt s;", 0 => Returned(word(0));
    assignment_preserves_snapshot_only: "uint d=callvalue();uint saved=d;uint x=12/d;d=0;halt x+9/saved;", 3 => Returned(word(7));
    sibling_scopes_have_distinct_values: "{uint d=callvalue();uint x=12/d;}{uint d=0;halt 12/d;}", 3 => Reverted(vec![]);
}

guarded! {
    repeat_divisor: "uint d=callvalue();halt 50/d+20/d+7%d;", 5 => word(16), 0;
    repeated_signed_divisor: "sint d=sint(callvalue());halt sint(21)/d+sint(11)%d;", 3 => word(9), 0;
    modulo_then_division: "uint d=callvalue();uint rem=17%d;halt rem+20/d;", 4 => word(6), 0;
    independently_versioned_locals: "uint a=2;uint b=callvalue();uint x=12/a;halt x+9/b;", 3 => word(9), 0;
    overwritten_after_success: "uint d=callvalue();uint q=12/d;d=d-1;halt q+6/d;", 3 => word(7), 1;
    changed_after_branch: "uint d=callvalue();if(d==0){revert;}if(d==2){d=0;}halt 12/d;", 3 => word(4), 2;
    only_one_path_proves_nonzero: "uint d=callvalue();if(d>2){uint x=12/d;}halt 10/d;", 2 => word(5), 0;
    merge_with_disagreeing_values: "uint d=3;if(callvalue()==0){d=0;}else{d=2;}halt 10/d;", 1 => word(5), 0;
    guarded_and: "uint d=callvalue();halt d!=0 && 9/(d-1)>0;", 0 => vec![0], 1;
    guarded_or: "uint d=callvalue();halt d==0 || 8%(d-1)>0;", 0 => vec![1], 1;
    checked_left_does_not_prove_right: "uint d=callvalue();halt (d!=0 && 12/d>0) || 10/d>1;", 3 => vec![1], 0;
    signed_reinterpretation: "sint d=sint(callvalue())-sint(2);halt sint(12)/d;", 5 => word(4), 2;
    loop_backedge: "uint d=2;uint i=0;uint s=0;while{if(i==callvalue()){break;}s=s+8/d;d=d-1;i=i+1;}halt s;", 2 => word(12), 3;
    continue_invalidates_divisor: "uint d=2;uint i=0;while{if(i==callvalue()){break;}uint x=8/d;i=i+1;d=0;continue;}halt i;", 1 => word(1), 2;
    per_invocation: "fn q(uint d)->uint{return 12/d+6/d;}halt q(3)+q(callvalue());", 2 => word(15), 0;
    recursive_invocation: "fn q(uint d)->uint{if(d==callvalue()){return 0;}return 12/d+q(d-1);}halt q(3);", 1 => word(10), 4;
    overwritten_length: "bytes b=bytes(callvalue());uint x=uint(b);b=slice(b,0,callvalue());halt x+uint(b);", 32 => word(64), 31;
    width_on_one_arm_only: "bytes b='x';if(callvalue()==2){b=bytes(callvalue());}halt uint(b);", 2 => word(2), 1;
    equal_width_different_values: "bytes b=bytes(uint(9));uint a=uint(b);b=bytes(callvalue());halt a/uint(b);", 3 => word(3), 0;
    dynamic_bool_length: "bytes b=slice(0xff00,0,callvalue());halt bool(b);", 1 => vec![1], 2;
    dynamic_address_length: "bytes b=slice(bytes(caller()),0,callvalue());halt address(b);", 20 => runtime::USER.to_vec(), 19;
    field_replacement: "struct S {bytes data;}S x=S(bytes(uint(9)));uint a=uint(x.data);x.data=slice(x.data,0,callvalue());halt uint(x.data)+a;", 32 => word(18), 0;
    mutable_element_width: "bytes[] xs=[bytes(uint(8))];uint x=uint(xs[0]);xs[0]=slice(xs[0],0,callvalue());halt x+uint(xs[0]);", 32 => word(16), 31;
}

#[test]
fn explicit_guards_keep_their_own_failure_payloads() {
    for src in [
        "uint d=callvalue();if(d==0){revert 'zero';}halt 12/d;",
        "uint d=callvalue();if(d>0){halt 12/d;}revert 'zero';",
        "uint d=callvalue();if(d!=0){halt 12/d;}else{revert 'zero';}",
    ] {
        run(src,&[(0,Reverted(bytes(b"zero"))),(3,Returned(word(4)))]);
    }
}

#[test]
fn explicit_width_guard_dominates_only_the_success_path() {
    run("bytes b=slice(bytes(uint(8)),0,callvalue());if(len(b)!=32){revert 'width';}halt uint(b);",
        &[(31,Reverted(bytes(b"width"))),(32,Returned(word(8))),(33,Reverted(vec![]))]);
}
