use super::*;

fn across_contexts(ty: &str, expr: &str, n: u128, expected: Vec<u8>) {
    let direct = format!("halt {expr};");
    let stored = format!("struct Boxed {{{ty} item;}}Boxed b=Boxed({expr});halt b.item;");
    let returned = format!("fn f()->{ty}{{return {expr};}}{ty} x=f();revert x;");
    expect(&direct, n, Returned(expected.clone()));
    expect(&stored, n, Returned(expected.clone()));
    expect(&returned, n, Reverted(expected));
}

macro_rules! operators {
    ($($name:ident, $ty:literal, $expr:literal, $n:expr, $expected:expr;)+) => {
        $(#[test]
        fn $name() { across_contexts($ty, $expr, $n, $expected); })+
    };
}

operators! {
    wrap_add, "uint", "(~callvalue())+9", 8, word(0);
    wrap_sub, "uint", "3-callvalue()", 4, vec![255;32];
    high_product, "uint", "(1<<255)*callvalue()", 3, U256::from(1).wrapping_shl(255).to_be_bytes::<32>().to_vec();
    quotient, "uint", "71/callvalue()", 9, word(7);
    remainder, "uint", "71%callvalue()", 9, word(8);
    exponent_order, "uint", "3**callvalue()", 5, word(243);
    negative_quotient, "sint", "-23/sint(callvalue())", 4, signed(-5);
    negative_remainder, "sint", "-23%sint(callvalue())", 4, signed(-3);
    signed_min_division, "sint", "sint(callvalue()<<255)/-1", 1, [vec![128],vec![0;31]].concat();
    unsigned_right_shift, "uint", "(1<<255)>>callvalue()", 511, word(1);
    signed_right_shift, "sint", "-17>>sint(callvalue())", 258, signed(-5);
    signed_less, "bool", "sint(callvalue()-1)<sint(0)", 0, vec![1];
    signed_greater, "bool", "sint(callvalue())>-1", 0, vec![1];
    unsigned_less, "bool", "callvalue()-1<1", 0, vec![0];
    unsigned_greater, "bool", "callvalue()-1>1", 0, vec![1];
    inclusive_lower, "bool", "callvalue()>=13", 13, vec![1];
    inclusive_upper, "bool", "callvalue()<=13", 14, vec![0];
    byte_equality, "bool", "bytes(callvalue())==bytes(uint(1))", 1, vec![1];
    address_order, "bool", "self()<caller()", 0, vec![1];
    bool_bitwise, "bool", "~((callvalue()==2)^false)", 2, vec![0];
    boolean_not, "bool", "!(callvalue()!=1)", 1, vec![1];
    address_roundtrip, "address", "address(bytes(caller()))", 0, runtime::USER.to_vec();
    high_bit_to_bool, "bool", "bool(callvalue()<<255)", 1, vec![1];
    numeric_padding, "uint", "uint(self())", 0, [vec![0;12], runtime::VM.to_vec()].concat();
    raw_bytes, "bytes", "bytes(callvalue()>0)", 1, frame(&[1]);
}

#[test]
fn eager_and_lazy_boolean_operators_keep_distinct_trap_behavior() {
    for (op, lhs, lazy) in [("&&", false, true), ("||", true, true),
        ("&", false, false), ("|", true, false), ("^", true, false)] {
        let src = format!("bool a=callvalue()=={};halt a {op} (1/callvalue()==0);",
            if lhs { 0 } else { 1 });
        expect(&src, 0, if lazy { Returned(vec![lhs as u8]) } else { Reverted(vec![]) });
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn unsigned_full_width_arithmetic(a in any::<[u8;32]>(), n in any::<u64>(), op in 0u8..7) {
        let x = U256::from_be_bytes(a);
        let y = U256::from(n);
        let (symbol, result) = match op {
            0 => ("+", x.wrapping_add(y)),
            1 => ("-", x.wrapping_sub(y)),
            2 => ("*", x.wrapping_mul(y)),
            3 => ("&", x & y),
            4 => ("|", x | y),
            5 => ("^", x ^ y),
            _ => (">>", x >> ((n & 255) as usize)),
        };
        across_contexts("uint", &format!("{x} {symbol} callvalue()"), n.into(),
            result.to_be_bytes::<32>().to_vec());
    }

    #[test]
    fn signed_division_and_modulo_round_toward_zero(n in 0u64..1_000_000,
        d in 0i32..100, negative in any::<bool>(), modulo in any::<bool>()) {
        let divisor = if negative { -d } else { d } as i128;
        let symbol = if modulo { "%" } else { "/" };
        let src = format!("sint d=sint({divisor});halt -sint(callvalue()) {symbol} d;");
        let dividend = -i128::from(n);
        let outcome = if divisor == 0 { Reverted(vec![]) } else {
            Returned(signed(if modulo { dividend % divisor } else { dividend / divisor }))
        };
        expect(&src, n.into(), outcome);
    }

    #[test]
    fn runtime_width_guards_preserve_canonical_casts(n in 0u128..=32, kind in 0usize..4) {
        let (ty, width) = [("bool",1), ("address",20), ("uint",32), ("sint",32)][kind];
        let src = format!("bytes b=slice(bytes(uint(0)),0,callvalue());halt {ty}(b);");
        expect(&src, n, if n == width { Returned(vec![0;width as usize]) } else { Reverted(vec![]) });
    }
}
