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
fn imported_word_in_arithmetic() {
    for ok in [true,false] {
        let body="uint x=api.get(uint256).decode(ret);halt x*10+uint(ok);";
        api(&reply(&word(7),ok,body),Returned(word(70+u128::from(ok))));
        for width in [0,1,20,31,33,36,64] {
            api(&reply(&vec![0;width],ok,body),Reverted(vec![]));
        }
    }
}

#[test]
fn imported_boolean_remains_canonical_when_used_as_guard() {
    for n in [0,1,2,255,256,1u128<<127] {
        let expected=if n<=1 {Returned(word(7+n))} else {Reverted(vec![])};
        api(&reply(&word(n),true,"bool flag=api.get(address).decode(ret);
            uint score=7;if(flag){score=score+1;}halt score;"),expected);
    }
}

#[test]
fn malformed_success_reverts_but_failed_call_takes_error_path() {
    let body="if(!ok){revert ret;}uint n=api.get(uint256).decode(ret);halt n+1;";
    api(&reply(b"bad",false,body),Reverted(bytes(b"bad")));
    api(&reply(b"bad",true,body),Reverted(vec![]));
}

#[test]
fn dynamic_tail_validated_even_when_only_static_field_used() {
    let body="(bool flag,bytes data)=api.put(uint256,bytes).decode(ret);halt uint(flag)+uint(ok);";
    let wire=encode(&[Token::Bool(true),Token::Bytes(b"abc".to_vec())]);
    api(&reply(&wire,true,body),Returned(word(2)));
    let mut offset=wire.clone();
    offset[63]=96;
    let mut padding=wire.clone();
    padding[127]=1;
    for bad in [offset,padding,wire[..127].to_vec(),[wire,word(0)].concat()] {
        api(&reply(&bad,true,body),Reverted(vec![]));
    }
}

#[test]
fn unused_invalid_static_field_rejected_when_only_length_used() {
    let wire=encode(&[Token::Uint(2u64.into()),Token::Bytes(b"abc".to_vec())]);
    api(&reply(&wire,true,"(bool flag,bytes data)=api.put(uint256,bytes).decode(ret);
        halt len(data)+uint(ok);"),Reverted(vec![]));
}

#[test]
fn error_selector_and_exact_body_required_on_failure() {
    let mut raw=short_signature("Denied",&[ParamType::Uint(256)]).to_vec();
    raw.extend(word(13));
    let body="if(ok){halt 0;}uint reason=api.Denied(uint256).decode(ret);halt reason+1;";
    api(&reply(&raw,false,body),Returned(word(14)));
    api(&reply(&[raw.clone(),word(0)].concat(),false,body),Reverted(vec![]));
    raw[0]^=1;
    api(&reply(&raw,false,body),Reverted(vec![]));
}

#[test]
fn narrow_word_checks_cannot_be_shared_across_signedness() {
    let body="uint x=(uint8).decode(ret);sint y=(int8).decode(ret);halt x+uint(y);";
    run(&call(&word(127),true,body),&[(0,Returned(word(254)))]);
    run(&call(&word(128),true,body),&[(0,Reverted(vec![]))]);
    run(&call(&word(255),true,body),&[(0,Reverted(vec![]))]);
}

#[test]
fn raw_cast_does_not_prove_abi_validity() {
    let body="uint raw=uint(ret);if(callvalue()==0){halt raw+1;}
        bool b=(bool).decode(ret);halt uint(b);";
    run(&call(&word(2),true,body),&[(0,Returned(word(3))),(1,Reverted(vec![]))]);
}

#[test]
fn unused_decode_cannot_erase_validation() {
    let src=call(&word(256),true,"uint ignored=(uint8).decode(ret);halt len(ret)+uint(ok);");
    run(&src,&[(0,Reverted(vec![]))]);
}

#[test]
fn repeated_decode_after_another_call_still_observes_first_word() {
    let body=format!("uint a=api.get(uint256).decode(ret);(bool good,bytes other)=call({},0,bytes(a+1));
        uint b=api.get(uint256).decode(ret);halt a*100+b*10+uint(other);",literal(&runtime::ECHO));
    api(&reply(&word(4),true,&body),Returned(word(445)));
}
