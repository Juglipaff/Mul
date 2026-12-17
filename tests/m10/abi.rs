use super::*;
use ethabi::{encode, Token};

pub(super) fn decode_bytes(raw: &[u8], expected: Outcome) {
    let source = format!("bytes raw={};bytes b=(bytes).decode(raw);halt b;",literal(raw));
    expect(&source,0,expected);
}

fn decode_pair(raw: &[u8], expected: Outcome) {
    let source = format!("bytes raw={};(bytes a,bytes b)=(bytes,bytes).decode(raw);halt concat(a,b);",literal(raw));
    expect(&source,0,expected);
}

#[test]
fn canonical_dynamic_payloads_decode() {
    for data in [vec![],vec![0],vec![255;31],vec![1;32],vec![2;33]] {
        decode_bytes(&encode(&[Token::Bytes(data.clone())]),Returned(bytes(&data)));
    }
}

#[test]
fn decoder_checks_complete_head_and_tail_before_narrowing_offsets() {
    for raw in [
        vec![], vec![0;31], word(32), [word(32),vec![255;32]].concat(),
        [vec![255;32],word(0)].concat(), [word(1u128<<32),word(0)].concat(),
        [word(32),word(1u128<<32)].concat(), [word(32),word(1),vec![1;31]].concat(),
        [word(0),word(0)].concat(), [word(33),vec![0;64]].concat(),
    ] {
        decode_bytes(&raw,Reverted(vec![]));
    }
}

#[test]
fn fixed_bytes_dirty_padding_reverts() {
    let mut raw = encode(&[Token::FixedBytes(vec![0xab,0xcd])]);
    raw[31] = 1;
    expect(&format!("bytes b=(bytes2).decode({});halt b;",literal(&raw)),0,Reverted(vec![]));
}

#[test]
fn address_high_bits_revert() {
    let mut raw = encode(&[Token::Address(runtime::USER.into())]);
    raw[0] = 1;
    expect(&format!("address a=(address).decode({});halt a;",literal(&raw)),0,Reverted(vec![]));
}

#[test]
fn nested_array_offsets_are_relative_to_element_head() {
    let mut raw = encode(&[Token::Array(vec![Token::Bytes(vec![1]),Token::Bytes(vec![2])])]);
    raw[64..96].copy_from_slice(&word(32));
    expect(&format!("bytes[] a=(bytes[]).decode({});halt a;",literal(&raw)),0,Reverted(vec![]));
}

#[test]
fn huge_dynamic_array_count_reverts_before_allocation() {
    let raw = [word(32),vec![255;32]].concat();
    expect(&format!("uint[] a=(uint256[]).decode({});halt a;",literal(&raw)),0,Reverted(vec![]));
}

mod canonical_policy {
    use super::*;

    #[test]
    fn dynamic_bytes_reject_nonzero_right_padding() {
        let mut raw = encode(&[Token::Bytes(vec![7])]);
        raw[95] = 1;
        decode_bytes(&raw,Reverted(vec![]));
    }

    #[test]
    fn string_rejects_nonzero_right_padding() {
        let mut raw = encode(&[Token::String("a".into())]);
        raw[65] = 255;
        expect(&format!("bytes s=(string).decode({});halt s;",literal(&raw)),0,Reverted(vec![]));
    }

    #[test]
    fn trailing_full_word_is_not_part_of_tuple() {
        let mut raw = encode(&[Token::Bytes(vec![9])]);
        raw.extend(word(0));
        decode_bytes(&raw,Reverted(vec![]));
    }

    #[test]
    fn gap_before_tail_is_rejected() {
        decode_bytes(&[word(64),word(0),word(0)].concat(),Reverted(vec![]));
    }

    #[test]
    fn aliased_tails_are_rejected() {
        decode_pair(&[word(64),word(64),word(0)].concat(),Reverted(vec![]));
    }

    #[test]
    fn partially_overlapping_tails_are_rejected() {
        decode_pair(&[word(64),word(96),word(32),word(0)].concat(),Reverted(vec![]));
    }

    #[test]
    fn out_of_order_tails_are_rejected() {
        decode_pair(&[word(96),word(64),word(0),word(0)].concat(),Reverted(vec![]));
    }
}

fn invalid_abi(data: &str) {
    let source = "import t from 'api.json'; halt;";
    let files = BTreeMap::from([("api.json".to_string(),data.to_string())]);
    let err = sema::analyze(&program(source),"main.mul",&files).unwrap_err();
    assert_eq!(err.kind,sema::ErrorKind::InvalidAbi,"{data}");
}

macro_rules! malformed {
    ($($name:ident: $item:literal),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                invalid_abi(concat!("[",$item,"]"));
            }
        )+
    };
}

malformed! {
    invalid_mutability: r#"{"type":"function","name":"f","stateMutability":"sometimes","inputs":[],"outputs":[]}"#,
    missing_mutability: r#"{"type":"function","name":"f","inputs":[],"outputs":[]}"#,
    empty_function_name: r#"{"type":"function","name":"","stateMutability":"view","inputs":[],"outputs":[]}"#,
    invalid_slot_name_type: r#"{"type":"function","name":"f","stateMutability":"view","inputs":[{"type":"uint256","name":42}],"outputs":[]}"#,
    missing_tuple_components: r#"{"type":"error","name":"Oops","inputs":[{"type":"tuple[]","name":"a"}]}"#,
    invalid_nested_width: r#"{"type":"error","name":"Oops","inputs":[{"type":"tuple","components":[{"name":"x","type":"uint9"}]}]}"#,
    malformed_array_suffix: r#"{"type":"error","name":"Oops","inputs":[{"type":"uint256[bad]"}]}"#,
    invalid_receive_mutability: r#"{"type":"receive","stateMutability":"nonpayable"}"#,
    invalid_constructor_mutability: r#"{"type":"constructor","stateMutability":"view","inputs":[]}"#,
    invalid_event_indexed: r#"{"type":"event","name":"Changed","anonymous":false,"inputs":[{"type":"bool","name":"ok","indexed":5}]}"#,
    invalid_event_anonymous: r#"{"type":"event","name":"Changed","anonymous":1,"inputs":[]}"#,
}

