#[path = "common/runtime.rs"]
mod runtime;
#[path = "common/analysis.rs"]
mod support;

use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};
use support::{checked, literal, word};

fn bytes(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(),data.to_vec()].concat()
}

fn compile(source: &str) -> Vec<u8> {
    mulc::compile(source).unwrap_or_else(|e| panic!("rejected {source}: {e:#}"))
}

fn linked(source: &str, imports: &[(&str,&str)]) -> Vec<u8> {
    mulc::codegen::generate_typed(&checked(source,imports)).expect("emit imported program")
}

fn run(source: &str, cases: &[(u128,Outcome)]) {
    let expanded = source.replace("$echo",&literal(&runtime::ECHO))
        .replace("$fail",&literal(&runtime::FAIL))
        .replace("$counter",&literal(&runtime::COUNTER));
    let code = compile(&expanded);
    for (value,expected) in cases {
        assert_eq!(&execute(&code,*value),expected,"{source} with callvalue={value}");
    }
}

fn counter(body: &str) -> String {
    format!("fn tick()->uint{{
        (bool ok,bytes data)=call({},0,0x);
        if(!ok){{revert 'counter';}}
        return uint(data);
    }} {body}",literal(&runtime::COUNTER))
}

macro_rules! cases {
    ($($name:ident: $source:expr, $value:expr => $result:expr;)+) => {$(
        #[test]
        fn $name() {
            run($source,&[($value,$result)]);
        }
    )+};
}

fn code_returning(data: &[u8], success: bool) -> Vec<u8> {
    let [hi,lo]=u16::try_from(data.len()).unwrap().to_be_bytes();
    let exit=if success {0xf3} else {0xfd};
    let mut code=vec![0x61,hi,lo,0x60,12,0x5f,0x39,0x61,hi,lo,0x5f,exit];
    code.extend(data);
    code
}

fn deploy(code: &[u8]) -> String {
    format!("bytes init={};(bool installed,address target)=create(0,init);if(!installed){{revert 'fixture';}}",
        literal(&code_returning(code,true)))
}

fn reply(data: &[u8], success: bool, body: &str) -> String {
    format!("{}(bool ok,bytes ret)=call(target,0,0x12345678);{body}",deploy(&code_returning(data,success)))
}

fn patterned(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i*73+19) as u8).collect()
}

fn payload(data: &[u8]) -> String {
    if data.len()==20 {
        format!("slice({}00,0,20)",literal(data))
    } else {
        literal(data)
    }
}

fn destination(success: bool) -> &'static str {
    if success { "$echo" } else { "$fail" }
}

fn call(data: &[u8], success: bool, body: &str) -> String {
    format!("bytes input={};(bool ok,bytes ret)=call({},0,input);{body}",
        payload(data),destination(success))
}

mod behavior {
    use super::*;
    use sha3::{Digest,Keccak256};

