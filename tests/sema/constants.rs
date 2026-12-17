use super::*;

const MAX: &str = "115792089237316195423570985008687907853269984665640564039457584007913129639935";
const SIGN: &str = "57896044618658097711785492504343953926634992332820282019728792003956564819968";

#[test]
fn unsigned_upper_boundary() {
    constant(MAX, &[255; 32]);
    invalid("uint n=115792089237316195423570985008687907853269984665640564039457584007913129639936;", LiteralOutOfRange);
}

#[test]
fn signed_boundaries() {
    valid(&format!("sint lo=-{SIGN}; sint hi=57896044618658097711785492504343953926634992332820282019728792003956564819967;"));
    invalid(&format!("sint n={SIGN};"), LiteralOutOfRange);
    invalid("sint n=-57896044618658097711785492504343953926634992332820282019728792003956564819969;", LiteralOutOfRange);
}

#[test]
fn unsigned_wraparound() {
    constant(&format!("{MAX} + 1"), &word(0));
    constant("0-1", &[255; 32]);
}

#[test]
fn signed_division_truncates_toward_zero() {
    let mut negative_two = [255; 32];
    negative_two[31] = 254;
    constant("-7 / sint(3)", &negative_two);
    constant("-7 % sint(3)", &[255; 32]);
}

#[test]
fn arithmetic_folding() {
    constant("1+2*3", &word(7));
    constant("2**3**2", &word(512));
    constant("17/3", &word(5));
    constant("17%3", &word(2));
    constant("(15&6)^(1|2)", &word(5));
    constant("1<<257", &word(2));
    constant("16>>2", &word(4));
    constant("~0", &[255; 32]);
}

#[test]
fn comparisons_and_boolean_operations() {
    for expr in ["2<3", "3>2", "2<=2", "3>=3", "1==1", "1!=2", "!false", "true&&true", "false||true", "true^false"] {
        constant(expr, &[1]);
    }
    constant("true && false", &[0]);
    constant("~true", &[0]);
    constant("-2 < -1", &[1]);
}

#[test]
fn casts_keep_width_and_byte_order() {
    constant("uint(true)", &word(1));
    constant("uint(-1)", &[255; 32]);
    constant("bool(0)", &[0]);
    constant("bytes(false)", &[0]);
    constant("bytes(258)", &word(258));
    constant("bytes(-1)", &[255; 32]);
    constant("bool(0xff)", &[1]);
    constant("address('01234567890123456789')", b"01234567890123456789");
}

#[test]
fn constant_lengths_are_byte_accurate() {
    constant("len('é🦀')", &word(6));
    constant("len(0x0001)", &word(2));
    constant("len(0x)", &word(0));
    constant("len(keccak('hi'))", &word(32));
    constant("len([true,false,true])", &word(3));
}

#[test]
fn runtime_values_are_not_replaced_by_constants() {
    for expr in ["number()", "caller()", "gas()", "balance(self())", "timestamp()+1"] {
        let analysis = valid(&format!("halt {expr};"));
        assert!(analysis.constant_bytes(5..5 + expr.len()).is_none(), "{expr}");
    }
}
