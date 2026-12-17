use super::*;
use ethabi::{ParamType, Token, encode, short_signature};

const API: &str = r#"[
    {"type":"constructor","stateMutability":"nonpayable","inputs":[{"type":"uint256"}]},
    {"type":"function","name":"read","stateMutability":"view","inputs":[{"type":"uint8"}],"outputs":[{"type":"bool"}]},
    {"type":"function","name":"read","stateMutability":"view","inputs":[{"type":"uint256"}],"outputs":[{"type":"uint256"},{"type":"bytes"}]},
    {"type":"error","name":"Failed","inputs":[{"type":"uint256"}]}
]"#;

fn api(body: &str, cases: &[(u128, Outcome)]) {
    run(&format!("import t from 'api.json';{body}"), &[("api.json", API)], cases);
}

#[test]
fn selector_and_calldata_share_canonical_input_signature() {
    let sig = short_signature("read", &[ParamType::Uint(256)]).to_vec();
    api("halt concat(t.read(uint256).selector,t.read(uint256).encode(callvalue()));",
        &[(7, Returned(bytes(&[sig.clone(),sig,word(7)].concat())))]);
}

#[test]
fn explicit_width_selects_overload_even_when_mul_types_match() {
    let sig = short_signature("read", &[ParamType::Uint(8)]).to_vec();
    api("halt t.read(uint8).encode(callvalue());",
        &[(255, Returned(bytes(&[sig,word(255)].concat()))), (256, Reverted(vec![]))]);
}

#[test]
fn function_results_use_output_slots_without_selector() {
    let raw = encode(&[Token::Uint(9.into()), Token::Bytes(b"abc".to_vec())]);
    api(&format!("(uint n,bytes b)=t.read(uint256).decode({});halt n+len(b);", literal(&raw)),
        &[(0, Returned(word(12)))]);
}

#[test]
fn narrowed_signature_has_distinct_boolean_result_check() {
    api("bool b=t.read(uint8).decode(bytes(callvalue()));halt b;",
        &[(1, Returned(vec![1])), (2, Reverted(vec![]))]);
}

#[test]
fn constructor_has_no_selector() {
    api("halt t.constructor(uint256).encode(callvalue());", &[(42, Returned(bytes(&word(42))))]);
}

#[test]
fn error_encoding_includes_selector() {
    let sig = short_signature("Failed", &[ParamType::Uint(256)]).to_vec();
    api("halt t.Failed(uint256).encode(callvalue());", &[(7, Returned(bytes(&[sig,word(7)].concat())))]);
}

#[test]
fn error_decode_checks_selector_and_complete_body() {
    let sig = short_signature("Failed", &[ParamType::Uint(256)]).to_vec();
    let valid = [sig,word(7)].concat();
    let mut wrong = valid.clone();
    wrong[0] ^= 1;
    for (raw, expected) in [
        (valid.clone(), Returned(word(7))),
        (wrong, Reverted(vec![])),
        (valid[..35].to_vec(), Reverted(vec![])),
        ([valid, word(0)].concat(), Reverted(vec![])),
    ] {
        api(&format!("uint n=t.Failed(uint256).decode({});halt n;", literal(&raw)), &[(0,expected)]);
    }
}

#[test]
fn identical_receiver_text_can_resolve_different_outputs_in_separate_modules() {
    let a = r#"[{"type":"function","name":"get","stateMutability":"view","inputs":[],"outputs":[{"type":"bool"}]}]"#;
    let b = r#"[{"type":"function","name":"get","stateMutability":"view","inputs":[],"outputs":[{"type":"uint256"}]}]"#;
    run("import l from 'a/lib.mul';import r from 'b/lib.mul';if(l.f()){halt r.f();}revert;", &[
        ("a/lib.mul", "import t from 'api.json';export fn f()->bool{return t.get().decode(bytes(uint(1)));}"),
        ("b/lib.mul", "import t from 'api.json';export fn f()->uint{return t.get().decode(bytes(callvalue()));}"),
        ("a/api.json", a), ("b/api.json", b),
    ], &[(19,Returned(word(19)))]);
}

#[test]
fn imported_struct_and_explicit_tuple_have_identical_calldata() {
    let json = r#"[{"type":"function","name":"send","stateMutability":"nonpayable","inputs":[
        {"type":"tuple[]","components":[{"type":"uint256"},{"type":"bytes"}]}],"outputs":[]}]"#;
    let sig = short_signature("send", &[ParamType::Array(Box::new(
        ParamType::Tuple(vec![ParamType::Uint(256),ParamType::Bytes])
    ))]);
    let mut expected = sig.to_vec();
    expected.extend(encode(&[Token::Array(vec![Token::Tuple(vec![
        Token::Uint(7.into()),Token::Bytes(b"abc".to_vec()),
    ])])]));
    for param in ["types.Row[]", "(uint256,bytes)[]"] {
        let source = format!("import types from 'types.mul';import api from 'api.json';
            types.Row[] rows=[types.Row(callvalue(),'abc')]; halt api.send({param}).encode(rows);");
        run(&source, &[("api.json",json), ("types.mul","export struct Row {uint id; bytes data;}")],
            &[(7,Returned(bytes(&expected)))]);
    }
}

#[test]
fn tuple_destination_preserves_nominal_type_for_later_dispatch() {
    let raw = encode(&[Token::Tuple(vec![Token::Uint(17.into()),Token::Bytes(b"abc".to_vec())])]);
    let source = format!("struct A {{uint id;bytes data;}}struct B {{uint id;bytes data;}}
        fn f(A x)->uint{{return x.id;}}fn f(B x)->uint{{return len(x.data);}}
        B row=((uint256,bytes)).decode({});halt f(row);", literal(&raw));
    run(&source, &[], &[(0, Returned(word(3)))]);
}

#[test]
fn strict_tail_validation_survives_typed_emission() {
    let mut dirty = encode(&[Token::Bytes(vec![7]),Token::Bytes(vec![])]);
    dirty[127] = 1;
    for raw in [
        [word(64),word(64),word(0)].concat(),
        [word(96),word(64),word(0),word(0)].concat(),
        [word(96),word(128),word(0),word(0),word(0)].concat(),
        [word(64),word(96),word(32),word(0)].concat(),
        [word(64),word(96),word(0),word(0),word(0)].concat(),
        dirty,
    ] {
        run(&format!("(bytes a,bytes b)=(bytes,bytes).decode({});halt concat(a,b);",literal(&raw)),
            &[], &[(0,Reverted(vec![]))]);
    }
}
