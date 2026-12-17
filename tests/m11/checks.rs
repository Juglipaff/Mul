use super::*;

macro_rules! guarded {
    ($($case:ident: $source:expr, $good:expr => $expected:expr, $bad:expr;)+) => {$(
        #[test]
        fn $case() {
            run($source, &[], &[($good, Returned($expected)), ($bad, Reverted(vec![]))]);
        }
    )+};
}

guarded! {
    divide: "halt 9/callvalue();", 3 => word(3), 0;
    remainder: "halt 9%callvalue();", 4 => word(1), 0;
    signed_divide: "halt -9/sint(callvalue());", 9 => vec![255;32], 0;
    dynamic_read: "uint[] xs=[3,7];halt xs[callvalue()];", 1 => word(7), 2;
    fixed_read: "uint[2] xs=[3,7];halt xs[callvalue()];", 0 => word(3), 1u128<<32;
    nested_write: "struct S {uint[] a;} S s=S([1]);s.a[callvalue()]=9;halt s.a[0];", 0 => word(9), 1;
    nested_push: "uint[][] xs=[[3]];push(xs[callvalue()],4);halt xs[0][1];", 0 => word(4), 1;
    pop_empty: "uint[] xs=uint[]();if(callvalue()!=0){push(xs,9);}pop(xs);halt len(xs);", 1 => word(0), 0;
    bytes_slice: "halt slice('abcd',callvalue(),2);", 2 => bytes(b"cd"), 3;
    array_slice: "uint[2] xs=[7,8];halt slice(xs,callvalue(),1);", 1 => framed(1,&word(8)), 2;
    zero_length_at_end: "halt slice('a',callvalue(),0);", 1 => bytes(b""), 2;
    integer_width: "halt uint(slice(bytes(uint(7)),0,callvalue()));", 32 => word(7), 31;
    boolean_width: "halt bool(slice(0x0100,0,callvalue()));", 1 => vec![1], 2;
    address_width: "halt address(slice(bytes(self()),0,callvalue()));", 20 => runtime::VM.to_vec(), 19;
    signed_abi: "halt (int8).encode(-sint(callvalue()));", 128 => bytes(&[vec![255;31],vec![128]].concat()), 129;
    unsigned_abi: "halt (uint8).encode(callvalue());", 255 => bytes(&word(255)), 256;
    fixed_bytes_abi: "halt (bytes2).encode(slice('abc',0,callvalue()));", 2 => bytes(&[b"ab".to_vec(),vec![0;30]].concat()), 3;
    typed_bool_decode: "bool ok=(bool).decode(bytes(callvalue()));halt ok;", 1 => vec![1], 2;
    nested_narrowing: "uint[] xs=[1,callvalue()];halt (uint8[]).encode(xs);", 2 =>
        bytes(&[word(32),word(2),word(1),word(2)].concat()), 256;
    required_fold_operand: "halt len([1/callvalue()]);", 1 => word(1), 0;
    hash_operand: "halt len(keccak(slice('hi',callvalue(),1)));", 1 => word(32), 2;
    abi_operand: "halt len(keccak((uint8).encode(callvalue())));", 255 => word(32), 256;
    short_circuit_or: "halt callvalue()==0 || 1/(callvalue()-1)==0;", 0 => vec![1], 1;
    short_circuit_and: "halt callvalue()!=0 && 1/(callvalue()-1)==0;", 0 => vec![0], 1;
    conditional_trap: "if(callvalue()==0){halt 8;}halt 1/0;", 0 => word(8), 1;
    function_checked_on_each_call: "fn div(uint n)->uint{return 12/n;}halt div(3)+div(callvalue());", 4 => word(7), 0;
}

pub(super) fn counter(body: &str) -> String {
    format!("fn tick()->uint{{
        (bool ok,bytes data)=call({},0,0x);
        if(!ok){{revert 'counter';}}return uint(data);
    }} {body}", literal(&runtime::COUNTER))
}

examples! {
    folded_length_still_evaluates_items: &counter("uint n=len([tick(),tick()]);halt n*10+tick();"), 0 => Returned(word(23));
    constant_parent_still_evaluates_child: &counter("uint n=len(keccak(bytes(tick())))+1;halt n+tick();"), 0 => Returned(word(35));
    unused_branch_skips_call: &counter("bool b=true || tick()>0;halt tick();"), 0 => Returned(word(1));
    required_branch_runs_once: &counter("bool b=true && tick()>0;halt tick();"), 0 => Returned(word(2));
    order_across_overload_selection: &counter("fn f(uint x,uint y)->uint{return x*10+y;}
        fn f(uint x,bool y)->uint{return 0;}halt f(tick(),tick())*10+tick();"), 0 => Returned(word(123));
    index_before_value: &counter("uint[] xs=[0,0];xs[tick()-1]=tick();halt xs[0]*10+tick();"), 0 => Returned(word(23));
    abi_order: &counter("halt (uint256,uint256).encode(tick(),tick());"), 0 => Returned(bytes(&[word(1),word(2)].concat()));
    folded_halt_crosses_frame: "fn stop()->uint{halt 'done';}halt len([stop()]);", 0 => Returned(bytes(b"done"));
    earliest_revert_wins: "fn a()->uint{revert 'first';}fn b()->uint{revert 'second';}halt len([a(),b()]);", 0 => Reverted(bytes(b"first"));
    constant_bad_cast_is_runtime_trap: "halt uint(0xab);", 0 => Reverted(vec![]);
    constant_bad_abi_is_runtime_trap: "halt (uint8).encode(256);", 0 => Reverted(vec![]);
    full_width_bound: "halt slice('abc',1,callvalue()-1);", 0 => Reverted(vec![]);
    high_offset_zero_fill: "halt extcodecopy(self(),callvalue(),2);", 1u128<<32 => Returned(bytes(&[0,0]));
}
