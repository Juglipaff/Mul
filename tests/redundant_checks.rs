#[path = "common/runtime.rs"]
mod runtime;
#[path = "common/analysis.rs"]
mod support;

use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};
use support::{checked, literal, word};

fn bytes(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(),data.to_vec()].concat()
}

fn compile(source: &str) -> Vec<u8> {
    mulc::compile(source).unwrap_or_else(|e| panic!("rejected {source}: {e:#}"))
}

fn linked(source: &str, imports: &[(&str,&str)]) -> Vec<u8> {
    mulc::codegen::generate_typed(&checked(source,imports)).expect("emit imported program")
}

fn run(source: &str, cases: &[(u128,Outcome)]) {
    let code = compile(source);
    for (value,expected) in cases {
        assert_eq!(&execute(&code,*value),expected,"{source} with callvalue={value}");
    }
}

fn counter(body: &str) -> String {
    format!("fn tick()->uint{{
        (bool ok,bytes data)=call({},0,0x);
        if(!ok){{revert 'counter';}}
        return uint(data);
    }} {body}",literal(&runtime::COUNTER))
}

macro_rules! cases {
    ($($name:ident: $source:expr, $value:expr => $result:expr;)+) => {$(
        #[test]
        fn $name() {
            run($source,&[($value,$result)]);
        }
    )+};
}

macro_rules! guarded {
    ($($name:ident: $source:expr, $good:expr => $expected:expr, $bad:expr;)+) => {$(
        #[test]
        fn $name() {
            run($source,&[($good,Returned($expected)),($bad,Reverted(vec![]))]);
        }
    )+};
}

mod scalars {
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
}

mod sequences {
    use super::*;

    cases! {
        first_and_last_fixed: "uint[3] xs=[5,7,11];halt xs[0]+xs[1+1];", 0 => Returned(word(16));
        fixed_write_and_read: "uint[3] xs=[5,7,11];xs[2]=callvalue();halt xs[2];", 33 => Returned(word(33));
        fixed_invalid_literal: "uint[2] a=[1,2];halt a[2];", 0 => Reverted(vec![]);
        fixed_invalid_write: "uint[2] a=[1,2];a[2]=7;halt 3;", 0 => Reverted(vec![]);
        fixed_nested: "uint[2][2] a=[[1,2],[3,4]];halt a[0][1]+a[1][0];", 0 => Returned(word(5));
        dynamic_empty: "uint[] a=uint[]();halt a[0];", 0 => Reverted(vec![]);
        zero_length_at_end: "halt slice('abcd',4,0);", 0 => Returned(bytes(b""));
        zero_length_beyond_end: "halt slice('abcd',5,0);", 0 => Reverted(vec![]);
        empty_slice: "halt slice(0x,0,0);", 0 => Returned(bytes(b""));
        empty_pop: "uint[] a=uint[]();pop(a);halt 1;", 0 => Reverted(vec![]);
        known_nonempty_after_push: "uint[] a=uint[]();push(a,callvalue());uint x=a[0];pop(a);halt x+len(a);", 9 => Returned(word(9));
        repeated_pop_invalidates_nonempty: "uint[] a=[7];pop(a);pop(a);halt 7;", 0 => Reverted(vec![]);
        push_then_pop_restores_old_bound: "uint[] a=[3];push(a,7);uint x=a[1];pop(a);halt a[1]+x;", 0 => Reverted(vec![]);
        snapshot_survives_pop: "uint[] a=[2,3];uint[] b=a;uint x=a[1];pop(a);halt x+b[1];", 0 => Returned(word(6));
        snapshot_does_not_grow: "uint[] a=[2];uint[] b=a;push(a,3);uint x=a[1];halt b[1]+x;", 0 => Reverted(vec![]);
        same_size_new_data: "uint[] a=[5,7];uint x=a[1];a=[11,13];halt x+a[1];", 0 => Returned(word(20));
        nested_parent_replaced: "uint[][] a=[[7,8]];uint x=a[0][1];a[0]=[9];halt x+a[0][1];", 0 => Reverted(vec![]);
        nested_sibling_is_independent: "uint[][] a=[[7,8],[9]];uint x=a[0][1];halt x+a[1][1];", 0 => Reverted(vec![]);
        array_slice_units: "uint[3] a=[5,7,9];uint[] b=slice(a,1,2);halt b[0]*10+b[1];", 0 => Returned(word(79));
        empty_copy_is_not_indexable: "uint[] a=[9];uint[] b=slice(a,1,0);halt b[0];", 0 => Reverted(vec![]);
        huge_literal_index: "uint[2] a=[2,4];halt a[1<<200];", 0 => Reverted(vec![]);
        overflowing_start: "halt slice('abc',~callvalue(),1);", 0 => Reverted(vec![]);
        overflowing_count: "halt slice('abc',2,~callvalue());", 0 => Reverted(vec![]);
        wrapped_index: "uint[] a=[7];halt a[callvalue()-1];", 0 => Reverted(vec![]);
        offset_zero_fill: "halt extcodecopy(self(),1<<200,3);", 0 => Returned(bytes(&[0;3]));
        code_copy_count_not_truncated: "halt extcodecopy(self(),0,1<<32);", 0 => Reverted(vec![]);
    }

