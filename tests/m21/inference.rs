use super::*;
use num_bigint::BigInt;

const OPS: [(&str, &str); 6] = [
    ("<", ">"), ("<=", ">="), ("==", "=="), ("!=", "!="), (">=", "<="), (">", "<"),
];

fn compare(a: &BigInt, op: &str, b: &BigInt) -> bool {
    match op {
        "<" => a < b,
        "<=" => a <= b,
        "==" => a == b,
        "!=" => a != b,
        ">=" => a >= b,
        ">" => a > b,
        _ => unreachable!(),
    }
}

fn boolean(value: bool) -> Outcome {
    Returned(vec![u8::from(value)])
}

fn signed_case(data: &[u8], threshold: &BigInt, index: usize) {
    let x = BigInt::from_signed_bytes_be(data);
    let mut raw = vec![if data[0] >= 128 { 255 } else { 0 }; 32 - data.len()];
    raw.extend_from_slice(data);
    let decode = format!("(int{}).decode({})", data.len() * 8, literal(&raw));
    let (op, reversed) = OPS[index];
    let result = compare(&x, op, threshold);
    for source in [
        format!("sint n={decode};sint cutoff={threshold};halt n{op}cutoff;"),
        format!("bool b={decode}{op}{threshold};halt b;"),
        format!("bool b={threshold}{reversed}{decode};halt b;"),
    ] {
        expect(&source, 0, boolean(result));
    }
}

#[test]
fn signed_decoder_right_of_zero_in_condition() {
    let code = compile("bytes raw=bytes(callvalue());if(0<(int256).decode(raw)){halt true;}halt false;");
    for n in [0, 1, 127, u128::MAX] {
        assert_eq!(execute(&code, n), boolean(n > 0));
    }
}

#[test]
fn signed_operands_agree_for_all_comparisons() {
    for i in 0..OPS.len() {
        for x in [i8::MIN, -1, 0, 1, i8::MAX] {
            signed_case(&x.to_be_bytes(), &BigInt::from(0), i);
        }
    }
}

#[test]
fn canonical_negative_and_positive_extrema_at_every_abi_width() {
    for width in 1..=32 {
        let mut minimum = vec![0; width];
        minimum[0] = 128;
        let mut maximum = vec![255; width];
        maximum[0] = 127;
        signed_case(&minimum, &BigInt::from(0), 0);
        signed_case(&maximum, &BigInt::from_signed_bytes_be(&maximum), 2);
    }
}

#[test]
fn signed_minimum_literal_and_explicit_signed_cast_are_valid_controls() {
    let min = -(BigInt::from(1) << 255usize);
    let raw = literal(&min.to_signed_bytes_be());
    expect(&format!("halt {min}==(int256).decode({raw});"), 0, boolean(true));
    expect("halt sint(0)<(int256).decode(bytes(callvalue()));", 1, boolean(true));
}

#[test]
fn signed_inference_survives_parentheses_negation_and_short_circuit() {
    let code = compile("bytes raw=bytes(callvalue());bool b=!(1>=(int64).decode(raw));halt b && true;");
    for n in [0, 1, 2, 5] {
        assert_eq!(execute(&code, n), boolean(n > 1));
    }
}

#[test]
fn signed_decode_as_arithmetic_operand_preserves_operand_order() {
    expect("halt 2-(int256).decode(bytes(callvalue()));", 3, Returned(vec![255; 32]));
    expect("halt (int256).decode(bytes(callvalue()))-2;", 3, Returned(word(1)));
}

#[test]
fn imported_signed_output_in_function_argument() {
    let abi = r#"[{"type":"function","name":"read","stateMutability":"view",
        "inputs":[],"outputs":[{"type":"int16"}]}]"#;
    let code = linked("import api from 'feed.json';fn invert(bool b)->bool{return !b;}
        halt invert(7<api.read().decode(bytes(callvalue())));", &[("feed.json", abi)]);
    for n in [0, 7, 8, 32767] {
        assert_eq!(execute(&code, n), boolean(n <= 7));
    }
    assert_eq!(execute(&code, 32768), Reverted(vec![]));
}

#[test]
fn twenty_byte_literal_takes_bytes_context_in_either_order() {
    let data = [0x91; 20];
    let encoded = ethabi::encode(&[ethabi::Token::FixedBytes(data.to_vec())]);
    let x = literal(&data);
    let decode = format!("(bytes20).decode({})", literal(&encoded));
    for expr in [format!("{x}=={decode}"), format!("{decode}=={x}")] {
        expect(&format!("halt {expr};"), 0, boolean(true));
    }
}

#[test]
fn a_typed_operand_cannot_be_reinterpreted_by_a_decoder() {
    for pair in [
        ("uint(1)", "(int256).decode(bytes(callvalue()))"),
        ("sint(1)", "(uint256).decode(bytes(callvalue()))"),
        ("true", "(int8).decode(bytes(callvalue()))"),
        ("caller()", "(bytes20).decode(bytes(callvalue()))"),
    ] {
        for (a, b) in [pair, (pair.1, pair.0)] {
            let source = format!("halt {a}=={b};");
            let error = resolve("main.mul", &source, &[]).unwrap_err();
            assert_eq!(error.kind, ErrorKind::TypeMismatch, "{source}");
        }
    }
}

#[test]
fn positive_magnitude_outside_sint_range_is_rejected_in_either_order() {
    let too_large = BigInt::from(1) << 255usize;
    let rhs = "(int256).decode(bytes(callvalue()))";
    for expr in [format!("{too_large}=={rhs}"), format!("{rhs}=={too_large}")] {
        let source = format!("halt {expr};");
        assert!(resolve("main.mul", &source, &[]).is_err(), "{source}");
    }
}

#[test]
fn skipped_decode_never_reverts_but_evaluated_invalid_words_do() {
    for raw in ["0x".to_owned(), literal(&[0; 31]), literal(&[0; 33]), literal(&word(128))] {
        let source = format!("halt callvalue()==0 || 0<(int8).decode({raw});");
        let code = compile(&source);
        assert_eq!(execute(&code, 0), boolean(true));
        assert_eq!(execute(&code, 1), Reverted(vec![]));
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..Default::default() })]

    #[test]
    fn signed_relations_match_big_integer_order(
        value in prop::collection::vec(any::<u8>(), 1..=32),
        cutoff in any::<u128>(),
        op in 0usize..6,
    ) {
        signed_case(&value, &BigInt::from(cutoff), op);
    }

    #[test]
    fn unsigned_runtime_control_remains_symmetric(n in any::<u128>(), k in any::<u128>(), i in 0usize..6) {
        let (op, reverse) = OPS[i];
        let expected = compare(&n.into(), op, &k.into());
        let decode = "(uint256).decode(bytes(callvalue()))";
        for expr in [format!("{decode}{op}{k}"), format!("{k}{reverse}{decode}")] {
            expect(&format!("halt {expr};"), n, boolean(expected));
        }
    }

    #[test]
    fn dirty_signed_extension_reverts_in_both_orders(
        width in 1usize..32, low in any::<u8>(), i in 0usize..6,
    ) {
        let mut raw = [0u8; 32];
        raw[31] = low;
        raw[0] = 1;
        let decoder = format!("(int{}).decode({})", width * 8, literal(&raw));
        let (op, reverse) = OPS[i];
        for expr in [format!("{decoder}{op}0"), format!("0{reverse}{decoder}")] {
            expect(&format!("halt {expr};"), 0, Reverted(vec![]));
        }
    }
}
