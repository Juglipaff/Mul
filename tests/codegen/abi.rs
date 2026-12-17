use super::*;
use ethabi::{Token, encode};

const TOKEN: &str = r#"[
    {"type":"function","name":"transfer","stateMutability":"nonpayable","inputs":[{"name":"to","type":"address"},{"name":"amount","type":"uint256"}],"outputs":[{"name":"ok","type":"bool"}]},
    {"type":"function","name":"read","stateMutability":"view","inputs":[],"outputs":[{"name":"n","type":"uint256"},{"name":"data","type":"bytes"}]},
    {"type":"function","name":"read","stateMutability":"view","inputs":[{"name":"who","type":"address"}],"outputs":[{"name":"n","type":"uint256"}]},
    {"type":"constructor","stateMutability":"nonpayable","inputs":[{"name":"n","type":"uint256"}]},
    {"type":"error","name":"Failed","inputs":[{"name":"code","type":"uint256"}]}
]"#;

fn token_program(body: &str) -> Vec<u8> {
    emit_with(&format!("import t from 'token.json'; {body}"), &[("token.json",TOKEN)])
}

fn encoded(expr: &str, value: u128, expected: &[Token]) {
    expect(&format!("halt {expr};"), value, Returned(bytes(&encode(expected))));
}

#[test]
fn selector_is_exactly_four_bytes() {
    let code = token_program("halt t.transfer(address,uint256).selector;");
    assert_eq!(execute(&code,0), Returned(bytes(&[0xa9,0x05,0x9c,0xbb])));
}

#[test]
fn function_prefix_and_arguments() {
    let code = token_program("halt t.transfer(address,uint256).encode(caller(),callvalue());");
    let mut expected = vec![0xa9,0x05,0x9c,0xbb];
    expected.extend(encode(&[Token::Address(runtime::USER.into()),Token::Uint(42.into())]));
    assert_eq!(execute(&code,42), Returned(bytes(&expected)));
}

#[test]
fn constructor_has_no_selector() {
    let code = token_program("halt t.constructor(uint256).encode(callvalue());");
    assert_eq!(execute(&code,9), Returned(bytes(&word(9))));
}

#[test]
fn custom_error_includes_selector() {
    let code = token_program("revert t.Failed(uint256).encode(callvalue());");
    let mut expected = Keccak256::digest(b"Failed(uint256)")[..4].to_vec();
    expected.extend(word(3));
    assert_eq!(execute(&code,3), Reverted(bytes(&expected)));
}

#[test]
fn overloaded_function_decodes_outputs_without_selector() {
    let raw = encode(&[Token::Uint(13.into()), Token::Bytes(vec![1,2,3])]);
    let program = token_program(&format!("(uint n,bytes data)=t.read().decode({});
        uint x=t.read(address).decode(bytes(callvalue())); halt n+x+len(data);", literal(&raw)));
    assert_eq!(execute(&program,7), Returned(word(23)));
}

#[test]
fn empty_tuple_has_no_payload() {
    encoded("().encode()",0,&[]);
}

#[test]
fn static_widths_padding_and_sign_extension() {
    encoded("(uint8,int8,bool,address,bytes3).encode(callvalue(),-7,true,self(),0x010203)",255,&[
        Token::Uint(255.into()), Token::Int(ethabi::Int::from_big_endian(&signed(-7))),
        Token::Bool(true), Token::Address(runtime::VM.into()), Token::FixedBytes(vec![1,2,3]),
    ]);
}

#[test]
fn dynamic_offsets_are_relative_to_tuple_start() {
    encoded("(bytes,uint256,string,bytes).encode(0x,callvalue(),'🦀',bytes(callvalue()))",73,&[
        Token::Bytes(vec![]),Token::Uint(73.into()),Token::String("🦀".into()),Token::Bytes(word(73)),
    ]);
}

#[test]
fn fixed_and_dynamic_arrays() {
    encoded("(uint256[2],bytes[]).encode([callvalue(),9],['a','bc'])",5,&[
        Token::FixedArray(vec![Token::Uint(5.into()), Token::Uint(9.into())]),
        Token::Array(vec![Token::Bytes(vec![97]), Token::Bytes(vec![98,99])]),
    ]);
}

#[test]
fn dynamic_struct_gets_single_slot_tuple_wrapper() {
    let source = "struct S {uint n; bytes data;} S s=S(callvalue(),'abc'); halt ((uint256,bytes)).encode(s);";
    let expected = encode(&[Token::Tuple(vec![Token::Uint(5.into()),Token::Bytes(b"abc".to_vec())])]);
    expect(source,5,Returned(bytes(&expected)));
}

#[test]
fn nested_dynamic_struct_array() {
    let source = "struct S {uint n; bytes data;} S[] xs=[S(1,'a'),S(callvalue(),'bc')]; halt ((uint256,bytes)[]).encode(xs);";
    let expected = encode(&[Token::Array(vec![
        Token::Tuple(vec![Token::Uint(1.into()),Token::Bytes(b"a".to_vec())]),
        Token::Tuple(vec![Token::Uint(2.into()),Token::Bytes(b"bc".to_vec())]),
    ])]);
    expect(source,2,Returned(bytes(&expected)));
}

#[test]
fn decode_nested_dynamic_elements() {
    let data = encode(&[Token::Array(vec![Token::Bytes(vec![1]),Token::Bytes(vec![2,3])])]);
    expect(&format!("bytes[] a=(bytes[]).decode({}); halt a[callvalue()];", literal(&data)),1,Returned(bytes(&[2,3])));
}

#[test]
fn decode_signed_and_fixed_bytes() {
    let data = encode(&[Token::Int(ethabi::Int::from_big_endian(&signed(-2))),Token::FixedBytes(vec![1,2])]);
    expect(&format!("(sint n,bytes b)=(int8,bytes2).decode({}); halt concat(bytes(n),b);",literal(&data)),0,
        Returned(bytes(&[signed(-2),vec![1,2]].concat())));
}

#[test]
fn dependent_encode_call_decode() {
    let source = format!("bytes input=(uint256,bytes).encode(callvalue(),'abc');
        (bool ok,bytes data)=call({},0,input); if(!ok){{revert data;}}
        (uint n,bytes b)=(uint256,bytes).decode(data); halt n+len(b);",literal(&runtime::ECHO));
    expect(&source,7,Returned(word(10)));
}

traps! {
    unsigned_width: "halt (uint8).encode(callvalue());", 256;
    signed_upper: "halt (int8).encode(sint(callvalue()));", 128;
    signed_lower: "halt (int8).encode(-sint(callvalue()));", 129;
    fixed_bytes_length: "halt (bytes2).encode(slice('abc',0,callvalue()));", 3;
    unsigned_decode_width: "uint n=(uint8).decode(bytes(callvalue())); halt n;", 256;
    signed_decode_extension: "sint n=(int8).decode(bytes(callvalue())); halt n;", 255;
    noncanonical_bool: "bool b=(bool).decode(bytes(callvalue())); halt b;", 2;
    truncated_head: "uint n=(uint256).decode(slice(bytes(callvalue()),0,callvalue())); halt n;", 31;
    offset_beyond_payload: "bytes b=(bytes).decode(bytes(callvalue())); halt b;", 4096;
    missing_dynamic_payload: "bytes b=(bytes).decode(concat(bytes(callvalue()),bytes(callvalue()))); halt b;", 32;
    oversized_dynamic_length: "bytes b=(bytes).decode(concat(bytes(32),bytes(callvalue()-1))); halt b;", 0;
}