    guarded! {
        same_index_read_twice: "uint[] a=[3,9];uint i=callvalue();halt a[i]+a[i];", 1 => word(18), 2;
        write_then_read: "uint[2] a=[3,9];uint i=callvalue();a[i]=14;halt a[i];", 0 => word(14), 2;
        read_then_write: "uint[] a=[1,2];uint i=callvalue();uint x=a[i];a[i]=x+4;halt a[i];", 1 => word(6), 2;
        changed_index: "uint[] a=[3,9];uint i=callvalue();uint x=a[i];i=i+1;halt x+a[i];", 0 => word(12), 1;
        different_array: "uint[] a=[3,9];uint[] b=[7];uint i=callvalue();halt a[i]+b[i];", 0 => word(10), 1;
        shorter_after_assignment: "uint[] a=[4,5];uint i=callvalue();uint x=a[i];a=[8];halt x+a[i];", 0 => word(12), 1;
        shorter_after_pop: "uint[] a=[3,9];uint i=callvalue();uint x=a[i];pop(a);halt x+a[i];", 0 => word(6), 1;
        branch_local_shrink: "uint[] a=[4,7];uint x=a[1];if(callvalue()==0){pop(a);}halt x+a[1];", 1 => word(14), 0;
        branch_local_growth: "uint[] a=[4];if(callvalue()==0){push(a,7);}halt a[1];", 0 => word(7), 1;
        branch_local_pop: "uint[] a=[4];if(callvalue()==0){pop(a);}pop(a);halt len(a);", 1 => word(0), 0;
        same_index_new_inner_length: "uint[][] a=[[1,2]];uint i=callvalue();uint x=a[0][i];pop(a[0]);halt x+a[0][i];", 0 => word(2), 1;
        mutation_in_struct: "struct S {uint[] a;}S s=S([2,4]);uint i=callvalue();uint x=s.a[i];pop(s.a);halt x+s.a[i];", 0 => word(4), 1;
        length_is_not_valid_index: "uint[] a=[2,4];uint i=callvalue();if(i>len(a)){revert 'outside';}halt a[i];", 1 => word(4), 2;
        short_circuit_does_not_prove_later_access: "uint[] a=[7];uint i=callvalue();bool b=i==1 || a[i]>0;halt a[i]+uint(b);", 0 => word(8), 1;
        loop_index_reentry: "uint[] a=[2,3];uint i=0;uint x=0;while{if(i==callvalue()){break;}x=x+a[i];i=i+1;}halt x;", 2 => word(5), 3;
        loop_pop_reentry: "uint[] a=[2,3];uint i=0;while{if(i==callvalue()){break;}pop(a);i=i+1;}halt len(a);", 2 => word(0), 3;
        continue_after_shrink: "uint[] a=[2,3];uint i=0;while{if(i==callvalue()){break;}uint x=a[1];pop(a);i=i+1;continue;}halt i;", 1 => word(1), 2;
        slice_start_change: "bytes b='abc';uint i=callvalue();bytes x=slice(b,i,1);halt concat(x,slice(b,i+1,1));", 1 => bytes(b"bc"), 2;
        slice_count_change: "bytes b='abc';uint n=callvalue();bytes x=slice(b,1,n);halt concat(x,slice(b,1,n+1));", 1 => bytes(b"bbc"), 2;
        slice_source_change: "bytes b='abc';uint i=callvalue();bytes x=slice(b,i,1);b='x';halt concat(x,slice(b,i,1));", 0 => bytes(b"ax"), 1;
        partial_slice_proof: "bytes b='abc';uint i=callvalue();if(i>len(b)){revert 'outside';}halt slice(b,i,2);", 1 => bytes(b"bc"), 2;
        array_overflow_before_scaling: "uint[] a=[7];uint[] b=slice(a,0,callvalue());halt len(b);", 1 => word(1), 1u128<<32;
    }

    #[test]
    fn explicit_bound_keeps_custom_error_and_only_proves_strict_interior() {
        run("uint[] a=[5,9];uint i=callvalue();if(i>=len(a)){revert 'index';}a[i]=a[i]+1;halt a[i];",
            &[(0,Returned(word(6))),(1,Returned(word(10))),(2,Reverted(bytes(b"index"))),(u128::MAX,Reverted(bytes(b"index")))]);
        run("uint[] a=[5,9];uint i=callvalue();if(i>len(a)){revert 'index';}halt a[i];",
            &[(1,Returned(word(9))),(2,Reverted(vec![])),(3,Reverted(bytes(b"index")))]);
    }

    #[test]
    fn wrapped_end_comparison_cannot_prove_slice_safety() {
        run("uint n=callvalue()-1;if(n+2>3){revert 'range';}halt slice('abc',2,n);",
            &[(0,Reverted(vec![])),(1,Returned(bytes(b""))),(2,Returned(bytes(b"c"))),(3,Reverted(bytes(b"range")))]);
    }
}

mod abi {
    use super::*;
    use ethabi::{Token,encode};

    fn padded(data: &[u8]) -> Vec<u8> {
        let mut out = data.to_vec();
        out.resize(32,0);
        out
    }

    cases! {
        unsigned_limit: "halt (uint8).encode(255);", 0 => Returned(bytes(&word(255)));
        unsigned_one_past: "halt (uint8).encode(256);", 0 => Reverted(vec![]);
        signed_max: "halt (int8).encode(sint(127));", 0 => Returned(bytes(&word(127)));
        signed_min: "halt (int8).encode(-128);", 0 => Returned(bytes(&[vec![255;31],vec![128]].concat()));
        signed_one_past: "halt (int8).encode(sint(128));", 0 => Reverted(vec![]);
        signed_below_min: "halt (int8).encode(-129);", 0 => Reverted(vec![]);
        unsigned_high_bits: "halt (uint248).encode(1<<248);", 0 => Reverted(vec![]);
        signed_positive_high_bits: "halt (int248).encode(sint(1<<247));", 0 => Reverted(vec![]);
        maximum_word: "halt (uint256).encode(~callvalue());", 0 => Returned(bytes(&[255;32]));
        typed_slots: "halt (bool,address).encode(callvalue()!=0,caller());", 1 =>
            Returned(bytes(&encode(&[Token::Bool(true),Token::Address(runtime::USER.into())])));
        fixed_bytes_exact: "halt (bytes3).encode('abc');", 0 => Returned(bytes(&padded(b"abc")));
        fixed_bytes_wrong: "halt (bytes2).encode('abc');", 0 => Reverted(vec![]);
        bytes_from_address: "halt (bytes20).encode(bytes(caller()));", 0 => Returned(bytes(&padded(&runtime::USER)));
        bytes_from_boolean: "halt (bytes1).encode(bytes(callvalue()==2));", 2 => Returned(bytes(&padded(&[1])));
        masked_negative_bits: "halt (uint8).encode((~callvalue())&255);", 2 => Returned(bytes(&word(253)));
        unsigned_wrap_not_safe: "halt (uint8).encode((callvalue()&255)-1);", 0 => Reverted(vec![]);
        decoded_signed_cannot_widen_as_unsigned: "sint n=(int8).decode(bytes(-1));halt (uint8).encode(uint(n));", 0 => Reverted(vec![]);
        wider_decoded_value_requires_narrowing: "uint x=(uint16).decode(bytes(uint(256)));halt (uint8).encode(x);", 0 => Reverted(vec![]);
        address_word_must_be_canonical: "address a=(address).decode(bytes(~callvalue()));halt a;", 0 => Reverted(vec![]);
        boolean_word_must_be_canonical: "bool b=(bool).decode(bytes(uint(2)));halt b;", 0 => Reverted(vec![]);
        same_width_different_schema: "bytes b=(uint256).encode(2);bool x=(bool).decode(b);halt x;", 0 => Reverted(vec![]);
        dynamic_encoding_not_a_word: "bytes b=(bytes).encode('x');halt uint(b);", 0 => Reverted(vec![]);
        fixed_encoding_is_a_word: "halt uint((uint8).encode(callvalue()));", 7 => Returned(word(7));
        corrupt_sign_extension: "sint x=(int8).decode(bytes(uint(255)));halt x;", 0 => Reverted(vec![]);
        decode_then_reencode: "uint n=(uint8).decode(bytes(callvalue()));halt (uint16).encode(n);", 255 => Returned(bytes(&word(255)));
        abi_array_must_check_every_element: "uint[] xs=[3,4,256];halt (uint8[]).encode(xs);", 0 => Reverted(vec![]);
        tuple_field_not_interchangeable: "struct S {uint a;uint b;}S s=S(1,256);halt ((uint8,uint8)).encode(s);", 0 => Reverted(vec![]);
    }

