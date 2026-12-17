use super::*;

pub(super) const MAX: &str = "115792089237316195423570985008687907853269984665640564039457584007913129639935";
pub(super) const MIN: &str = "-57896044618658097711785492504343953926634992332820282019728792003956564819968";
pub(super) const SIGNED_MAX: &str = "57896044618658097711785492504343953926634992332820282019728792003956564819967";

fn minimum() -> Vec<u8> {
    let mut out = vec![0;32];
    out[0] = 128;
    out
}

pub(super) fn equivalent(folded: &str, dynamic: &str, value: u128, expected: Outcome) {
    let static_code = emit(folded, &[]);
    let runtime_code = emit(dynamic, &[]);
    assert_eq!(execute(&static_code,value),expected,"constant case {folded}");
    assert_eq!(execute(&runtime_code,value),expected,"runtime case {dynamic}");
}

#[test]
fn unsigned_wrap_at_256_bits() {
    equivalent(&format!("halt {MAX}+1;"), &format!("halt {MAX}+callvalue();"),1,Returned(word(0)));
    equivalent("halt 0-1;","halt 0-callvalue();",1,Returned(vec![255;32]));
    equivalent(&format!("halt {MAX}*{MAX};"),"uint x=callvalue()-1; halt x*x;",0,Returned(word(1)));
}

#[test]
fn signed_min_divided_by_negative_one_wraps() {
    equivalent(&format!("halt {MIN}/-1;"), &format!("halt {MIN}/-sint(callvalue());"),1,Returned(minimum()));
}

#[test]
fn signed_min_remainder_and_negation() {
    equivalent(&format!("halt {MIN}%-1;"), &format!("halt {MIN}%-sint(callvalue());"),1,Returned(word(0)));
    equivalent(&format!("halt -({MIN});"),"sint x=sint(1<<callvalue()); halt -x;",255,Returned(minimum()));
}

#[test]
fn signed_addition_crosses_sign_bit() {
    equivalent(&format!("sint a={SIGNED_MAX}+1;halt a;"),
        &format!("sint a={SIGNED_MAX}+sint(callvalue());halt a;"),1,Returned(minimum()));
}

#[test]
fn signed_right_shift_is_arithmetic_and_masked() {
    for n in [0u128,1,7,8,255,256,257,511,512] {
        let expected = if n%256>=127 { -1 } else { -129i128 >> (n%256) };
        equivalent(&format!("halt -129>>sint({n});"),"halt -129>>sint(callvalue());",n,Returned(signed(expected)));
    }
}

#[test]
fn zero_divisor_is_a_runtime_revert_even_for_constants() {
    for (literal,dynamic) in [
        ("halt 7/0;","halt 7/callvalue();"),
        ("halt 7%0;","halt 7%callvalue();"),
        ("halt -7/sint(0);","halt -7/sint(callvalue());"),
        ("halt -7%sint(0);","halt -7%sint(callvalue());"),
    ] {
        equivalent(literal,dynamic,0,Reverted(vec![]));
    }
}

#[test]
fn unsigned_division_and_order_preserve_high_bit() {
    let mut half = vec![255;32];
    half[0] = 127;
    equivalent(&format!("halt {MAX}/2;"),"halt (callvalue()-1)/2;",0,Returned(half));
    equivalent(&format!("halt {MAX}>1;"),"halt (callvalue()-1)>1;",0,Returned(vec![1]));
}

#[test]
fn exact_integer_limits_are_distinct_from_out_of_range_literals() {
    use sema::ErrorKind::LiteralOutOfRange;
    rejected("halt 115792089237316195423570985008687907853269984665640564039457584007913129639936;",LiteralOutOfRange);
    rejected("halt -57896044618658097711785492504343953926634992332820282019728792003956564819969;",LiteralOutOfRange);
    rejected("sint x=57896044618658097711785492504343953926634992332820282019728792003956564819968;",LiteralOutOfRange);
}

cases! {
    zero_power_zero: "halt callvalue()**0;",0 => Returned(word(1));
    high_power_wrap: "halt 2**callvalue();",256 => Returned(word(0));
    exponent_has_full_width: "halt 2**(1<<callvalue());",8 => Returned(word(0));
    uint_to_signed_reinterpretation: "halt sint(callvalue()-1)<sint(0);",0 => Returned(vec![1]);
    large_slice_index_never_truncates: "halt slice('abc',callvalue(),1);",4294967296 => Reverted(vec![]);
    large_array_index_never_truncates: "uint[] a=[1];halt a[callvalue()];",4294967296 => Reverted(vec![]);
    overflowing_slice_length: "halt slice('abc',1,callvalue()-1);",0 => Reverted(vec![]);
    full_width_slice_end: "halt slice('abc',3,0);",0 => Returned(bytes(b""));
    huge_code_offset_zero_fills: "halt extcodecopy(self(),callvalue(),1);",4294967296 => Returned(bytes(&[0]));
    runtime_short_bytes_cast: "halt uint(0x01);",0 => Reverted(vec![]);
    high_address_is_unsigned: "address a=0xffffffffffffffffffffffffffffffffffffffff;halt a>self();",0 => Returned(vec![1]);
}