#[test]
fn imported_struct_expansion_matches_tuple_signature_and_independent_encoder() {
    let abi = r#"[{"type":"function","name":"submit","stateMutability":"nonpayable","inputs":[{"type":"tuple[]","name":"xs","components":[{"type":"uint256","name":"id"},{"type":"bytes","name":"data"}]}],"outputs":[]}]"#;
    let imports = [("api.json",abi),("types.mul","export struct Row {uint id;bytes data;}")];
    let mut expected = ethabi::short_signature("submit",&[ethabi::ParamType::Array(Box::new(
        ethabi::ParamType::Tuple(vec![ethabi::ParamType::Uint(256),ethabi::ParamType::Bytes])
    ))]).to_vec();
    expected.extend(encode(&[Token::Array(vec![Token::Tuple(vec![
        Token::Uint(42.into()),Token::Bytes(b"hi".to_vec())
    ])])]));
    for signature in ["types.Row[]","(uint256,bytes)[]"] {
        let source = format!("import t from 'api.json';import types from 'types.mul';
            types.Row[] xs=[types.Row(callvalue(),'hi')];halt t.submit({signature}).encode(xs);");
        super::pipeline::linked(&source,&imports,42,Returned(bytes(&expected)));
    }
}

#[test]
fn error_decode_rejects_wrong_selector() {
    let abi = r#"[{"type":"error","name":"Failed","inputs":[{"name":"n","type":"uint256"}]}]"#;
    let imports = [("e.json",abi)];
    let selector = ethabi::short_signature("Failed",&[ethabi::ParamType::Uint(256)]);
    let mut raw = [selector.to_vec(),word(5)].concat();
    for valid in [true,false] {
        let source = format!("import e from 'e.json';uint n=e.Failed(uint256).decode({});halt n;",literal(&raw));
        let expected = if valid { Returned(word(5)) } else { Reverted(vec![]) };
        assert_eq!(execute(&emit(&source,&imports),0),expected);
        raw[0] ^= 1;
    }
}

#[test]
fn duplicate_canonical_inputs_cannot_be_resolved_by_output_type_or_order() {
    let a = r#"{"type":"function","name":"get","stateMutability":"view","inputs":[{"name":"x","type":"uint"}],"outputs":[{"name":"a","type":"bool"}]}"#;
    let b = r#"{"type":"function","name":"get","stateMutability":"view","inputs":[{"name":"y","type":"uint256"}],"outputs":[{"name":"b","type":"uint256"}]}"#;
    for data in [format!("[{a},{b}]"), format!("[{b},{a}]")] {
        let files = BTreeMap::from([("api.json".to_string(), data)]);
        for body in [
            "halt t.get(uint256).selector;",
            "halt t.get(uint256).encode(3);",
            "bool ok=t.get(uint256).decode(bytes(callvalue()));halt ok;",
        ] {
            let source = format!("import t from 'api.json';{body}");
            let err = sema::analyze(&program(&source), "main.mul", &files).unwrap_err();
            assert_eq!(err.kind, sema::ErrorKind::AmbiguousOverload, "{source}: {err}");
        }
    }
}

#[test]
fn explicit_signature_selects_correct_outputs_in_either_document_order() {
    let small = r#"{"type":"function","name":"get","stateMutability":"view","inputs":[{"name":"x","type":"uint8"}],"outputs":[{"name":"a","type":"bool"}]}"#;
    let large = r#"{"type":"function","name":"get","stateMutability":"view","inputs":[{"name":"x","type":"uint256"}],"outputs":[{"name":"b","type":"uint256"}]}"#;
    for data in [format!("[{small},{large}]"), format!("[{large},{small}]")] {
        let imports = [("api.json", data.as_str())];
        super::pipeline::linked("import t from 'api.json';
            uint n=t.get(uint256).decode(bytes(callvalue()));
            bool ok=t.get(uint8).decode(bytes(uint(1)));
            if(ok){halt n;}revert;", &imports, 999, Returned(word(999)));
        let mut expected = ethabi::short_signature("get", &[ethabi::ParamType::Uint(8)]).to_vec();
        expected.extend(word(7));
        super::pipeline::linked("import t from 'api.json';halt t.get(uint8).encode(callvalue());",
            &imports, 7, Returned(bytes(&expected)));
    }
}

#[test]
fn same_signature_in_separate_abi_namespaces_keeps_distinct_outputs() {
    let imports = [
        ("a.json", r#"[{"type":"function","name":"get","stateMutability":"view","inputs":[],"outputs":[{"name":"a","type":"bool"}]}]"#),
        ("b.json", r#"[{"type":"function","name":"get","stateMutability":"view","inputs":[],"outputs":[{"name":"b","type":"uint256"}]}]"#),
    ];
    super::pipeline::linked("import a from 'a.json';import b from 'b.json';
        bool flag=a.get().decode(bytes(uint(1))); uint n=b.get().decode(bytes(callvalue()));
        if(flag){halt n;}revert;", &imports, 777, Returned(word(777)));
}