    guarded! {
        abi_uint_after_increment: "uint n=callvalue();bytes a=(uint8).encode(n);n=n+1;halt (uint8).encode(n);", 254 => bytes(&word(255)), 255;
        abi_uint_after_merge: "uint n=7;if(callvalue()>0){n=256;}halt (uint8).encode(n);", 0 => bytes(&word(7)), 1;
        abi_signed_after_guard: "sint n=sint(callvalue());if(n<0){revert 'negative';}halt (int8).encode(n);", 127 => bytes(&word(127)), 128;
        abi_unsigned_to_signed: "uint n=callvalue();bytes a=(uint8).encode(n);halt (int8).encode(sint(n));", 127 => bytes(&word(127)), 128;
        abi_unequal_widths: "uint n=callvalue();bytes a=(uint16).encode(n);halt (uint8).encode(n);", 255 => bytes(&word(255)), 256;
        abi_bytes_reassigned: "bytes b='abc';bytes a=(bytes3).encode(b);b=slice(b,0,callvalue());halt (bytes3).encode(b);", 3 => bytes(&padded(b"abc")), 2;
        decode_same_length_new_contents: "bytes b=bytes(uint(1));bool x=(bool).decode(b);b=bytes(callvalue());bool y=(bool).decode(b);halt x&&y;", 1 => vec![1], 2;
        decode_different_slots: "bytes b=bytes(callvalue());uint x=(uint256).decode(b);uint y=(uint8).decode(b);halt x+y;", 255 => word(510), 256;
        decode_unused_field_still_checked: "(uint n,bool flag)=(uint256,bool).decode(concat(bytes(uint(7)),bytes(callvalue())));halt n;", 0 => word(7), 2;
        array_mutated_after_validation: "uint[] a=[1,2];bytes old=(uint8[]).encode(a);a[1]=callvalue();bytes next=(uint8[]).encode(a);halt len(next);", 255 => word(128), 256;
        array_grown_after_validation: "uint[] a=[1];bytes old=(uint8[]).encode(a);push(a,callvalue());bytes next=(uint8[]).encode(a);halt len(next);", 255 => word(128), 256;
        revalidated_function_parameter: "fn narrow(uint x)->bytes{return (uint8).encode(x);}bytes b=narrow(1);halt narrow(callvalue());", 255 => bytes(&word(255)), 256;
    }

    #[test]
    fn all_integer_slot_boundaries_follow_full_word_semantics() {
        for bits in (8..=248).step_by(8) {
            let unsigned = format!("halt (uint{bits}).encode((uint(1)<<{bits})-callvalue());");
            let mut max = vec![0;32];
            max[32-bits/8..].fill(255);
            run(&unsigned,&[(1,Returned(bytes(&max))),(0,Reverted(vec![]))]);
            let magnitude = format!("sint(uint(1)<<{})",bits-1);
            let mut top = max;
            top[32-bits/8] = 127;
            let bottom: Vec<u8> = top.iter().map(|v| !v).collect();
            run(&format!("halt (int{bits}).encode({magnitude}-sint(callvalue()));"),
                &[(1,Returned(bytes(&top))),(0,Reverted(vec![]))]);
            run(&format!("halt (int{bits}).encode(-{magnitude}-sint(callvalue()));"),
                &[(0,Returned(bytes(&bottom))),(1,Reverted(vec![]))]);
        }
    }

    #[test]
    fn all_fixed_byte_slots_require_exact_length_and_right_padding() {
        let payload: Vec<u8> = (1..=33).collect();
        for width in 1..=32 {
            let src = format!("bytes b=slice({},0,callvalue());halt (bytes{width}).encode(b);",literal(&payload));
            let n = width as u128;
            run(&src,&[(n,Returned(bytes(&padded(&payload[..width])))),(n-1,Reverted(vec![])),(n+1,Reverted(vec![]))]);
        }
    }

    #[test]
    fn prior_valid_decode_does_not_authorize_different_dynamic_data() {
        let valid = encode(&[Token::Bytes(vec![1]),Token::Bytes(vec![2])]);
        let mut alias = valid.clone();
        alias[32..64].copy_from_slice(&word(64));
        let mut gap = valid.clone();
        gap[32..64].copy_from_slice(&word(160));
        let mut unaligned = valid.clone();
        unaligned[..32].copy_from_slice(&word(65));
        let mut padding = valid.clone();
        *padding.last_mut().unwrap() = 3;
        let mut huge = valid.clone();
        huge[64..96].fill(255);
        let mut trailing = valid.clone();
        trailing.extend(word(0));
        for bad in [alias,gap,unaligned,padding,huge,trailing,valid[..valid.len()-1].to_vec()] {
            let src = format!("bytes b={};(bytes a,bytes x)=(bytes,bytes).decode(b);
            if(callvalue()>0){{b={};}}(bytes c,bytes y)=(bytes,bytes).decode(b);halt concat(a,y);",
                literal(&valid),literal(&bad));
            run(&src,&[(0,Returned(bytes(&[1,2]))),(1,Reverted(vec![]))]);
        }
    }

