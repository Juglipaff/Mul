use super::*;

returns! {
    empty_module: "", 0 => vec![];
    implicit_halt: "uint x=callvalue();", 9 => vec![];
    explicit_halt: "halt;", 0 => vec![];
    halt_stops_execution: "halt 42; revert 1;", 0 => word(42);
    unsigned_width: "halt 258;", 0 => word(258);
    signed_width: "halt -129;", 0 => signed(-129);
    false_byte: "halt false;", 0 => vec![0];
    true_byte: "halt true;", 0 => vec![1];
    address_width: "address a=0x00112233445566778899aabbccddeeff00112233; halt a;", 0 =>
        revm::primitives::hex::decode("00112233445566778899aabbccddeeff00112233").unwrap();
    runtime_add: "halt callvalue()+13;", 4 => word(17);
    operand_order: "halt 100-callvalue();", 7 => word(93);
    runtime_product: "halt 3*callvalue();", 19 => word(57);
    unsigned_division: "halt callvalue()/3;", 23 => word(7);
    unsigned_remainder: "halt callvalue()%3;", 23 => word(2);
    signed_division: "halt -sint(callvalue())/sint(3);", 23 => signed(-7);
    signed_remainder: "halt -sint(callvalue())%sint(3);", 23 => signed(-2);
    signed_negative_divisor: "halt sint(callvalue())/-3;", 23 => signed(-7);
    power: "halt 3**callvalue();", 4 => word(81);
    wrap_sub: "halt callvalue()-1;", 0 => vec![255;32];
    wrap_add: "halt (~callvalue())+1;", 0 => word(0);
    wrap_mul: "halt (1<<255)*callvalue();", 2 => word(0);
    shift_count_mask: "halt 1<<callvalue();", 257 => word(2);
    unsigned_right: "halt (1<<255)>>callvalue();", 255 => word(1);
    arithmetic_right: "halt -9>>sint(callvalue());", 2 => signed(-3);
    operator_precedence: "halt 2+callvalue()*3**2;", 4 => word(38);
    mixed_bit_ops: "halt ((callvalue() & 15) ^ 3) | 32;", 21 => word(38);
    bool_complement: "halt ~(callvalue()==1);", 1 => vec![0];
    bool_xor: "halt (callvalue()>0)^true;", 2 => vec![0];
    bool_bitwise: "halt (true & (callvalue()==0)) | false;", 0 => vec![1];
    unsigned_compare: "halt callvalue()-1 > 100;", 0 => vec![1];
    signed_compare: "halt sint(callvalue()-1)<sint(0);", 0 => vec![1];
    signed_greater: "halt sint(callvalue()) > -1;", 0 => vec![1];
    compare_le: "halt callvalue()<=7;", 7 => vec![1];
    compare_ge: "halt callvalue()>=7;", 6 => vec![0];
    compare_ne: "halt callvalue()!=7;", 7 => vec![0];
    address_order: "halt self()<caller();", 0 => vec![1];
    mixed_width_equality: "bool p=caller()!=self(); halt p==true;", 0 => vec![1];
    cast_numeric_bool: "halt bool(callvalue());", 256 => vec![1];
    cast_bool_uint: "halt uint(callvalue()==0);", 0 => word(1);
    cast_signed_unsigned: "halt uint(-sint(callvalue()));", 1 => vec![255;32];
    cast_address_word: "halt uint(self());", 0 => [vec![0;12],runtime::VM.to_vec()].concat();
    cast_address_bytes: "halt bytes(caller());", 0 => bytes(&runtime::USER);
    cast_uint_bytes: "halt bytes(callvalue());", 258 => bytes(&word(258));
    cast_bytes_address: "halt address(bytes(caller()));", 0 => runtime::USER.to_vec();
    cast_bytes_signed: "halt sint(bytes(callvalue()));", 42 => signed(42);
    cast_bytes_bool: "halt bool(slice(0x00ff,callvalue(),1));", 1 => vec![1];
    cast_bool_bytes: "halt bytes(callvalue()>0);", 1 => bytes(&[1]);
}

traps! {
    explicit_revert: "revert;", 0;
    divide_zero: "halt 7/callvalue();", 0;
    modulo_zero: "halt 7%callvalue();", 0;
    signed_divide_zero: "halt -7/sint(callvalue());", 0;
    signed_modulo_zero: "halt -7%sint(callvalue());", 0;
    wrong_uint_size: "halt uint(slice(bytes(callvalue()),0,callvalue()));", 31;
    wrong_signed_size: "halt sint(slice(bytes(callvalue()),0,callvalue()));", 1;
    wrong_bool_size: "halt bool(slice(0xaaaa,0,callvalue()));", 2;
    wrong_address_size: "halt address(slice(bytes(self()),0,callvalue()));", 19;
}

#[test]
fn explicit_revert_propagates_exact_payload() {
    expect("uint x=callvalue(); revert x; halt;", 73, Reverted(word(73)));
    expect("revert 'no';", 0, Reverted(bytes(b"no")));
}

#[test]
fn independent_emissions_are_deterministic() {
    let source = "uint x=callvalue(); if(x==0){revert;} halt x+1;";
    let first = emit(source);
    assert_eq!(first, emit(source));
    assert_eq!(execute(&first, 3), Returned(word(4)));
    assert_eq!(execute(&first, 0), Reverted(vec![]));
}
