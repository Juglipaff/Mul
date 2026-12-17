use super::*;
use ethabi::{Token,ParamType,encode,short_signature};

const API: &str = r#"[
    {"type":"function","name":"get","stateMutability":"view","inputs":[{"type":"uint256"}],"outputs":[{"type":"uint256"}]},
    {"type":"function","name":"get","stateMutability":"view","inputs":[{"type":"address"}],"outputs":[{"type":"bool"}]},
    {"type":"function","name":"put","stateMutability":"nonpayable","inputs":[{"type":"uint256"},{"type":"bytes"}],"outputs":[{"type":"bool"},{"type":"bytes"}]},
    {"type":"error","name":"Denied","inputs":[{"type":"uint256"}]}
]"#;

fn api(body: &str,expected: Outcome) {
    let src=format!("import api from 'api.json';{body}");
    let code=linked(&src,&[("api.json",API)]);
    assert_eq!(execute(&code,9),expected,"{src}");
}

#[test]
fn overloaded_selectors_and_arguments_sent_in_order() {
    let a=short_signature("get",&[ParamType::Uint(256)]);
    let b=short_signature("get",&[ParamType::Address]);
    let payload=[a.to_vec(),word(9),b.to_vec(),vec![0;12],runtime::USER.to_vec()].concat();
    api(&format!("address t={};(bool a,bytes x)=call(t,0,api.get(uint256).encode(callvalue()));
        (bool b,bytes y)=call(t,0,api.get(address).encode(caller()));if(!a||!b){{revert;}}halt concat(x,y);",literal(&runtime::ECHO)),
        Returned(bytes(&payload)));
}

#[test]
fn dynamic_calldata_has_selector_relative_head_and_exact_padding() {
    let sig=short_signature("put",&[ParamType::Uint(256),ParamType::Bytes]);
    for n in [0,1,20,31,32,33,63,64,65,256] {
        let data=patterned(n);
        let raw=[sig.to_vec(),encode(&[Token::Uint(9.into()),Token::Bytes(data.clone())])].concat();
        api(&format!("bytes b={};(bool ok,bytes x)=call({},0,api.put(uint256,bytes).encode(callvalue(),b));halt x;",
            literal(&data),literal(&runtime::ECHO)),Returned(bytes(&raw)));
    }
}

#[test]
fn imported_word_return_requires_exact_width() {
    let body="if(!ok){revert 'call';}halt api.get(uint256).decode(ret);";
    api(&reply(&word(99),true,body),Returned(word(99)));
    for n in [0,1,20,31,33,36,64] {
        api(&reply(&vec![0;n],true,body),Reverted(vec![]));
    }
}

#[test]
fn call_success_and_abi_boolean_are_independent() {
    let body="if(!ok){revert 'call';}bool flag=api.get(address).decode(ret);halt flag;";
    for v in [0,1,2,256] {
        let expected=if v<2 {Returned(vec![v as u8])} else {Reverted(vec![])};
        api(&reply(&word(v),true,body),expected);
    }
}

#[test]
fn dynamic_output_rejects_bad_offset_dirty_padding_and_trailing_words() {
    let body="if(!ok){revert 'call';}(bool flag,bytes x)=api.put(uint256,bytes).decode(ret);halt concat(bytes(flag),x);";
    let raw=encode(&[Token::Bool(false),Token::Bytes(b"abc".to_vec())]);
    api(&reply(&raw,true,body),packet(false,b"abc"));
    let mut offset=raw.clone();
    offset[63]=96;
    let mut dirty=raw.clone();
    dirty[127]=1;
    for bad in [offset,dirty,raw[..127].to_vec(),[raw,word(0)].concat()] {
        api(&reply(&bad,true,body),Reverted(vec![]));
    }
}

#[test]
fn revert_payload_decoded_as_custom_error() {
    let sig=short_signature("Denied",&[ParamType::Uint(256)]);
    let body="if(ok){revert 'status';}halt api.Denied(uint256).decode(ret);";
    let mut raw=[sig.to_vec(),word(42)].concat();
    api(&reply(&raw,false,body),Returned(word(42)));
    raw[0]^=1;
    api(&reply(&raw,false,body),Reverted(vec![]));
}

#[test]
fn malformed_output_reverts_even_if_decoded_value_unused() {
    api(&reply(&word(2),true,"bool x=api.get(address).decode(ret);halt 7;"),Reverted(vec![]));
}

#[test]
fn failure_branch_can_forward_non_abi_error() {
    let body="if(!ok){revert ret;}halt api.get(uint256).decode(ret);";
    api(&reply(b"raw reason",false,body),Reverted(bytes(b"raw reason")));
}

#[test]
fn repeated_decode_survives_later_external_call() {
    let body=format!("uint n=api.get(uint256).decode(ret);call({},0,'later');uint m=api.get(uint256).decode(ret);halt n+m;",literal(&runtime::FAIL));
    api(&reply(&word(21),true,&body),Returned(word(42)));
}