    #[test]
    fn prior_selector_check_is_bound_to_the_error_signature() {
        let abi = r#"[{"type":"error","name":"First","inputs":[{"name":"x","type":"uint256"}]},
        {"type":"error","name":"Second","inputs":[{"name":"x","type":"uint256"}]}]"#;
        for (name,outcome) in [("First",Returned(word(14))),("Second",Reverted(vec![]))] {
            let src = format!("import e from 'e.json';bytes b=e.First(uint256).encode(7);
            uint x=e.First(uint256).decode(b);uint y=e.{name}(uint256).decode(b);halt x+y;");
            assert_eq!(execute(&linked(&src,&[("e.json",abi)]),0),outcome);
        }
    }
}

mod effects {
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
}

mod properties {
    use super::*;
    use proptest::prelude::*;
    use ethabi::{Token,encode,Uint};

    fn expected_word(value: Option<u128>) -> Outcome {
        value.map_or_else(|| Reverted(vec![]),|n| Returned(word(n)))
    }

    fn blob() -> impl Strategy<Value=Vec<u8>> {
        prop_oneof![
            prop::collection::vec(any::<u8>(),0..75),
            prop::sample::select(vec![0usize,1,2,19,20,21,31,32,33,63,64,65])
                .prop_flat_map(|n| prop::collection::vec(any::<u8>(),n)),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 40, failure_persistence: None, ..Default::default() })]

        #[test]
        fn repeated_nonzero_checks_follow_the_current_version(
            seed in 0u128..8, edits in prop::collection::vec((0u8..4,0u128..8),1..10)
        ) {
            let mut src = String::from("uint d=callvalue();uint acc=0;");
            let mut d = seed;
            let mut total = Some(0u128);
            for (op,k) in edits {
                match op {
                    0 => { src.push_str(&format!("d={k};")); d=k; }
                    1 => { src.push_str(&format!("if(callvalue()<{k}){{d=0;}}")); if seed<k { d=0; } }
                    2 => { src.push_str("d=d+1;"); d+=1; }
                    _ => (),
                }
                src.push_str("acc=acc+100/d+17%d;");
                total=total.and_then(|x| (d!=0).then(|| x+100/d+17%d));
            }
            src.push_str("halt acc;");
            run(&src,&[(seed,expected_word(total))]);
        }

        #[test]
        fn short_circuit_paths_keep_required_divisor_checks(
            n in 0u128..12, threshold in 0u128..12, and in any::<bool>()
        ) {
            let op = if and {"&&"} else {"||"};
            let src = format!("uint d=callvalue();halt d<{threshold} {op} 60/d>3;");
            let left = n<threshold;
            let outcome = if left!=and { Returned(vec![left as u8]) }
                else if n==0 { Reverted(vec![]) } else { Returned(vec![(60/n>3) as u8]) };
            run(&src,&[(n,outcome)]);
        }

        #[test]
        fn full_width_divisor_uses_every_bit(bit in 0usize..256, clear in any::<bool>()) {
            let value = Uint::one()<<bit;
            let raw = encode(&[Token::Uint(value)]);
            let src = format!("uint d=uint({});uint q=d/d;if(callvalue()>0){{d=d-d;}}halt q+9%d;",literal(&raw));
            let expected = if clear {Reverted(vec![])} else {
                Returned(encode(&[Token::Uint(Uint::one()+Uint::from(9u8)%value)]))
            };
            run(&src,&[(clear as u128,expected)]);
        }

        #[test]
        fn index_and_array_versions_follow_mutations(
            seed in 0usize..5, ops in prop::collection::vec((0u8..6,0usize..5),1..12)
        ) {
            let mut src = String::from("uint[] a=[5,7,11];uint i=callvalue();uint sum=0;");
            let mut a = vec![5u128,7,11];
            let mut i = seed;
            let mut sum = Some(0u128);
            for (op,k) in ops {
                match op {
                    0 => { src.push_str(&format!("push(a,{k});")); a.push(k as u128); }
                    1 => { src.push_str("pop(a);"); if a.pop().is_none() { sum=None; } }
                    2 => { src.push_str(&format!("i={k};")); i=k; }
                    3 => { src.push_str("a=[13,17];"); a=vec![13,17]; }
                    4 => {
                        src.push_str(&format!("a[i]={k};"));
                        if let Some(slot)=a.get_mut(i) { *slot=k as u128; } else { sum=None; }
                    }
                    _ => (),
                }
                src.push_str("sum=sum+a[i];");
                sum=sum.and_then(|s| a.get(i).map(|v| s+v));
            }
            src.push_str("halt sum;");
            run(&src,&[(seed as u128,expected_word(sum))]);
        }

        #[test]
        fn shrinking_loop_rechecks_bounds(n in 0usize..9, index in 0usize..6) {
            let src = format!("uint[] a=[1,2,3,4,5];uint i=0;uint sum=0;
            while{{if(i==callvalue()){{break;}}sum=sum+a[{index}];pop(a);i=i+1;}}halt sum;");
            let valid = n==0 || index+n<=5;
            run(&src,&[(n as u128,expected_word(valid.then_some((n*(index+1)) as u128)))]);
        }

        #[test]
        fn repeated_slices_respect_both_arguments(data in blob(), start in 0usize..50, n in 0usize..40, extra in 0usize..5) {
            let src = format!("bytes b={};uint i=callvalue();bytes x=slice(b,i,{n});halt concat(x,slice(b,i,{n}+{extra}));",literal(&data));
            let expected = if start+n+extra<=data.len() {
                Returned(bytes(&[&data[start..start+n],&data[start..start+n+extra]].concat()))
            } else { Reverted(vec![]) };
            run(&src,&[(start as u128,expected)]);
        }

        #[test]
        fn additions_wrapping_to_small_values_never_prove_bounds(k in 1u128..32, overshoot in 0u128..8) {
            let src = format!("uint n=0-callvalue();uint i={};if(n+i>40){{revert 'sum';}}halt slice(bytes(uint(1)),i,n);",k+overshoot);
            run(&src,&[(k,Reverted(vec![]))]);
        }

        #[test]
        fn bytes_cast_width_is_exact(data in blob(), kind in 0u8..4) {
            let (ty,width) = match kind {0=>("uint",32),1=>("sint",32),2=>("address",20),_=>("bool",1)};
            let src = format!("bytes b={};halt {ty}(b);",literal(&data));
            let expected = if data.len()!=width { Reverted(vec![]) }
                else if kind==3 { Returned(vec![(data[0]!=0) as u8]) } else { Returned(data) };
            run(&src,&[(0,expected)]);
        }

        #[test]
        fn equal_width_join_preserves_selected_bytes(a in any::<u128>(), b in any::<u128>()) {
            let src = format!("bytes x=bytes(uint({a}));if(callvalue()!=0){{x=bytes(uint({b}));}}halt uint(x);");
            run(&src,&[(0,Returned(word(a))),(1,Returned(word(b)))]);
        }

        #[test]
        fn repeated_abi_unsigned_narrowing_is_width_specific(
            large in 2usize..17, small in 1usize..16, n in any::<u128>()
        ) {
            let src = format!("uint x=callvalue();bytes a=(uint{}).encode(x);bytes b=(uint{}).encode(x);halt concat(a,b);",large*8,small*8);
            let bits = large.min(small)*8;
            for value in [n,(1u128<<bits)-1,1u128<<bits] {
                let expected = if value < 1u128<<bits { Returned(bytes(&[word(value),word(value)].concat())) }
                    else { Reverted(vec![]) };
                run(&src,&[(value,expected)]);
            }
        }

        #[test]
        fn array_abi_validation_matches_each_element(values in prop::collection::vec(0u128..280,1..10)) {
            let items = values.iter().map(u128::to_string).collect::<Vec<_>>().join(",");
            let src = format!("uint[] xs=[{items}];halt (uint8[]).encode(xs);");
            let expected = if values.iter().all(|n| *n<256) {
                let array = Token::Array(values.into_iter().map(|n|Token::Uint(n.into())).collect());
                Returned(bytes(&encode(&[array])))
            } else { Reverted(vec![]) };
            run(&src,&[(0,expected)]);
        }

        #[test]
        fn dynamic_decode_still_rejects_padding_after_valid_decode(
            data in prop::collection::vec(any::<u8>(),1..32), dirty in 1u8..=255
        ) {
            let canonical = encode(&[Token::Bytes(data.clone())]);
            let mut bad = canonical.clone();
            *bad.last_mut().unwrap()=dirty;
            let src = format!("bytes b={};bytes x=(bytes).decode(b);if(callvalue()!=0){{b={};}}
            bytes y=(bytes).decode(b);halt concat(x,y);",literal(&canonical),literal(&bad));
            run(&src,&[(0,Returned(bytes(&[data.clone(),data].concat()))),(1,Reverted(vec![]))]);
        }

        #[test]
        fn repeated_effectful_divisors_do_not_share_results(n in 1u128..9, stop in 0u128..11) {
            let mut body = String::from("uint sum=0;");
            for _ in 0..n { body.push_str("sum=sum+100/(tick()^callvalue());"); }
            body.push_str("halt sum*100+tick();");
            let expected = if (1..=n).contains(&stop) { Reverted(vec![]) } else {
                Returned(word((1..=n).map(|i|100/(i^stop)).sum::<u128>()*100+n+1))
            };
            run(&counter(&body),&[(stop,expected)]);
        }
    }
}

