use super::*;
use ethabi::{ParamType, Token, encode, short_signature};
use sha3::{Digest, Keccak256};

const API: &str = r#"[
    {"type":"constructor","stateMutability":"nonpayable","inputs":[{"type":"uint256"},{"type":"bytes"}]},
    {"type":"function","name":"store","stateMutability":"nonpayable","inputs":[{"type":"uint256"},{"type":"bytes"}],"outputs":[{"type":"bool"},{"type":"bytes"}]},
    {"type":"function","name":"store","stateMutability":"nonpayable","inputs":[{"type":"address"}],"outputs":[{"type":"uint256"}]},
    {"type":"function","name":"ping","stateMutability":"view","inputs":[],"outputs":[]},
    {"type":"error","name":"Denied","inputs":[{"type":"uint256"},{"type":"bytes"}]}
]"#;

fn api(body: &str, expected: Outcome) {
    let source = format!("import t from 'api.json';{body}");
    let code = linked(&source,&[("api.json",API)]);
    assert_eq!(execute(&code,7),expected,"{body}");
}

fn message(name: &str) -> Vec<u8> {
    let sig = short_signature(name,&[ParamType::Uint(256),ParamType::Bytes]);
    [sig.to_vec(),encode(&[uint(7),blob(b"abc")])].concat()
}

#[test]
fn selector_is_outside_dynamic_offset_base() {
    api("halt t.store(uint256,bytes).encode(callvalue(),'abc');",Returned(bytes(&message("store"))));
    api("halt t.constructor(uint256,bytes).encode(callvalue(),'abc');",encoded(&[uint(7),blob(b"abc")]));
    api("revert t.Denied(uint256,bytes).encode(callvalue(),'abc');",Reverted(bytes(&message("Denied"))));
}

#[test]
fn zero_arguments_emit_only_selector() {
    api("halt t.ping().encode();",Returned(bytes(&short_signature("ping",&[]))));
}

#[test]
fn overload_retains_input_and_output_types() {
    let sig = short_signature("store",&[ParamType::Address]);
    let args = encode(&[Token::Address(runtime::USER.into())]);
    api("halt t.store(address).encode(caller());",Returned(bytes(&[sig.to_vec(),args].concat())));
    api("halt t.store(address).decode(bytes(callvalue()));",Returned(word(7)));
}

#[test]
fn error_requires_exact_selector_and_body() {
    let raw = message("Denied");
    let check = |data: &[u8], expected| api(&format!(
        "(uint n,bytes b)=t.Denied(uint256,bytes).decode({});halt concat(b,bytes(n));",literal(data)),expected);
    check(&raw,Returned(bytes(&[b"abc".to_vec(),word(7)].concat())));
    for bad in [message("store"),raw[4..].to_vec(),raw[..3].to_vec(),raw[..raw.len()-1].to_vec(),
        [raw.clone(),word(0)].concat(),[raw[..4].to_vec(),replace_word(&raw[4..],1,68)].concat()] {
        check(&bad,Reverted(vec![]));
    }
}

#[test]
fn function_returns_have_no_selector_even_when_inputs_match_layout() {
    let raw = encode(&[Token::Bool(true),blob(b"yes")]);
    let check = |data: &[u8], expected| api(&format!(
        "(bool ok,bytes b)=t.store(uint256,bytes).decode({});if(!ok){{revert 'false';}}halt b;",literal(data)),expected);
    check(&raw,Returned(bytes(b"yes")));
    check(&[message("store")[..4].to_vec(),raw.clone()].concat(),Reverted(vec![]));
    check(&replace_word(&raw,0,2),Reverted(vec![]));
    check(&[raw,word(0)].concat(),Reverted(vec![]));
}

#[test]
fn external_call_and_revert_data_keep_exact_calldata() {
    for (target,success) in [(runtime::ECHO,true),(runtime::FAIL,false)] {
        api(&format!("(bool ok,bytes b)=call({},0,t.store(uint256,bytes).encode(callvalue(),'abc'));
            if(ok!={success}){{revert 'status';}}halt b;",literal(&target)),Returned(bytes(&message("store"))));
    }
}

cases! {
    arguments_evaluated_once_in_source_order: &counter("halt (uint256,bytes,uint256).encode(tick(),bytes(tick()),tick());"), 0 =>
        encoded(&[uint(1),blob(&word(2)),uint(3)]);
    discarded_encode_preserves_calls: &counter("bytes unused=(uint256,bytes).encode(tick(),bytes(tick()));halt tick();"), 0 => Returned(word(3));
    decoder_input_evaluated_once: &counter("uint n=(uint256).decode(bytes(tick()));halt n*10+tick();"), 0 => Returned(word(12));
    length_still_checks_width: "halt len((uint8).encode(callvalue()));", 256 => Reverted(vec![]);
    dead_tail_still_checked: "(uint n,bool ok)=(uint256,bool).decode(concat(bytes(uint(1)),bytes(callvalue())));halt n;", 2 => Reverted(vec![]);
    dead_decode_still_checks_size: "uint n=(uint256).decode(0x01);halt 7;", 0 => Reverted(vec![]);
    skipped_encode_has_no_side_effects: &counter("if(callvalue()!=0&&len((uint8).encode(tick()+256))>0){halt 0;}halt tick();"), 0 => Returned(word(1));
    argument_revert_bubbles: "fn bad()->bytes{revert 'bad';}halt (uint256,bytes).encode(callvalue(),bad());", 4 => Reverted(bytes(b"bad"));
    hash_excludes_length_prefix: "halt keccak((bytes,uint256).encode('abc',callvalue()));", 71 =>
        Returned(bytes(&Keccak256::digest(encode(&[blob(b"abc"),uint(71)]))));
    loop_preserves_previous_tails: "bytes out=0x;uint i=0;while{if(i==callvalue()){break;}
        out=concat(out,(uint256,bytes).encode(i,slice('abc',0,i)));i=i+1;}halt out;", 4 =>
        Returned(bytes(&(0..4usize).flat_map(|i| encode(&[uint(i as u128),blob(&b"abc"[..i])])).collect::<Vec<_>>()));
}