    cases! {
        status_drives_branch: "(bool ok,bytes r)=call($echo,0,'abc');uint x=callvalue();
        if(ok){x=x+4;}else{x=x+7;}halt x*3;", 2 => Returned(word(18));
        failure_is_false_even_with_data: "(bool ok,bytes r)=call($fail,0,'abc');uint x=callvalue();
        if(!ok){x=x+7;}halt x*3;", 2 => Returned(word(27));
        success_with_empty_data: "(bool ok,bytes r)=call($echo,0,0x);uint n=len(r);
        if(ok&&n==0){halt callvalue()+1;}revert;", 9 => Returned(word(10));
        empty_failure_guard: "(bool ok,bytes r)=call($fail,0,0x);uint n=len(r);
        if(!ok&&n==0){revert 'empty';}halt n;", 0 => Reverted(bytes(b"empty"));
        length_survives_second_call: "(bool a,bytes x)=call($fail,0,'first');uint n=len(x);
        (bool b,bytes y)=call($echo,0,'hi');halt n*100+len(x)*10+len(y);", 0 => Returned(word(552));
        mixed_metadata: "(bool a,bytes x)=call($fail,0,'ab');(bool b,bytes y)=call($echo,0,'xyz');
        halt uint(a)*1000+len(x)*100+uint(b)*10+len(y);", 0 => Returned(word(213));
        first_status_used_after_second_failure: "(bool a,bytes x)=call($echo,0,'a');
        (bool b,bytes y)=call($fail,0,0x);if(a&&!b){halt 17;}revert;", 0 => Returned(word(17));
        status_alias_survives_reassignment: "(bool ok,bytes r)=call($fail,0,bytes(callvalue()));
        bool original=ok;ok=true;halt uint(original)*10+uint(ok);", 1 => Returned(word(1));
        response_rebound_before_cast: "(bool ok,bytes r)=call($echo,0,'tiny');
        uint n=len(r);r=bytes(callvalue());halt uint(r)+n;", 9 => Returned(word(13));
        alias_keeps_original_payload: "(bool ok,bytes r)=call($echo,0,'first');
        bytes saved=r;r=concat('a','b');halt concat(saved,r);", 0 => Returned(bytes(b"firstab"));
        full_alias_after_metadata: "(bool ok,bytes r)=call($fail,0,'error');uint n=len(r);
        bytes saved=r;r='next';if(!ok&&n==5){revert saved;}halt r;", 0 => Reverted(bytes(b"error"));
        same_word_consumed_twice: "(bool ok,bytes r)=call($echo,0,bytes(callvalue()));
        uint a=uint(r);uint b=uint(r);halt a*b+len(r);", 7 => Returned(word(81));
        word_on_revert_path: "(bool ok,bytes r)=call($fail,0,bytes(callvalue()));
        if(ok){revert;}uint reason=uint(r);halt reason+7;", 11 => Returned(word(18));
        signed_word_keeps_sign: "(bool ok,bytes r)=call($echo,0,bytes(-sint(callvalue())));
        sint x=sint(r);if(x<0){halt uint(-x)+1;}halt 0;", 31 => Returned(word(32));
        high_bit_word: "(bool ok,bytes r)=call($echo,0,bytes(uint(1)<<255));
        uint x=uint(r);halt (x>>255)+uint(ok);", 0 => Returned(word(2));
        one_byte_cast_is_nonzero: "(bool ok,bytes r)=call($fail,0,0xff);bool flag=bool(r);
        halt uint(flag)*10+uint(ok);", 0 => Returned(word(10));
        address_width: "(bool ok,bytes r)=call($echo,0,bytes(caller()));address a=address(r);
        if(a==caller()){halt len(r);}revert;", 0 => Returned(word(20));
        short_circuit_or: "(bool ok,bytes r)=call($fail,0,'short');
        if(!ok||uint(r)>0){halt 9;}revert;", 0 => Returned(word(9));
        short_circuit_and: "(bool ok,bytes r)=call($fail,0,'short');
        if(ok&&uint(r)>0){revert;}halt len(r)+1;", 0 => Returned(word(6));
        required_rhs_checks_width: "(bool ok,bytes r)=call($echo,0,'short');
        if(ok&&uint(r)>0){halt 1;}halt 0;", 0 => Reverted(vec![]);
        discarded_cast_still_traps: "(bool ok,bytes r)=call($echo,0,'short');
        uint x=uint(r);halt uint(ok)+1;", 0 => Reverted(vec![]);
        guard_precedes_bad_width: "(bool ok,bytes r)=call($fail,0,'bad');
        if(!ok){revert 'downstream';}uint x=uint(r);halt x+1;", 0 => Reverted(bytes(b"downstream"));
        later_consumer_needs_original: "(bool ok,bytes r)=call($echo,0,'abc');
        uint n=len(r);bytes b=concat('!',r);halt concat(b,bytes(n));", 0 =>
            Returned(bytes(&[b"!abc".to_vec(),word(3)].concat()));
        payload_saved_in_struct: "struct Result {bool success;bytes data;}
        (bool ok,bytes r)=call($fail,0,'why');Result s=Result(ok,r);r='gone';ok=true;
        halt concat(bytes(s.success),s.data);", 0 => Returned(bytes(b"\0why"));
        payload_saved_in_array: "bytes[] xs=bytes[]();uint i=0;while{if(i==4){break;}
        (bool ok,bytes b)=call($echo,0,bytes(i));if(ok){push(xs,b);}i=i+1;}
        halt uint(xs[1])*10+uint(xs[3]);", 0 => Returned(word(13));
        disjoint_reply_names: "bytes saved=0x;
        {(bool ok,bytes r)=call($echo,0,'outer');if(!ok){revert;}saved=r;}
        {(bool ok,bytes r)=call($fail,0,'inner!');if(ok||len(r)!=6){revert;}}
        halt concat(saved,'!');", 0 => Returned(bytes(b"outer!"));
        checked_helper: "fn read(address t,uint n)->uint{(bool ok,bytes r)=call(t,0,bytes(n));
        if(!ok){revert r;}return uint(r)+1;}halt read($echo,callvalue())*2;", 6 => Returned(word(14));
        helper_returns_metadata: "fn ask(address t,bytes data)->(bool good,uint size){
        (bool ok,bytes r)=call(t,0,data);return (ok,len(r));}
        (bool a,uint n)=ask($fail,'abc');(bool b,uint m)=ask($echo,'x');
        halt uint(a)*1000+n*100+uint(b)*10+m;", 0 => Returned(word(311));
        partial_tuple_use: "fn ask()->(bool good,bytes data){(bool ok,bytes r)=call($echo,0,'abc');return (ok,r);}
        (bool a,bytes x)=ask();uint n=len(x);halt n*n;", 0 => Returned(word(9));
        nested_subexpression: "(bool ok,bytes r)=call($echo,0,bytes(callvalue()));
        uint[] xs=[2,4,6];halt xs[uint(r)%3]+len(r);", 4 => Returned(word(36));
    }

    #[test]
    fn path_selects_metadata_word_or_payload() {
        let src=call(b"abc",true,"if(callvalue()==0){halt len(ret)+1;}
        if(callvalue()==1){halt uint(ret)+1;}halt concat(ret,'!');");
        run(&src,&[(0,Returned(word(4))),(1,Reverted(vec![])),(2,Returned(bytes(b"abc!")))]);
    }

    #[test]
    fn branch_join_can_change_response_representation() {
        let src=call(b"x",false,"if(callvalue()!=0){ret=bytes(callvalue());ok=true;}
        if(ok){halt uint(ret)+len(ret);}halt len(ret);");
        run(&src,&[(0,Returned(word(1))),(7,Returned(word(39)))]);
    }

    #[test]
    fn conditional_escape_after_word_and_hash() {
        let data=patterned(32);
        let src=call(&data,true,"uint x=uint(ret);bytes digest=keccak(ret);
        if(callvalue()==0){halt concat(digest,bytes(x));}revert ret;");
        let digest=Keccak256::digest(&data).to_vec();
        run(&src,&[(0,Returned(bytes(&[digest,data.clone()].concat()))),(1,Reverted(bytes(&data)))]);
    }

    #[test]
    fn independent_reply_length_boundaries() {
        for n in [0,1,4,19,20,21,31,32,33,63,64,65,255,256,257,1023,1024,4096] {
            for ok in [false,true] {
                let src=reply(&patterned(n),ok,"uint n=len(ret);halt n*2+uint(ok);");
                run(&src,&[(0,Returned(word(2*n as u128+u128::from(ok))))]);
            }
        }
    }

    #[test]
    fn delayed_cast_uses_exact_runtime_size() {
        for n in [0,1,19,20,21,31,32,33,63,64,65] {
            for (ty,width) in [("uint",32),("sint",32),("address",20),("bool",1)] {
                let src=call(&vec![0;n],true,&format!("if(callvalue()==0){{halt len(ret);}}
                {ty} x={ty}(ret);halt uint(x)+7;"));
                let expected=if n==width {Returned(word(7))} else {Reverted(vec![])};
                run(&src,&[(0,Returned(word(n as u128))),(1,expected)]);
            }
        }
    }
}

mod effects {
    use super::*;

    cases! {
        repeated_status_use_calls_once: &counter("(bool ok,bytes b)=call($counter,0,0x);
        if(ok&&ok){halt tick()*10+uint(ok);}revert;"), 0 => Returned(word(21));
        repeated_length_use_calls_once: &counter("(bool ok,bytes b)=call($counter,0,0x);
        uint x=len(b);halt x+len(b)+tick();"), 0 => Returned(word(66));
        repeated_word_use_calls_once: &counter("(bool ok,bytes b)=call($counter,0,0x);
        uint x=uint(b);uint y=tick();halt x*100+y*10+uint(b);"), 0 => Returned(word(121));
        dead_after_reassignment_still_called: &counter("(bool ok,bytes b)=call($counter,0,0x);
        ok=false;b='x';halt tick()*100+len(b)*10+uint(ok);"), 0 => Returned(word(210));
        order_across_metadata_and_payload: &counter("(bool a,bytes x)=call($counter,0,0x);uint n=len(x);
        (bool b,bytes y)=call($counter,0,0x);uint z=tick();
        halt n*1000+uint(y)*100+uint(x)*10+z;"), 0 => Returned(word(32213));
        call_before_condition: &counter("(bool ok,bytes b)=call($counter,0,0x);
        if(tick()==2){halt uint(b)+10;}revert;"), 0 => Returned(word(11));
        reply_used_only_on_untaken_path: &counter("(bool ok,bytes b)=call($counter,0,0x);
        if(callvalue()!=0){halt b;}halt tick();"), 0 => Returned(word(2));
        failure_data_after_success: &counter("(bool ok,bytes b)=call($fail,0,bytes(tick()));
        uint n=tick();if(ok){revert;}halt uint(b)*10+n;"), 0 => Returned(word(12));
        old_reply_as_new_calldata: &counter("(bool ok,bytes b)=call($counter,0,0x);
        (bool a,bytes x)=call($echo,0,concat(b,bytes(tick())));
        if(!ok||!a){revert;}halt concat(x,b);"), 0 => Returned(bytes(&[word(1),word(2),word(1)].concat()));
        response_as_next_target: "(bool ok,bytes raw)=call($echo,0,bytes($fail));
        (bool sent,bytes data)=call(address(raw),0,'oops');halt uint(ok)*100+uint(sent)*10+len(data);",
            0 => Returned(word(104));
        response_as_next_value: "(bool ok,bytes r)=call($echo,0,bytes(uint(3)));
        (bool sent,bytes data)=call($echo,uint(r),'x');if(!sent){revert;}halt balance(self())*10+len(data);",
            8 => Returned(word(51));
        failed_value_call_refunds_executor: "(bool ok,bytes r)=call($fail,callvalue(),'bad');
        uint afterFailure=balance(self());if(ok){revert;}halt afterFailure*10+len(r);", 6 => Returned(word(63));
        insufficient_funds_yield_empty_failure: "(bool ok,bytes b)=call($echo,callvalue()+1,'abcd');
        uint left=balance(self());halt uint(ok)*100+left*10+len(b);", 4 => Returned(word(40));
        new_call_each_iteration: &counter("uint total=0;uint i=0;while{if(i==5){break;}
        (bool ok,bytes b)=call($counter,0,0x);if(!ok){revert;}total=total*10+uint(b);i=i+1;}
        halt total*10+tick();"), 0 => Returned(word(123456));
        continue_keeps_effects: &counter("uint total=0;uint i=0;while{if(i==6){break;}
        (bool ok,bytes b)=call($counter,0,0x);i=i+1;if(i%2==0){continue;}total=total*10+uint(b);}
        halt total*10+tick();"), 0 => Returned(word(1357));
        break_keeps_selected_response: &counter("bytes selected=0x;while{
        (bool ok,bytes b)=call($counter,0,0x);if(uint(b)==3){selected=b;break;}}
        halt uint(selected)*10+tick();"), 0 => Returned(word(34));
        varying_width_per_iteration: "uint i=0;uint total=0;while{if(i==6){break;}
        (bool ok,bytes b)=call($echo,0,slice(bytes(i),0,i));if(ok){total=total+len(b);}i=i+1;}
        halt total;", 0 => Returned(word(15));
        late_bad_word_reverts: "uint i=0;uint total=0;while{if(i==6){break;}
        (bool ok,bytes b)=call($echo,0,slice(bytes(i),0,32-i/5));if(ok){total=total+uint(b);}i=i+1;}
        halt total;", 0 => Reverted(vec![]);
        delayed_trap_after_explicit_exit: "(bool ok,bytes x)=call($echo,0,'short');
        if(callvalue()==0){revert 'before';}halt uint(x)+1;", 0 => Reverted(bytes(b"before"));
        nested_helper_keeps_parent: "fn f(uint n)->uint{if(n==0){return 0;}
        (bool ok,bytes x)=call($counter,0,0x);uint child=f(n-1);if(!ok){revert;}return child*10+uint(x);}
        halt f(4);", 0 => Returned(word(4321));
    }

    #[test]
    fn late_branch_selects_failure_payload_or_success_word() {
        let src="address to=$echo;if(callvalue()==0){to=$fail;}
        (bool ok,bytes x)=call(to,0,bytes(callvalue()));(bool next,bytes y)=call($echo,0,'later');
        if(!ok){revert x;}halt uint(x)+len(y);";
        run(src,&[(0,Reverted(bytes(&word(0)))),(7,Returned(word(12)))]);
    }

    #[test]
    fn call_arguments_keep_source_order_on_status_path() {
        let src=counter("fn choose()->address{if(tick()==1){return $echo;}return $fail;}
        (bool ok,bytes r)=call(choose(),tick(),bytes(tick()));
        if(!ok){revert;}halt balance(self())*10+tick();");
        run(&src,&[(8,Returned(word(64)))]);
    }

    #[test]
    fn prior_and_current_loop_payloads_are_independent() {
        let src="bytes old=0x;bytes latest=0x;uint i=0;while{if(i==callvalue()){break;}
        (bool ok,bytes b)=call($echo,0,bytes(i));if(!ok){revert;}
        old=latest;latest=b;i=i+1;}halt concat(old,latest);";
        run(src,&[(0,Returned(bytes(&[]))),(1,Returned(bytes(&word(0)))),
            (16,Returned(bytes(&[word(14),word(15)].concat())))]);
    }
}

mod abi {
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
}

mod properties {
    use super::*;
    use proptest::prelude::*;
    use sha3::{Digest,Keccak256};
    use std::fmt::Write;

    fn data() -> impl Strategy<Value=Vec<u8>> {
        prop_oneof![
            0usize..257,
            prop::sample::select(vec![0usize,1,4,19,20,21,31,32,33,63,64,65,127,128,129,255,256,257]),
        ].prop_flat_map(|n|prop::collection::vec(any::<u8>(),n))
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases:32, max_shrink_iters:32, failure_persistence:None, ..Default::default() })]

        #[test]
        fn metadata_independent_of_calldata_and_status(input in data(), output in data(), ok in any::<bool>()) {
            let src=format!("{}bytes arg={};(bool sent,bytes b)=call(target,0,arg);
            uint n=len(b);uint x=n*2;if(sent){{x=x+1;}}halt x+len(arg)*1000;",
                deploy(&code_returning(&output,ok)),payload(&input));
            let expected=(input.len()*1000+output.len()*2) as u128+u128::from(ok);
            run(&src,&[(0,Returned(word(expected)))]);
        }

        #[test]
        fn width_check_only_when_word_needed(output in data(), ok in any::<bool>()) {
            let src=call(&output,ok,"if(!ok||callvalue()==0){halt len(ret)+1;}
            uint x=uint(ret);halt x^callvalue();");
            let meta=word(output.len() as u128+1);
            let expected=if !ok {Returned(meta.clone())} else if output.len()==32 {
                let mut changed=output.clone();
                changed[31]^=1;
                Returned(changed)
            } else {Reverted(vec![])};
            run(&src,&[(0,Returned(meta)),(1,expected)]);
        }

        #[test]
        fn every_word_bit_survives_abi_and_raw_consumers(w in any::<[u8;32]>(), ok in any::<bool>()) {
            let src=call(&w,ok,"uint a=uint(ret);uint b=(uint256).decode(ret);
            if(a!=b){revert;}halt concat(bytes(ok),bytes(~b));");
            let expected=[vec![u8::from(ok)],w.iter().map(|b|!*b).collect()].concat();
            run(&src,&[(0,Returned(bytes(&expected)))]);
        }

        #[test]
        fn canonical_boolean_is_stricter_than_raw_word(n in prop_oneof![Just(0u128),Just(1u128),2u128..10000]) {
            let src=call(&word(n),true,"if(callvalue()==0){halt uint(ret);}
            bool bit=(bool).decode(ret);halt uint(bit)+1;");
            let expected=if n<=1 {Returned(word(n+1))} else {Reverted(vec![])};
            run(&src,&[(0,Returned(word(n))),(1,expected)]);
        }

        #[test]
        fn deferred_consumption_after_intervening_calls(first in data(), second in data(),
            a in any::<bool>(), b in any::<bool>()) {
            let src=format!("bytes p={};bytes q={};(bool left,bytes x)=call({},0,p);
            uint n=len(x);(bool right,bytes y)=call({},0,q);
            if(callvalue()==0){{halt n*10000+len(y)*10+uint(left)*2+uint(right);}}
            halt concat(y,concat(x,bytes(n)));",payload(&first),payload(&second),destination(a),destination(b));
            let n=first.len() as u128;
            let score=n*10000+second.len() as u128*10+u128::from(a)*2+u128::from(b);
            run(&src,&[(0,Returned(word(score))),(1,Returned(bytes(&[second,first,word(n)].concat())))]);
        }

        #[test]
        fn alias_and_slice_keep_original_after_rebinding(raw in data(), new in data(), cut in any::<u16>()) {
            let start=usize::from(cut)%(raw.len()+1);
            let src=call(&raw,true,&format!("bytes saved=ret;uint n=len(saved);ret={};
            bytes tail=slice(saved,callvalue(),n-callvalue());halt concat(ret,tail);",payload(&new)));
            let expected=[new,raw[start..].to_vec()].concat();
            run(&src,&[(start as u128,Returned(bytes(&expected)))]);
        }

        #[test]
        fn mixed_schedule_matches_independent_accumulator(
            schedule in prop::collection::vec((any::<bool>(),0u8..4,any::<u32>()),1..10)
        ) {
            let mut src=String::from("uint total=0;");
            let mut total=0u128;
            for (ok,kind,n) in schedule {
                let data=word(n.into());
                let (expr,value)=match kind {
                    0 => ("uint(ok)",u128::from(ok)),
                    1 => ("len(b)",32),
                    2 => ("uint(b)",u128::from(n)),
                    _ => ("(uint256).decode(b)+uint(ok)",u128::from(n)+u128::from(ok)),
                };
                write!(src,"{{(bool ok,bytes b)=call({},0,{});total=total*3+{expr};}}",
                    destination(ok),payload(&data)).unwrap();
                total=total*3+value;
            }
            src.push_str("halt total;");
            run(&src,&[(0,Returned(word(total)))]);
        }

        #[test]
        fn counter_reads_on_continues_and_early_break(n in 1u128..20, stop in 1u128..22, period in 2u128..7) {
            let src=counter(&format!("uint i=0;uint total=0;while{{if(i==callvalue()){{break;}}
            (bool ok,bytes b)=call($counter,0,0x);i=i+1;if(i=={stop}){{break;}}
            if(i%{period}==0){{continue;}}total=total+uint(b);}}halt total*100+tick();"));
            let total:u128=(1..=n).filter(|&i|i<stop&&i%period!=0).sum();
            run(&src,&[(n,Returned(word(total*100+n.min(stop)+1)))]);
        }

        #[test]
        fn selected_snapshot_remains_hashable(n in 1u128..12, index in 0u128..12) {
            let pick=index%n;
            let src=format!("uint i=0;bytes saved=0x;uint total=0;while{{if(i==callvalue()){{break;}}
            (bool ok,bytes r)=call($echo,0,bytes(i));if(i=={pick}){{saved=r;}}
            total=total+uint(r);i=i+1;}}halt concat(keccak(saved),bytes(total));");
            let expected=[Keccak256::digest(word(pick)).to_vec(),word(n*(n-1)/2)].concat();
            run(&src,&[(n,Returned(bytes(&expected)))]);
        }

        #[test]
        fn forwarded_failure_has_exact_payload(reason in data()) {
            let src=call(&reason,false,"uint n=len(ret);if(!ok&&n==callvalue()){revert ret;}halt n+1;");
            let n=reason.len() as u128;
            run(&src,&[(n,Reverted(bytes(&reason))),(n+1,Returned(word(n+1)))]);
        }

        #[test]
        fn value_transfer_and_failure_are_independent_of_payload(
            value in 0u128..10000, amount in 0u128..10000, data in data(), ok in any::<bool>()
        ) {
            let src=format!("bytes data={};(bool sent,bytes r)=call({},{amount},data);
            uint remaining=balance(self());halt remaining*1000+len(r)*2+uint(sent);",
                payload(&data),destination(ok));
            let sent=ok&&amount<=value;
            let remaining=if sent {value-amount} else {value};
            let n=if amount<=value {data.len() as u128} else {0};
            run(&src,&[(value,Returned(word(remaining*1000+2*n+u128::from(sent))))]);
        }
    }
}

mod performance {
    use super::*;
    use ethabi::{Token, encode};
    use revm::primitives::hex;
    use sha3::{Digest, Keccak256};
    use proptest::prelude::*;
    use revm::primitives::Address;
    use serde_json::{Value, json};
    use std::{collections::BTreeMap, sync::OnceLock};

    mod engine {
        include!("../benches/performance/engine.rs");
    }

    mod hand {
        include!("../benches/performance/hand.rs");
    }

    mod workloads {
        include!("../benches/performance/workloads.rs");
    }

    use engine::Env;
    use workloads::Case;

    const FUNDS: u128 = 100_001;
    const RESERVE_IN: u128 = 1_000_000;
    const RESERVE_OUT: u128 = 2_000_000;

    fn num(n: u128) -> Token {
        Token::Uint(n.into())
    }

    fn address(a: Address) -> Token {
        Token::Address(ethabi::Address::from_slice(a.as_slice()))
    }

    fn selector(signature: &str) -> Vec<u8> {
        Keccak256::digest(signature.as_bytes())[..4].to_vec()
    }

    fn abi(signature: &str, args: &[Token]) -> Vec<u8> {
        [selector(signature),encode(args)].concat()
    }

    struct Fixture {
        env: Env,
        imports: BTreeMap<String,String>,
        cases: BTreeMap<String,Case>,
    }

    fn fixture() -> &'static Fixture {
        static FIXTURE: OnceLock<Fixture> = OnceLock::new();
        FIXTURE.get_or_init(|| {
            let (env, imports) = Env::fixture();
            let cases = workloads::all(&env).into_iter().map(|c| (c.name.clone(),c)).collect();
            Fixture {env,imports,cases}
        })
    }

    const FIELDS: [&str;6] = ["transaction gas","execution gas","program bytes","calldata gas","EVM steps","peak frame bytes"];

    #[derive(Clone,Copy,Debug)]
    struct Cost([u64;6]);

    impl Cost {
        fn read(metrics: &Value) -> Self {
            Self([&metrics["tx_gas"],&metrics["execution_gas"],&metrics["program"]["bytes"],
                &metrics["calldata_gas"],&metrics["steps"],&metrics["peak_frame_bytes"]]
                .map(|v| v.as_u64().expect("benchmark metric")))
        }

        fn excess(self, limit: Self) -> Vec<String> {
            FIELDS.iter().zip(self.0).zip(limit.0).filter_map(|((field,value),cap)| {
                (value>cap).then(|| format!("{field} {value} exceeds {cap}"))
            }).collect()
        }
    }

    const IDENTITY: &str = "0x0000000000000000000000000000000000000004";
    const META: [u64;6] = [18_000,15_000,288,3_200,4_600,192];
    const WORD: [u64;6] = [27_000,23_000,416,4_800,7_000,288];

    fn sample(src: &str, value: u128, expected: &[u8], calls: usize) -> (Cost,engine::Effects) {
        let case=Case {
            name:format!("response use, value {value}, calls {calls}"),source:src.into(),
            value,expected:expected.to_vec(),calls,revert:false,hand:vec![],native:vec![],
        };
        let (m,effects)=fixture().env.measure(&case,"Mul",Some(&compile(src)));
        (Cost::read(&m),effects)
    }

    fn compare(src: &str, control: &str, value: u128, expected: &[u8], calls: usize, allowance: [u64;6]) {
        let (actual,effects)=sample(src,value,expected,calls);
        let (direct,reference)=sample(control,value,expected,calls);
        assert_eq!(effects,reference,"downstream effects: {src}");
        let limit=Cost(std::array::from_fn(|i|direct.0[i]+allowance[i]));
        let errors=actual.excess(limit);
        assert!(errors.is_empty(),"{}\nactual {actual:?}, control {direct:?}\n{src}",errors.join(", "));
    }

    fn projection(data: &[u8], body: &str, result: u128, allowance: [u64;6]) {
        let invoke=format!("bytes input={};",payload(data));
        let send=format!("call({IDENTITY},0,input);");
        let src=format!("{invoke}(bool ok,bytes r)={send}{body}");
        let direct=format!("{invoke}{send}halt callvalue()+{result};");
        compare(&src,&direct,7,&word(7+result),1,allowance);
    }

    macro_rules! projections {
        ($($name:ident: $data:expr, $body:literal, $n:expr, $budget:expr;)+) => {$(
            #[test]
            fn $name() {
                projection($data,$body,$n,$budget);
            }
        )+};
    }

    projections! {
        status_in_arithmetic: b"x","halt callvalue()+uint(ok);",1,META;
        status_in_branch: b"","if(!ok){revert;}halt callvalue()+1;",1,META;
        status_with_large_payload: &patterned(4096),"if(!ok){revert;}halt callvalue()+1;",1,META;
        length_in_arithmetic: b"abc","halt callvalue()+len(r);",3,META;
        length_empty: b"","halt callvalue()+len(r);",0,META;
        length_unaligned: &patterned(257),"halt callvalue()+len(r);",257,META;
        length_large: &patterned(4096),"halt callvalue()+len(r);",4096,META;
        repeated_length: b"abc","halt callvalue()+len(r)+len(r);",6,WORD;
        checked_length: b"abc","if(!ok){revert;}halt callvalue()+len(r);",3,WORD;
        status_and_length: b"abcd","halt callvalue()+uint(ok)+len(r);",5,WORD;
        raw_word: &word(11),"halt callvalue()+uint(r);",11,WORD;
        checked_word: &word(11),"if(!ok){revert;}halt callvalue()+uint(r);",11,WORD;
        canonical_word: &word(11),"uint n=(uint256).decode(r);halt callvalue()+n;",11,WORD;
        guarded_decode: &word(11),"if(!ok){revert;}uint n=(uint256).decode(r);halt callvalue()+n;",11,WORD;
        word_used_twice: &word(11),"uint n=uint(r);halt callvalue()+n+n;",22,WORD;
        word_after_alias: &word(11),"bytes alias=r;halt callvalue()+uint(alias);",11,WORD;
    }

    fn independent_output(width: usize, ok: bool, size: bool) {
        let prelude=deploy(&code_returning(&patterned(width),ok));
        let send="call(target,0,0x);";
        let expr=if size {"len(r)"} else {"uint(ok)"};
        let n=if size {width as u128} else {u128::from(ok)};
        let src=format!("{prelude}(bool ok,bytes r)={send}halt callvalue()+{expr};");
        let direct=format!("{prelude}{send}halt callvalue()+{n};");
        compare(&src,&direct,5,&word(5+n),1,META);
    }

    #[test]
    fn large_revert_status() {
        independent_output(4096,false,false);
    }

    #[test]
    fn large_revert_length() {
        independent_output(4096,false,true);
    }

    #[test]
    fn large_success_status() {
        independent_output(4096,true,false);
    }

    #[test]
    fn large_success_length() {
        independent_output(4096,true,true);
    }

    fn repeated_sites(width: usize, sites: usize, length: bool) {
        let prelude=format!("bytes input={};uint total=0;",payload(&patterned(width)));
        let send=format!("call({IDENTITY},0,input);");
        let expr=if length {"len(r)"} else {"uint(ok)"};
        let delta=if length {width} else {1};
        let body=format!("{{(bool ok,bytes r)={send}total=total+{expr};}}");
        let reference=format!("{{{send}total=total+{delta};}}");
        let src=format!("{prelude}{}halt total;",body.repeat(sites));
        let direct=format!("{prelude}{}halt total;",reference.repeat(sites));
        let k=sites as u64;
        compare(&src,&direct,0,&word((delta*sites) as u128),sites,
            [12_000+14_000*k,10_000+12_000*k,192+224*k,2400+2400*k,3000+3600*k,384]);
    }

    #[test]
    fn distinct_status_sites_reuse_storage() {
        repeated_sites(1025,12,false);
    }

    #[test]
    fn distinct_length_sites_reuse_storage() {
        repeated_sites(1025,12,true);
    }

    #[test]
    fn only_one_live_payload_among_many_calls() {
        let mut src=format!("(bool first,bytes saved)=call({IDENTITY},0,0x112233);uint n=0;");
        let mut direct=src.clone();
        for _ in 0..10 {
            let invoke=format!("call({IDENTITY},0,{});",payload(&patterned(513)));
            src.push_str(&format!("{{(bool ok,bytes r)={invoke}n=n+len(r);}}"));
            direct.push_str(&format!("{{{invoke}n=n+513;}}"));
        }
        let exit="if(!first){revert;}halt concat(saved,bytes(n));";
        let expected=bytes(&[vec![0x11,0x22,0x33],word(5130)].concat());
        compare(&(src+exit),&(direct+exit),0,&expected,11,[170_000,145_000,2560,30_000,44_000,448]);
    }

    #[derive(Clone,Copy,Debug)]
    enum Use { Status, Length, Both, Word, Checked, Decode }

    fn loop_program(usage: Use, width: usize, control: bool) -> (String,u128) {
        let data=if width==32 {word(17)} else {patterned(width)};
        let (body,delta)=match usage {
            Use::Status => ("total=total+uint(ok);",1),
            Use::Length => ("total=total+len(r);",width as u128),
            Use::Both => ("total=total+len(r)+uint(ok);",width as u128+1),
            Use::Word => ("total=total+uint(r);",17),
            Use::Checked => ("if(!ok){revert;}total=total+uint(r);",17),
            Use::Decode => ("if(!ok){revert;}uint x=(uint256).decode(r);total=total+x;",17),
        };
        let action=if control {
            format!("call({IDENTITY},0,data);total=total+{delta};")
        } else {
            format!("(bool ok,bytes r)=call({IDENTITY},0,data);{body}")
        };
        (format!("bytes data={};uint i=0;uint total=0;while{{if(i==callvalue()){{break;}}
        {action}i=i+1;}}halt total;",payload(&data)),delta)
    }

    fn loop_budget(usage: Use, width: usize, n: u128) {
        let (src,delta)=loop_program(usage,width,false);
        let (direct,_)=loop_program(usage,width,true);
        let k=n as u64;
        let per_call=match usage {
            Use::Status | Use::Length => 12_000,
            Use::Both => 18_000,
            Use::Word | Use::Checked | Use::Decode => 22_000,
        };
        let extra=per_call*k;
        compare(&src,&direct,n,&word(delta*n),n as usize,
            [22_000+extra,16_000+extra,544,6400,5000+extra/3,384]);
    }

    macro_rules! loops {
        ($($name:ident: $usage:ident, $width:expr;)+) => {$(
            #[test]
            fn $name() {
                loop_budget(Use::$usage,$width,32);
            }
        )+};
    }

    loops! {
        status_loop_empty: Status,0;
        status_loop_large: Status,2048;
        length_loop_unaligned: Length,257;
        length_loop_large: Length,2048;
        status_and_length_loop: Both,33;
        raw_word_loop: Word,32;
        guarded_word_loop: Checked,32;
        abi_word_loop: Decode,32;
    }

    #[test]
    fn metadata_peak_independent_of_trip_count() {
        for usage in [Use::Status,Use::Length,Use::Both,Use::Word,Use::Checked,Use::Decode] {
            let (src,delta)=loop_program(usage,32,false);
            let peak=|n:u128| sample(&src,n,&word(delta*n),n as usize).0.0[5];
            let warm=peak(2);
            let long=peak(64);
            assert!(long<=warm+128,"{usage:?}: {warm} -> {long} B");
        }
    }

    fn workload(name: &str, src: Option<&str>) -> Cost {
        let f=fixture();
        let case=&f.cases[name];
        let imports:Vec<_>=f.imports.iter().map(|(k,v)|(k.as_str(),v.as_str())).collect();
        let code=linked(src.unwrap_or(&case.source),&imports);
        let (_,native)=f.env.measure(case,"Solidity",None);
        let (_,manual)=f.env.measure(case,"handwritten",Some(&case.hand));
        let (metrics,effects)=f.env.measure(case,"Mul",Some(&code));
        assert_eq!(effects,manual,"{name}: handwritten V1 effects");
        assert_eq!(effects,native,"{name}: Solidity effects");
        Cost::read(&metrics)
    }

    #[test]
    fn sixteen_balance_reads_meet_transaction_target() {
        let cost=workload("reads/16",None);
        assert!(cost.0[0]<=500_000,"16 balance reads exceed 500,000 tx gas: {cost:?}");
    }

    #[test]
    fn balance_reads_have_bounded_marginal_execution_cost() {
        let mut previous=workload("reads/1",None);
        for n in [2u64,4,8,16] {
            let current=workload(&format!("reads/{n}"),None);
            let more=n/2;
            let allowance=[28_000*more,28_000*more,0,0,8_500*more,128];
            let limit=Cost(std::array::from_fn(|i|previous.0[i]+allowance[i]));
            let issues=current.excess(limit);
            assert!(issues.is_empty(),"reads/{} -> reads/{n}: {}",n/2,issues.join(", "));
            previous=current;
        }
    }

    #[test]
    fn balance_read_loop_has_compact_program_and_bounded_workspace() {
        let cost=workload("reads/16",None);
        assert!(cost.0[2]<=1280 && cost.0[3]<=12_000 && cost.0[5]<=1024,
            "reads/16: program, calldata or peak memory budget exceeded: {cost:?}");
    }

    #[test]
    fn every_read_count_preserves_exact_downstream_calls() {
        for n in [1,2,4,8,16] {
            workload(&format!("reads/{n}"),None);
        }
    }

    fn payment(name: &str, suffix: &str) -> Cost {
        let case=&fixture().cases[name];
        let exit=if case.revert {"revert;"} else {"halt uint(reply);"};
        let prefix=case.source.strip_suffix(exit).expect("transfer fixture exit");
        workload(name,Some(&format!("{prefix}{suffix}")))
    }

    #[test]
    fn transfer_status_drives_followup_without_losing_events() {
        let cost=payment("transfer","uint result=uint(sent);halt result;");
        assert!(cost.0[0]<=90_000,"transfer status: {cost:?}");
    }

    #[test]
    fn transfer_reply_length_used_after_guard() {
        let cost=payment("transfer","if(len(reply)!=32){revert 'bad width';}halt 1;");
        assert!(cost.0[0]<=100_000,"transfer length: {cost:?}");
    }

    #[test]
    fn transfer_canonical_boolean_in_branch() {
        let cost=payment("transfer","bool paid=t.transfer(address,uint256).decode(reply);
        if(!paid){revert 'token';}halt uint(paid);");
        assert!(cost.0[0]<=110_000,"checked transfer: {cost:?}");
    }

    #[test]
    fn decode_failure_after_transfer_rolls_back_storage_and_logs() {
        payment("rollback","address invalid=address(reply);halt invalid;");
    }

    #[test]
    fn invalid_abi_after_transfer_rolls_back_storage_and_logs() {
        payment("rollback","bool invalid=(bool).decode(concat(reply,0x00));halt invalid;");
    }

    #[test]
    fn rollback_after_successful_word_consumption() {
        payment("rollback","uint amount=uint(reply);if(amount==1){revert;}halt amount;");
    }

    #[test]
    fn dependent_transfer_preserves_balance_based_amount() {
        let cost=workload("half",None);
        assert!(cost.0[0]<=125_000,"half balance: {cost:?}");
    }

    #[test]
    fn complex_consumers_keep_full_data_and_state_transitions() {
        for name in ["swap_v2","swap_v3","batch/1","batch/2","batch/4","batch/8"] {
            workload(name,None);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases:12, max_shrink_iters:8, failure_persistence:None, ..Default::default() })]

        #[test]
        fn arbitrary_independent_output_budget(width in 0usize..1025, ok in any::<bool>(), length in any::<bool>()) {
            independent_output(width,ok,length);
        }

        #[test]
        fn arbitrary_metadata_cost(data in prop::collection::vec(any::<u8>(),0..513), size in any::<bool>()) {
            if size {
                projection(&data,"uint n=len(r);halt n+callvalue();",data.len() as u128,META);
            } else {
                projection(&data,"uint n=uint(ok);halt n+callvalue();",1,META);
            }
        }

        #[test]
        fn arbitrary_word_arithmetic(n in 0u128..(1u128<<120), checked in any::<bool>()) {
            let body=if checked {"if(!ok){revert;}uint x=(uint256).decode(r);halt x+callvalue();"}
                else {"halt uint(r)+callvalue();"};
            projection(&word(n),body,n,WORD);
        }

        #[test]
        fn arbitrary_trip_counts(n in 4u128..49, kind in 0usize..6, width in 0usize..257) {
            let usage=[Use::Status,Use::Length,Use::Both,Use::Word,Use::Checked,Use::Decode][kind];
            loop_budget(usage,if kind<3 {width} else {32},n);
        }

        #[test]
        fn arbitrary_number_of_straight_line_calls(n in 3usize..11, width in 65usize..513, length in any::<bool>()) {
            repeated_sites(width,n,length);
        }
    }


    fn delayed_projection(input_width: usize, output: &[u8], success: bool) {
        let prefix=format!("{}bytes request=slice({},0,callvalue());
            (bool ok,bytes r)=call(target,0,request);",
            deploy(&code_returning(output,success)),literal(&patterned(256)));
        let later=format!("(bool good,bytes other)=call({IDENTITY},0,bytes(callvalue()));
            if(!good){{revert 'identity';}}");
        let value=input_width as u128;
        let measure=|name:&str,body:&str,expected:Option<u128>| {
            let src=format!("fn flag(bytes data)->bool{{return (bool).decode(data);}}
                fn size(bytes data)->uint{{return len(data);}}{prefix}{body}");
            let case=Case {name:format!("{name} {input_width}/{}",output.len()),source:src.clone(),
                value,expected:expected.map(word).unwrap_or_default(),revert:expected.is_none(),
                calls:2,hand:vec![],native:vec![]};
            let (metrics,effects)=fixture().env.measure(&case,"Mul",Some(&compile(&src)));
            (Cost::read(&metrics),effects)
        };
        let n=value+output.len() as u128+u128::from(success);
        let (base,effects)=measure("immediate metadata",
            &format!("uint n=len(r);{later}halt n+uint(ok)+uint(other);"),Some(n));
        let (delayed,observed)=measure("delayed metadata",
            &format!("bytes a=r;{later}bytes b=a;halt size(b)+uint(ok)+uint(other);"),Some(n));
        assert_eq!(observed,effects);
        assert!(delayed.excess(Cost(std::array::from_fn(|i|base.0[i]+META[i]))).is_empty(),
            "delayed metadata {delayed:?} vs immediate {base:?}");
        let decoded=if output==word(0) {Some(n)} else if output==word(1) {Some(n+1)} else {None};
        let (direct,effects)=measure("direct bool",
            &format!("{later}bool valid=(bool).decode(r);halt len(r)+uint(ok)+uint(other)+uint(valid);"),decoded);
        let (helper,observed)=measure("aliased bool",
            &format!("bytes a=r;{later}bytes b=a;bool valid=flag(b);halt size(a)+uint(ok)+uint(other)+uint(valid);"),decoded);
        assert_eq!(observed,effects);
        assert!(helper.excess(Cost(std::array::from_fn(|i|direct.0[i]+WORD[i]))).is_empty(),
            "aliased bool {helper:?} vs direct {direct:?}");
    }

    #[test]
    fn reply_shape_is_independent_of_request_work_and_intervening_calls() {
        for data in [vec![],word(0),word(1),word(2),vec![0;31],vec![0;33],patterned(1024)] {
            for ok in [false,true] {
                delayed_projection(0,&data,ok);
                delayed_projection(256,&data,ok);
            }
        }
    }

    fn forwarded_payment(width: usize, rollback: bool) {
        let f=fixture();
        let imports: Vec<_>=f.imports.iter().map(|(k,v)|(k.as_str(),v.as_str())).collect();
        let pool=patterned(1024);
        let case=Case {
            name:format!("forward after payment {width}, rollback={rollback}"),
            value:width as u128, expected:bytes(&pool[..width]), calls:3, revert:rollback,
            source:String::new(), hand:vec![], native:vec![],
        };
        let source=|aliases:&str,input:&str| {
            let exit=if rollback {"revert out;"} else {"halt out;"};
            format!("import t from 'Asset.json';
                bytes payload=slice({},0,callvalue());
                (bool ok,bytes r)=call({IDENTITY},0,payload);
                {aliases}
                (bool paid,bytes reply)=call({:#x},0,t.transfer(address,uint256).encode(caller(),1));
                if(!paid||!t.transfer(address,uint256).decode(reply)){{revert 'transfer';}}
                if(!ok||len({input})!=callvalue()){{revert 'length';}}
                (bool echoed,bytes out)=call({IDENTITY},0,{input});
                if(!echoed){{revert 'echo';}}{exit}",literal(&pool),f.env.asset)
        };
        let measure=|src:String| f.env.measure(&case,"Mul",Some(&linked(&src,&imports)));
        let (control,reference)=measure(source("","r"));
        let (metrics,effects)=measure(source("bytes a=r;bytes b=a;","b"));
        assert_eq!(effects,reference,"{}",case.name);
        let (actual,base)=(Cost::read(&metrics),Cost::read(&control));
        let limit=Cost(std::array::from_fn(|i|base.0[i]+META[i]));
        assert!(actual.excess(limit).is_empty(),"{}: {actual:?} vs {base:?}",case.name);
    }

    fn nested_live_helper(steps: usize, live: usize, sites: usize, input: u128) {
        let updates="x=x+1;".repeat(steps);
        let mut before=String::new();
        let mut after=String::new();
        for i in 1..=live {
            before.push_str(&format!("uint saved{i}=x*{i};"));
            after.push_str(&format!("+saved{i}"));
        }
        let helper=format!("fn increment(uint x)->uint{{{updates}return x;}}");
        let wrap=|call:&str| format!("fn outer(uint x)->uint{{
            {before}{}return x{after};}}halt outer(callvalue());",call.repeat(sites));
        let source=format!("{helper}{}",wrap("x=increment(x);"));
        let direct=wrap(&updates);
        let expected=word(input*(1+(live*(live+1)/2) as u128)+(sites*steps) as u128);
        let allowance=[95_000,84_000,840,11_000,24_000,768].map(|n|n*sites as u64);
        compare(&source,&direct,input,&expected,0,allowance);
    }

    #[test]
    fn nested_scalar_helpers_preserve_live_caller_width() {
        for steps in [11,12,13,19,20,21] {
            for live in [0,1,8] {
                for sites in [1,3] {
                    nested_live_helper(steps,live,sites,17);
                }
            }
        }
    }

    fn repeated_helper(reads: usize, sites: usize, width: usize) {
        let expression=std::iter::repeat_n("len(data)",reads).collect::<Vec<_>>().join("+");
        let prefix=format!("bytes data=slice({},0,callvalue());uint result=callvalue();",
            literal(&patterned(128)));
        let helper=format!("fn score(bytes data)->uint{{return {expression};}}
            {prefix}{}halt result;","result=result+score(data);".repeat(sites));
        let direct=format!("{prefix}{}halt result;",format!("result=result+({expression});").repeat(sites));
        let expected=word((width*(1+reads*sites)) as u128);
        let allowance=if sites==1 && reads<=21 {
            [4_000,4_000,64,1_024,1_200,64]
        } else {
            [65_000,55_000,640,9_600,17_000,640].map(|n|n*sites as u64)
        };
        compare(&helper,&direct,width as u128,&expected,0,allowance);
    }

    #[test]
    fn forwarded_reply_survives_intervening_transfer_and_rollback() {
        for rollback in [false,true] {
            for width in [0,1,31,32,33,129,1024] {
                forwarded_payment(width,rollback);
            }
        }
    }

    #[test]
    fn late_transfer_reply_validation_matches_both_reference_implementations() {
        for name in ["transfer","rollback"] {
            let exit=if name=="rollback" {"revert;"} else {"halt uint(valid);"};
            let validate=|bindings:&str, data:&str| payment(name,&format!("{bindings}
                bool valid=(bool).decode({data});
                if(n!=32||!valid){{revert 'invalid';}}{exit}"));
            let direct=validate("uint n=len(reply);","reply");
            let mixed=validate("bytes a=reply;uint n=len(a);bytes b=a;","b");
            let limit=Cost(std::array::from_fn(|i|direct.0[i]+WORD[i]+META[i]));
            assert!(mixed.excess(limit).is_empty(),"{name}: {mixed:?} vs {direct:?}");
        }
    }

    #[test]
    fn function_cost_across_read_counts_and_call_sites() {
        for reads in [10,11,12,20,21,22] {
            for sites in [1,2,4] {
                repeated_helper(reads,sites,33);
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases:8, failure_persistence:None, ..Default::default() })]

        #[test]
        fn independent_request_and_reply_sizes(input in 0usize..=256, output in 0usize..=512, ok in any::<bool>()) {
            delayed_projection(input,&patterned(output),ok);
        }

        #[test]
        fn arbitrary_forwarding_and_late_exit(width in 0usize..=1024, rollback in any::<bool>()) {
            forwarded_payment(width,rollback);
        }

        #[test]
        fn arbitrary_caller_width_and_scalar_body(steps in 9usize..24, live in 0usize..12,
            sites in 1usize..5, input in 0u128..1024) {
            nested_live_helper(steps,live,sites,input);
        }

        #[test]
        fn dynamic_helper_scales_across_call_sites(reads in 9usize..24, sites in 1usize..5, width in 0usize..=128) {
            repeated_helper(reads,sites,width);
        }
    }

    mod budget_checks {
        include!("common/cost.rs");
    }
}