mod performance {
    use super::*;
    use ethabi::{Token, encode};
    use revm::primitives::hex;
    use sha3::{Digest, Keccak256};
    use proptest::prelude::*;
    use revm::primitives::Address;
    use serde_json::{Value, json};
    use std::{collections::BTreeMap, sync::OnceLock};

    mod engine {
        include!("../benches/performance/engine.rs");
    }

    mod hand {
        include!("../benches/performance/hand.rs");
    }

    mod workloads {
        include!("../benches/performance/workloads.rs");
    }

    use engine::Env;
    use workloads::Case;

    const FUNDS: u128 = 100_001;
    const RESERVE_IN: u128 = 1_000_000;
    const RESERVE_OUT: u128 = 2_000_000;

    fn num(n: u128) -> Token {
        Token::Uint(n.into())
    }

    fn address(a: Address) -> Token {
        Token::Address(ethabi::Address::from_slice(a.as_slice()))
    }

    fn selector(signature: &str) -> Vec<u8> {
        Keccak256::digest(signature.as_bytes())[..4].to_vec()
    }

    fn abi(signature: &str, args: &[Token]) -> Vec<u8> {
        [selector(signature),encode(args)].concat()
    }

    struct Fixture {
        env: Env,
        imports: BTreeMap<String,String>,
        cases: BTreeMap<String,Case>,
    }

    fn fixture() -> &'static Fixture {
        static FIXTURE: OnceLock<Fixture> = OnceLock::new();
        FIXTURE.get_or_init(|| {
            let (env, imports) = Env::fixture();
            let cases = workloads::all(&env).into_iter().map(|c| (c.name.clone(),c)).collect();
            Fixture {env,imports,cases}
        })
    }

    const FIELDS: [&str;6] = ["transaction gas","execution gas","program bytes","calldata gas","EVM steps","peak frame bytes"];

    #[derive(Clone,Copy,Debug)]
    struct Cost([u64;6]);

    impl Cost {
        fn read(metrics: &Value) -> Self {
            Self([&metrics["tx_gas"],&metrics["execution_gas"],&metrics["program"]["bytes"],
                &metrics["calldata_gas"],&metrics["steps"],&metrics["peak_frame_bytes"]]
                .map(|v| v.as_u64().expect("benchmark metric")))
        }

        fn excess(self, limit: Self) -> Vec<String> {
            FIELDS.iter().zip(self.0).zip(limit.0).filter_map(|((field,value),cap)| {
                (value>cap).then(|| format!("{field} {value} exceeds {cap}"))
            }).collect()
        }
    }

    fn measure(source: &str, value: u128, expected: &[u8]) -> (Cost,engine::Effects) {
        let case = Case {
            name:source.into(),source:source.into(),value,expected:expected.to_vec(),
            native:vec![],hand:vec![],revert:false,calls:0,
        };
        let code = compile(source);
        let (metrics,effects) = fixture().env.measure(&case,"Mul",Some(&code));
        (Cost::read(&metrics),effects)
    }

    fn compare(control: &str, proven: &str, input: u128, expected: Vec<u8>, delta: [i64;6]) {
        let (baseline,reference) = measure(control,input,&expected);
        let (actual,effects) = measure(proven,input,&expected);
        assert_eq!(effects,reference,"effects changed for {proven}");
        let limit = Cost(std::array::from_fn(|i| baseline.0[i].saturating_add_signed(delta[i])));
        let issues = actual.excess(limit);
        assert!(issues.is_empty(),"{}\ncontrol {baseline:?}: {control}\ncandidate {actual:?}: {proven}",issues.join(", "));
    }

    const ONE_CHECK: [i64;6] = [-3000,-2400,-48,-224,-600,64];
    const NEAR_UNCHECKED: [i64;6] = [900,700,16,192,220,64];

    fn savings(template: &str, unknown: &str, proven: &str, value: u128, expected: Vec<u8>) {
        assert!(template.contains('$'));
        compare(&template.replace('$',unknown),&template.replace('$',proven),value,expected,ONE_CHECK);
    }

    macro_rules! cheaper {
        ($($name:ident: $template:literal, $unknown:literal, $proven:literal, $input:expr => $expected:expr;)+) => {$(
            #[test]
            fn $name() {
                savings($template,$unknown,$proven,$input,$expected);
            }
        )+};
    }

    cheaper! {
        fixed_read: "uint[3] a=[7,11,13];halt a[$];", "callvalue()", "1", 1 => word(11);
        folded_fixed_read: "uint[3] a=[7,11,13];halt a[$];", "callvalue()", "1+1", 2 => word(13);
        fixed_write: "uint[3] a=[7,11,13];a[$]=21;halt a[1];", "callvalue()", "1", 1 => word(21);
        literal_dynamic_array: "uint[] a=[7,11,13];halt a[$];", "callvalue()", "0", 0 => word(7);
        local_constant_index: "uint[] a=[7,11,13];uint i=$;halt a[i];", "callvalue()", "2", 2 => word(13);
        fixed_parameter: "fn at(uint[2] xs)->uint{return xs[$];}uint[2] a=[17,19];halt at(a);", "callvalue()", "1", 1 => word(19);
        known_after_push: "uint[] a=uint[]();push(a,77);halt a[$];", "callvalue()", "0", 0 => word(77);
        slice_text: "halt slice('abcd',$,2);", "callvalue()", "1", 1 => bytes(b"bc");
        slice_at_end: "halt slice('abcd',$,0);", "callvalue()", "4", 4 => bytes(b"");
        slice_fixed_array: "uint[3] a=[7,11,13];uint[] b=slice(a,$,2);halt b[0];", "callvalue()", "1", 1 => word(11);
        slice_known_word: "halt slice(bytes(callvalue()),1,$);", "callvalue()", "31", 31 => bytes(&word(31)[1..]);
        explicit_bound: "uint[] a=[7,11,13];uint i=callvalue();if(i$len(a)){revert;}halt a[i];", ">", ">=", 1 => word(11);
        repeated_index: "uint[] a=[7,11,13];uint i=callvalue();uint j=gasprice();halt a[i]+a[$]+j;", "j", "i", 0 => word(14);
        read_proves_write: "uint[] a=[7,11,13];uint i=callvalue();uint j=gasprice();uint v=a[i];a[$]=v+1;halt a[0]+j;", "j", "i", 0 => word(8);
        checked_slice_twice: "uint i=callvalue();uint j=gasprice();bytes b='abcd';bytes x=slice(b,i,2);halt concat(concat(x,slice(b,$,2)),bytes(j));",
            "j", "i", 0 => bytes(&[b"abab".to_vec(),word(0)].concat());
        checked_cast_twice: "bytes a=slice(bytes(uint(7)),0,callvalue());bytes b=slice(bytes(uint(7)),0,callvalue()+gasprice());uint x=uint(a);halt x+uint($)+len(b);",
            "b", "a", 32 => word(46);
        explicit_cast_width: "bytes b=slice(concat(bytes(uint(42)),'x'),0,callvalue());if(len(b)$){halt uint(b);}revert;",
            ">31", "==32", 32 => word(42);
        explicit_salt_width: "bytes s=slice(concat(bytes(uint(1)),'x'),0,callvalue());if(len(s)$){(bool ok,address a)=create2(s,0,0x60015ff3);halt ok;}revert;",
            ">31", "==32", 32 => vec![1];
        fixed_bytes_slot: "bytes b=slice('abcd',0,callvalue());if(len(b)$){halt (bytes2).encode(b);}revert;",
            ">1", "==2", 2 => bytes(&[b"ab".to_vec(),vec![0;30]].concat());
        unsigned_guard: "uint x=callvalue();if(x<$){halt (uint8).encode(x);}revert;", "257", "256", 255 => bytes(&word(255));
        repeated_narrowing: "uint a=callvalue();uint b=gasprice();bytes first=(uint8).encode(a);halt concat(first,(uint8,uint256).encode($,b));",
            "b", "a", 0 => bytes(&[0;96]);
    }

    macro_rules! comparable {
        ($($name:ident: $template:literal, $control:literal, $proven:literal, $input:expr => $expected:expr;)+) => {$(
            #[test]
            fn $name() {
                compare(&$template.replace('$',$control),&$template.replace('$',$proven),$input,$expected,NEAR_UNCHECKED);
            }
        )+};
    }

    comparable! {
        divisor_nonzero_after_exit: "uint d=callvalue();if(d==0){revert 'zero';}halt 90$d;", "*", "/", 1 => word(90);
        divisor_in_true_arm: "uint d=callvalue();if(d!=0){halt 90$d;}halt 0;", "*", "/", 1 => word(90);
        divisor_in_false_arm: "uint d=callvalue();if(d==0){halt 0;}else{halt 90$d;}", "*", "/", 1 => word(90);
        divisor_in_conjunction: "uint d=callvalue();halt d!=0 && 90$d>1;", "*", "/", 1 => vec![1];
        divisor_in_disjunction: "uint d=callvalue();halt d==0 || 90$d>1;", "*", "/", 1 => vec![1];
        divisor_after_first_division: "uint d=callvalue();uint x=12/d;halt x+90$d;", "*", "/", 1 => word(102);
        divisor_after_remainder: "uint d=callvalue();uint x=12%d;halt x+90$d;", "*", "/", 1 => word(90);
        signed_nonzero: "sint d=sint(callvalue());if(d==0){revert;}halt sint(9)$d;", "*", "/", 1 => word(9);
        signed_remainder: "sint d=sint(callvalue());if(d==0){revert;}halt sint(0)$d;", "*", "%", 1 => word(0);
        nonzero_bit_mask: "uint d=callvalue()|1;halt 9$d;", "*", "/", 0 => word(9);
        unsigned_literal: "halt ($).encode(255);", "uint256", "uint8", 3 => bytes(&word(255));
        signed_literal: "halt ($).encode(-128);", "int256", "int8", 0 => bytes(&[vec![255;31],vec![128]].concat());
        unsigned_bit_mask: "halt ($).encode(callvalue()&255);", "uint256", "uint8", 511 => bytes(&word(255));
        bounded_remainder: "halt ($).encode(callvalue()%256);", "uint256", "uint8", 300 => bytes(&word(44));
        bool_range: "uint n=uint(callvalue()>0);halt ($).encode(n);", "uint256", "uint8", 1 => bytes(&word(1));
        uint_widened_from_decode: "uint x=(uint8).decode(bytes(callvalue()));halt ($).encode(x);", "uint256", "uint16", 255 => bytes(&word(255));
        fixed_array_literals: "uint[3] a=[1,2,3];halt ($[3]).encode(a);", "uint256", "uint8", 0 => bytes(&[word(1),word(2),word(3)].concat());
        repeated_typed_values: "uint x=callvalue()&255;halt ($,$,$).encode(x,x,x);", "uint256", "uint8", 42 => bytes(&[word(42),word(42),word(42)].concat());
    }

    #[test]
    fn typed_address_and_boolean_need_no_encoding_range_checks() {
        let expected = bytes(&encode(&[address(Address::from(runtime::USER)),Token::Bool(true)]));
        compare("address a=caller();bool b=callvalue()>0;halt (uint256,uint256).encode(uint(a),uint(b));",
            "address a=caller();bool b=callvalue()>0;halt (address,bool).encode(a,b);",1,expected,NEAR_UNCHECKED);
    }

    #[test]
    fn invariant_guard_cost_does_not_grow_per_iteration() {
        let template = "uint d=callvalue();if(d==0){revert;}uint s=0;uint i=0;
        while{if(i==N){break;}s=s+90$d;i=i+1;}halt s;";
        let sample = |op:&str,n:u128| {
            measure(&template.replace('$',op).replace('N',&n.to_string()),1,&word(90*n)).0
        };
        let slope = |op:&str| {
            let a = sample(op,1);
            let b = sample(op,25);
            [1,4].map(|i| b.0[i].saturating_sub(a.0[i]))
        };
        let [gas,steps] = slope("/");
        let [base_gas,base_steps] = slope("*");
        assert!(gas<=base_gas+24*200,"extra execution gas over 24 iterations: {}",gas.saturating_sub(base_gas));
        assert!(steps<=base_steps+24*64,"extra EVM steps over 24 iterations: {}",steps.saturating_sub(base_steps));
    }

    #[test]
    fn checked_transfer_rolls_back_if_a_later_value_fails() {
        let f = fixture();
        let src = format!("address asset={:#x};uint n=callvalue();bytes first=(uint8).encode(n);
        (bool ok,bytes reply)=call(asset,0,concat(0xa9059cbb,(address,uint256).encode(caller(),n)));
        if(!ok){{revert 'transfer';}}n=n+1;halt (uint8).encode(n);",f.env.asset);
        let code = compile(&src);
        for (value,expected,revert) in [(254,bytes(&word(255)),false),(255,vec![],true)] {
            let case = Case {name:"transfer then narrow".into(),source:src.clone(),value,expected,revert,
                native:vec![],hand:vec![],calls:1};
            let (metrics,_) = f.env.measure(&case,"Mul",Some(&code));
            assert_eq!(metrics["logs"].as_u64(),Some(if revert {0} else {1}));
            if !revert { assert!(metrics["storage_changes"].as_u64().unwrap()>0); }
        }
    }

    #[test]
    fn benchmark_effects_and_regression_limits() {
        use mulc::{lexer::lex,parser::parse,sema::analyze,codegen::generate_typed};
        let f = fixture();
        let mut failures = vec![];
        let mut count = 0;
        for row in include_str!("fixtures/benchmark_baseline.txt").lines().skip(1) {
            let mut columns = row.split_ascii_whitespace();
            let name = columns.next().unwrap();
            let baseline = Cost(std::array::from_fn(|_| columns.next().unwrap().parse().unwrap()));
            let case = &f.cases[name];
            let ast = parse(&lex(&case.source).unwrap(),case.source.len()).unwrap();
            let typed = analyze(&ast,"main.mul",&f.imports).unwrap_or_else(|e| panic!("{name}: {e}"));
            let code = generate_typed(&typed).unwrap();
            let (_,native) = f.env.measure(case,"Solidity",None);
            let (manual,reference) = f.env.measure(case,"handwritten",Some(&case.hand));
            let (actual,effects) = f.env.measure(case,"Mul",Some(&code));
            assert_eq!(effects,reference,"{name}: V1 effects");
            assert_eq!(effects,native,"{name}: Solidity effects");
            let mut limit = Cost(baseline.0.map(|n| n+n.div_ceil(100)));
            if matches!(name,"divide"|"divide_zero"|"identity"|"affine") {
                let hand = Cost::read(&manual);
                let slack = [1800,1400,32,384,450,96];
                limit = Cost(std::array::from_fn(|i|hand.0[i]+slack[i]));
            }
            let errors = Cost::read(&actual).excess(limit);
            if !errors.is_empty() { failures.push(format!("{name}: {}",errors.join(", "))); }
            count+=1;
        }
        assert_eq!(count,88);
        assert_eq!(f.cases.len(),count);
        assert!(failures.is_empty(),"{}",failures.join("\n"));
    }

    #[test]
    fn known_width_cast_costs_less_than_untrusted_payload() {
        for (source,width,value) in [
            ("uint(b)",32,word(1)),
            ("sint(b)",32,word(1)),
            ("address(b)",20,runtime::USER.to_vec()),
            ("bool(b)",1,vec![1]),
        ] {
            let payload = literal(&[value.clone(),vec![3]].concat());
            let template = format!("bytes b=slice({payload},0,callvalue());if(len(b)$){{halt {source};}}revert;");
            savings(&template,&format!(">{}",width-1),&format!("=={width}"),width,value);
        }
    }

    #[test]
    fn checked_path_after_mutation_requires_fresh_validation() {
        let src = "uint[] a=[7,11];uint i=callvalue();uint x=a[i];pop(a);halt x+a[i];";
        let code = compile(src);
        for (value,expected,revert) in [(0,word(14),false),(1,vec![],true),(2,vec![],true)] {
            let case = Case {name:"pop then access".into(),source:src.into(),value,expected,revert,
                native:vec![],hand:vec![],calls:0};
            fixture().env.measure(&case,"Mul",Some(&code));
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 20, max_shrink_iters: 12, failure_persistence: None, ..Default::default() })]

        #[test]
        fn generated_literal_widths_cost_like_full_words(
            width in 1usize..16, value in any::<u128>()
        ) {
            let bits = width*8;
            let n = value & ((1u128<<bits)-1);
            let control = format!("halt (uint256).encode({n});");
            let proven = format!("halt (uint{bits}).encode({n});");
            compare(&control,&proven,0,bytes(&word(n)),NEAR_UNCHECKED);
        }

        #[test]
        fn generated_constant_indices_save_bounds_work(
            xs in prop::collection::vec(any::<u16>(),1..13), seed in any::<u8>()
        ) {
            let i = seed as usize%xs.len();
            let items = xs.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
            let template = format!("uint[{}] a=[{items}];halt a[$];",xs.len());
            savings(&template,"callvalue()",&i.to_string(),i as u128,word(xs[i].into()));
        }

        #[test]
        fn generated_constant_slices_save_bounds_work(
            raw in prop::collection::vec(any::<u8>(),1..64), seed in any::<u8>(), count in any::<u8>()
        ) {
            let start = seed as usize%(raw.len()+1);
            let n = count as usize%(raw.len()-start+1);
            let template = format!("bytes data={};halt slice(data,$,{n});",literal(&raw));
            savings(&template,"callvalue()",&start.to_string(),start as u128,bytes(&raw[start..start+n]));
        }

        #[test]
        fn repeated_division_cost_scales_like_unchecked_arithmetic(
            terms in prop::collection::vec(1u16..5000,2..13)
        ) {
            let template = terms.iter().map(|n| format!("{n}$d")).collect::<Vec<_>>().join("+");
            let src = format!("uint d=callvalue();if(d==0){{revert;}}halt {template};");
            let sum = terms.iter().map(|n|u128::from(*n)).sum();
            let n = terms.len() as i64;
            compare(&src.replace('$',"*"),&src.replace('$',"/"),1,word(sum),
                [500+180*n,400+150*n,16,192,150+50*n,64]);
        }

        #[test]
        fn repeated_narrow_slots_do_not_add_per_field_guards(
            n in 2usize..10, input in 0u128..10000
        ) {
            let types = vec!["$";n].join(",");
            let args = vec!["x";n].join(",");
            let src = format!("uint x=callvalue()&255;halt ({types}).encode({args});");
            compare(&src.replace('$',"uint256"),&src.replace('$',"uint8"),input,
                bytes(&word(input&255).repeat(n)),NEAR_UNCHECKED);
        }
    }

    macro_rules! removable {
        ($($name:ident: $dead:literal;)+) => {$(
            #[test]
            fn $name() {
                compare("halt callvalue();",concat!($dead,"halt callvalue();"),9,word(9),[0;6]);
            }
        )+};
    }

    removable! {
        unused_round_trip_word: "uint unused=uint(bytes(callvalue()));";
        unused_round_trip_signed: "sint unused=sint(bytes(-sint(callvalue())));";
        unused_round_trip_address: "address unused=address(bytes(caller()));";
        unused_round_trip_bool: "bool unused=bool(bytes(callvalue()>0));";
        unused_hash_as_word: "uint unused=uint(keccak(bytes(callvalue())));";
        unused_fixed_read: "uint[2] a=[callvalue(),9];uint unused=a[1];";
        unused_literal_slice: "slice('abc',1,2);";
        unused_fixed_array_slice: "uint[2] a=[callvalue(),9];slice(a,0,2);";
        unused_known_length_concat: "bytes a=concat(bytes(caller()),0x000102030405060708090a0b);uint unused=uint(a);";
        unused_narrow_encoding: "bytes unused=(uint8).encode(255);";
        unused_fixed_bytes_encoding: "bytes unused=(bytes32).encode(bytes(callvalue()));";
        unused_typed_encoding: "bytes unused=(bool,address).encode(callvalue()>0,caller());";
    }

    #[test]
    fn discarded_repeated_check_preserves_first_failure_at_no_extra_cost() {
        let clean = "uint d=callvalue();uint x=42/d;halt x;";
        let extra = "uint d=callvalue();uint x=42/d;uint unused=9%d;halt x;";
        for (value,expected,revert) in [(0,vec![],true),(7,word(6),false)] {
            let case = Case {name:"discarded remainder".into(),source:extra.into(),value,expected,revert,
                native:vec![],hand:vec![],calls:0};
            let f = fixture();
            let (baseline,reference) = f.env.measure(&case,"first check",Some(&compile(clean)));
            let (actual,effects) = f.env.measure(&case,"repeated check",Some(&compile(extra)));
            assert_eq!(effects,reference);
            let errors = Cost::read(&actual).excess(Cost::read(&baseline));
            assert!(errors.is_empty(),"callvalue={value}: {}",errors.join(", "));
        }
    }

    #[test]
    fn proven_pop_requires_less_work_than_possibly_empty_pop() {
        let template = "uint[] a=uint[]();if(callvalue()>0){push(a,7);}
        if(len(a)$){pop(a);halt len(a);}revert;";
        savings(template,"<2",">0",1,word(0));
    }

    #[test]
    fn propagated_width_reaches_create2_without_changing_address() {
        let template = "bytes s=slice(concat(bytes(uint(1)),'x'),0,callvalue());
        if(len(s)$){(bool ok,address a)=create2(s,0,0x60015ff3);if(!ok){revert;}halt a;}revert;";
        let mut preimage = vec![255];
        preimage.extend_from_slice(fixture().env.executor.as_slice());
        preimage.extend(word(1));
        preimage.extend(Keccak256::digest([0x60,1,0x5f,0xf3]));
        savings(template,">31","==32",32,Keccak256::digest(preimage)[12..].to_vec());
    }

    mod budget_checks {
        include!("common/cost.rs");
    }
}

