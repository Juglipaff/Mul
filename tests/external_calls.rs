#[allow(dead_code)]
#[path = "common/performance.rs"]
mod perf;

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

fn packet(success: bool, data: &[u8]) -> Outcome {
    Returned(bytes(&[vec![u8::from(success)],data.to_vec()].concat()))
}

fn patterned(n: usize) -> Vec<u8> {
    (0..n).map(|i|(i*73+19) as u8).collect()
}

mod selected_forwarding {
    use super::*;
    use proptest::prelude::*;

    fn dispatch(target: &str, inputs: &[Vec<u8>], exit: &str) -> String {
        let mut source = format!("bytes payload={};", literal(&inputs[0]));
        for (i, data) in inputs.iter().enumerate().skip(1) {
            source.push_str(&format!("if((callvalue() & 255)=={i}){{payload={};}}", literal(data)));
        }
        format!("{source}(bool ok,bytes reply)=call({target},0,payload);{exit}")
    }

    #[test]
    fn actual_reply_overrides_request_size_and_contents() {
        let inputs = [0, 1, 32, 33, 257].map(patterned);
        for target in ["$echo", "$fail", "$counter"] {
            let code = dispatch(target, &inputs, "if(!ok){revert;}halt reply;");
            let cases = [0, 1, 2, 3, 4, 5, 255, 257].map(|value| {
                let chosen = inputs.get((value & 255) as usize).unwrap_or(&inputs[0]);
                let outcome = match target {
                    "$echo" => Returned(bytes(chosen)),
                    "$counter" => Returned(bytes(&word(1))),
                    _ => Reverted(vec![]),
                };
                (value, outcome)
            });
            run(&code, &cases);
        }
    }

    #[test]
    fn plain_comparisons_do_not_truncate_high_bits() {
        let inputs = [0, 12, 32, 63, 256].map(patterned);
        let code = dispatch("$echo", &inputs, "if(!ok){revert;}halt reply;")
            .replace("(callvalue() & 255)", "callvalue()");
        run(&code, &[(4,Returned(bytes(&inputs[4]))),
            ((1u128 << 95) | 4, Returned(bytes(&inputs[0])))]);
    }

    #[test]
    fn overlapping_and_duplicate_guards_keep_the_last_assignment() {
        let init = "bytes payload='base';
            if((callvalue() & 3)==1){payload='old';}
            if((callvalue() & 3)==2){payload='two';}
            if((callvalue() & 3)==1){payload='new';}
            if((callvalue() & 4)==4){payload='last';}";
        let code = format!("{init}(bool ok,bytes reply)=call($echo,0,payload);if(!ok){{revert;}}revert reply;");
        run(&code, &[(0,Reverted(bytes(b"base"))), (1,Reverted(bytes(b"new"))),
            (2,Reverted(bytes(b"two"))), (5,Reverted(bytes(b"last")))]);
    }

    #[test]
    fn checked_guards_and_later_reads_still_observe_the_input() {
        let code = "bytes payload='default';if(callvalue()==1){payload='one';}
            if(7/callvalue()==3){payload='two';}
            if(callvalue()<3){payload='last';}
            (bool ok,bytes reply)=call($counter,0,payload);if(!ok){revert;}
            halt concat(payload,reply);";
        run(code, &[(0,Reverted(vec![])),
            (1,Returned(bytes(&[b"last".to_vec(), word(1)].concat()))),
            (3,Returned(bytes(&[b"default".to_vec(), word(1)].concat())))]);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(18))]

        #[test]
        fn runtime_selection_frames_every_length_and_preserves_failures(
            widths in prop::collection::vec(0usize..600, 4..9),
            key in 0u128..11, high in any::<u64>(), fail in any::<bool>(),
        ) {
            let inputs: Vec<_> = widths.into_iter().map(|n| patterned(if n == 20 { 21 } else { n })).collect();
            let target = if fail { "$fail" } else { "$echo" };
            let expected = inputs.get(key as usize).unwrap_or(&inputs[0]);
            let value = key | (u128::from(high) << 8);
            let checked = dispatch(target, &inputs, "if(!ok){revert;}halt reply;");
            run(&checked, &[(value, if fail { Reverted(vec![]) } else { Returned(bytes(expected)) })]);
            run(&dispatch(target, &inputs, "halt reply;"), &[(value, Returned(bytes(expected)))]);
        }
    }
}

mod behavior {
    use super::*;
    use sha3::{Digest,Keccak256};

    cases! {
        empty_success: "(bool ok,bytes b)=call($echo,0,0x);halt concat(bytes(ok),b);", 0 => packet(true,&[]);
        empty_failure: "(bool ok,bytes b)=call($fail,0,0x);halt concat(bytes(ok),b);", 0 => packet(false,&[]);
        status_only_success: "(bool ok,bytes b)=call($echo,0,'ignored');halt ok;", 0 => Returned(vec![1]);
        status_only_failure: "(bool ok,bytes b)=call($fail,0,'ignored');halt ok;", 0 => Returned(vec![0]);
        data_only_success: "(bool ok,bytes b)=call($echo,0,0x00010200);halt b;", 0 => Returned(bytes(&[0,1,2,0]));
        data_only_failure: "(bool ok,bytes b)=call($fail,0,0x00010200);halt b;", 0 => Returned(bytes(&[0,1,2,0]));
        successful_false_word: "(bool ok,bytes b)=call($echo,0,bytes(uint(0)));halt concat(bytes(ok),b);", 0 => packet(true,&word(0));
        reverted_true_word: "(bool ok,bytes b)=call($fail,0,bytes(uint(1)));halt concat(bytes(ok),b);", 0 => packet(false,&word(1));
        empty_account: "(bool ok,bytes b)=call(coinbase(),0,'nonempty');halt concat(bytes(ok),b);", 0 => packet(true,&[]);
        precompile_identity: "(bool ok,bytes b)=call(0x0000000000000000000000000000000000000004,0,'raw');halt concat(bytes(ok),b);", 0 => packet(true,b"raw");
        dynamic_destination: "address to=$echo;if(callvalue()>0){to=$fail;}(bool ok,bytes b)=call(to,0,'x');halt concat(bytes(ok),b);", 7 => packet(false,b"x");
        word_cast: "(bool ok,bytes b)=call($echo,0,bytes(callvalue()));if(!ok){revert;}halt uint(b);", u128::MAX => Returned(word(u128::MAX));
        dirty_high_bits: "(bool ok,bytes b)=call($echo,0,bytes(~callvalue()));halt uint(b);", 0 => Returned(vec![255;32]);
        one_byte_cast: "(bool ok,bytes b)=call($echo,0,0xff);halt bool(b);", 0 => Returned(vec![1]);
        twenty_bytes_cast: "(bool ok,bytes b)=call($echo,0,bytes(caller()));halt address(b);", 0 => Returned(runtime::USER.to_vec());
        success_length: "(bool ok,bytes b)=call($echo,0,concat(0xff,bytes(callvalue())));halt len(b);", 8 => Returned(word(33));
        failure_length: "(bool ok,bytes b)=call($fail,0,'reason');halt len(b);", 0 => Returned(word(6));
        hash_exact_payload: "(bool ok,bytes b)=call($echo,0,0x00ff00);halt keccak(b);", 0 => Returned(bytes(&Keccak256::digest([0,255,0])));
        hash_revert_payload: "(bool ok,bytes b)=call($fail,0,'bad');halt keccak(b);", 0 => Returned(bytes(&Keccak256::digest(b"bad")));
        slice_argument: "bytes a=concat('!',bytes(callvalue()));(bool ok,bytes b)=call($echo,0,slice(a,1,32));halt b;", 7 => Returned(bytes(&word(7)));
        slice_response: "(bool ok,bytes b)=call($echo,0,'abcdef');halt slice(b,callvalue(),3);", 2 => Returned(bytes(b"cde"));
        response_end: "(bool ok,bytes b)=call($echo,0,'abc');halt slice(b,3,0);", 0 => Returned(bytes(&[]));
        hidden_trailer_not_readable: "(bool ok,bytes b)=call($echo,0,'abc');halt slice(b,3,1);", 0 => Reverted(vec![]);
        truncated_word_reverts: "(bool ok,bytes b)=call($echo,0,0x01);halt uint(b);", 0 => Reverted(vec![]);
        overlong_word_reverts: "(bool ok,bytes b)=call($echo,0,concat(bytes(callvalue()),0x00));halt uint(b);", 2 => Reverted(vec![]);
        unused_cast_still_checked: "(bool ok,bytes b)=call($echo,0,0x);uint x=uint(b);halt 1;", 0 => Reverted(vec![]);
        explicit_failure_bubbles: "(bool ok,bytes b)=call($fail,0,'reason');if(!ok){revert b;}halt 0;", 0 => Reverted(bytes(b"reason"));
        explicit_empty_failure: "(bool ok,bytes b)=call($fail,0,0x);if(!ok){revert b;}halt 0;", 0 => Reverted(bytes(&[]));
        discard_failure_continues: "call($fail,0,'reason');halt 42;", 0 => Returned(word(42));
        old_status_after_another_call: "(bool a,bytes x)=call($fail,0,'x');(bool b,bytes y)=call($echo,0,'y');halt concat(bytes(a),bytes(b));", 0 => Returned(bytes(&[0,1]));
        empty_after_long: "(bool a,bytes x)=call($echo,0,bytes(callvalue()));(bool b,bytes y)=call($fail,0,0x);
        halt concat(x,concat(bytes(b),y));", 9 => Returned(bytes(&[word(9),vec![0]].concat()));
        retain_both_replies: "(bool a,bytes x)=call($echo,0,'first');(bool b,bytes y)=call($fail,0,'second');
        halt concat(y,concat(x,concat(bytes(a),bytes(b))));", 0 => Returned(bytes(b"secondfirst\x01\x00"));
        reply_as_next_input: "(bool a,bytes x)=call($fail,0,'bad');(bool b,bytes y)=call($echo,0,concat(x,'!'));halt concat(x,y);", 0 => Returned(bytes(b"badbad!"));
        reply_as_address: "(bool a,bytes x)=call($echo,0,bytes($fail));(bool b,bytes y)=call(address(x),0,'next');halt concat(bytes(b),y);", 0 => packet(false,b"next");
        reply_as_value: "(bool a,bytes x)=call($echo,0,bytes(uint(3)));(bool b,bytes y)=call($echo,uint(x),x);halt balance(self());", 8 => Returned(word(5));
        alias_survives_reassignment: "(bool ok,bytes b)=call($echo,0,'original');bytes old=b;b='new';call($fail,0,b);halt concat(old,b);", 0 => Returned(bytes(b"originalnew"));
        buffer_independence: "bytes input='a';(bool ok,bytes b)=call($echo,0,input);input=concat(input,'b');b=concat(b,'c');halt concat(input,b);", 0 => Returned(bytes(b"abac"));
        nested_variable_results: "bytes[] a=bytes[]();uint i=0;while{if(i==4){break;}(bool ok,bytes b)=call($echo,0,slice('abc',0,i));push(a,b);i=i+1;}halt a;",
            0 => Returned([4u32.to_le_bytes().to_vec(),bytes(b""),bytes(b"a"),bytes(b"ab"),bytes(b"abc")].concat());
    }

    #[test]
    fn independent_response_lengths_and_status() {
        for n in [0,1,4,19,20,27,28,31,32,33,63,64,65,255,256,257,1024,4096] {
            let data=patterned(n);
            for success in [true,false] {
                let src=reply(&data,success,"halt concat(bytes(ok),ret);");
                run(&src,&[(0,packet(success,&data))]);
            }
        }
    }

    #[test]
    fn calldata_word_boundaries_and_prefixes() {
        for n in [0,1,3,4,19,20,31,32,33,63,64,65,255,256,257,4096] {
            let data=patterned(n);
            let src=format!("bytes input={};(bool ok,bytes b)=call($echo,0,input);halt concat(bytes(ok),b);",literal(&data));
            run(&src,&[(0,packet(true,&data))]);
        }
    }

    #[test]
    fn failure_is_not_implicitly_decoded() {
        let src="address to=$fail;if(callvalue()>0){to=$echo;}(bool ok,bytes b)=call(to,0,0x01);
        if(!ok){halt 7;}halt uint(b);";
        run(src,&[(0,Returned(word(7))),(1,Reverted(vec![]))]);
    }
}

mod effects {
    use super::*;

    cases! {
        discarded_call_still_runs: &counter("call($counter,0,0x);halt tick();"), 0 => Returned(word(2));
        discarded_pair_still_runs: &counter("(bool ok,bytes b)=call($counter,0,0x);halt tick();"), 0 => Returned(word(2));
        status_only_still_runs: &counter("(bool ok,bytes b)=call($counter,0,0x);if(!ok){revert;}halt tick();"), 0 => Returned(word(2));
        discarded_in_loop: &counter("uint i=0;while{if(i==callvalue()){break;}call($counter,0,0x);i=i+1;}halt tick();"), 5 => Returned(word(6));
        no_commoning_stateful_reads: &counter("uint x=tick();uint y=tick();uint z=tick();halt x*100+y*10+z;"), 0 => Returned(word(123));
        reused_reply_executed_once: &counter("(bool ok,bytes x)=call($counter,0,0x);halt uint(x)*100+uint(x)*10+tick();"), 0 => Returned(word(112));
        value_before_input: &counter("(bool ok,bytes x)=call($echo,tick(),bytes(tick()));halt balance(self())*100+uint(x)*10+tick();"), 5 => Returned(word(423));
        dynamic_target_first: &counter("fn choose()->address{if(tick()==1){return $echo;}return $fail;}
        (bool ok,bytes x)=call(choose(),tick(),bytes(tick()));if(!ok){revert 'order';}
        halt balance(self())*100+uint(x)*10+tick();"), 7 => Returned(word(534));
        discarded_arguments_once: &counter("call($echo,tick(),bytes(tick()));halt balance(self())*10+tick();"), 3 => Returned(word(23));
        argument_reverts_before_call: "fn bad()->bytes{revert 'input';}call($echo,0,bad());halt 7;", 0 => Reverted(bytes(b"input"));
        discarded_payload_guard: "call($echo,0,slice('abc',1,callvalue()));halt 7;", 3 => Reverted(vec![]);
        checked_value_guard: "call($echo,1/callvalue(),0x);halt 7;", 0 => Reverted(vec![]);
        target_failure_before_input: "fn to()->address{revert 'target';}fn data()->bytes{revert 'data';}call(to(),0,data());halt 7;", 0 => Reverted(bytes(b"target"));
        skipped_branch: &counter("if(callvalue()>0){call($counter,0,0x);}halt tick();"), 0 => Returned(word(1));
        skipped_short_circuit: &counter("if(callvalue()==0||tick()>1){halt tick();}revert;"), 0 => Returned(word(1));
        continued_loop: &counter("uint i=0;while{if(i==5){break;}i=i+1;if(i%2==0){continue;}call($counter,0,0x);}halt tick();"), 0 => Returned(word(4));
        prior_success_survives_later_failure: &counter("call($counter,0,0x);call($fail,0,'bad');halt tick();"), 0 => Returned(word(2));
        forward_full_value: "call($echo,callvalue(),0x);halt balance($echo);", 77 => Returned(word(200));
        zero_value_no_movement: "call($echo,0,'payload');halt balance(self());", 19 => Returned(word(19));
        caller_context_preserved: "call($echo,2,0x);halt callvalue()*10+balance(self());", 7 => Returned(word(75));
        insufficient_balance: "(bool ok,bytes x)=call($echo,callvalue()+1,'hello');halt concat(bytes(ok),x);", 3 => packet(false,&[]);
        high_bits_of_value_preserved: "(bool ok,bytes b)=call($echo,(1<<200)+2,'abc');halt uint(ok)+balance(self());", 7 => Returned(word(7));
        failed_value_retained: "(bool ok,bytes b)=call($fail,7,'bad');halt balance(self())*100+balance($fail);", 9 => Returned(word(900));
        retry_after_revert: "call($fail,callvalue(),0x);(bool ok,bytes b)=call($echo,callvalue(),'retry');if(!ok){revert;}halt balance($echo);", 3 => Returned(word(126));
        budget_consumed_once: "(bool a,bytes x)=call($echo,4,0x);(bool b,bytes y)=call($echo,4,0x);halt uint(a)*100+uint(b)*10+balance(self());", 5 => Returned(word(101));
        successive_balance_reads: "uint a=balance($echo);call($echo,2,0x);uint b=balance($echo);call($echo,1,0x);halt (b-a)*10+balance($echo)-b;", 5 => Returned(word(21));
        function_tuple_return: "fn ask(address to,bytes b)->(bool ok,bytes reply){(bool a,bytes x)=call(to,0,b);return (a,x);}
        (bool a,bytes x)=ask($echo,'a');(bool b,bytes y)=ask($fail,'b');if(!a||b){revert;}halt concat(x,y);", 0 => Returned(bytes(b"ab"));
        recursive_reply_lifetime: "fn f(uint n)->bytes{if(n==0){return 0x;}(bool ok,bytes x)=call($echo,0,bytes(n));
        bytes y=f(n-1);return concat(y,x);}halt f(3);", 0 => Returned(bytes(&[word(1),word(2),word(3)].concat()));
        loop_feedback: "bytes b=0x;uint i=0;while{if(i==callvalue()){break;}(bool ok,bytes x)=call($echo,0,concat(b,'a'));b=x;i=i+1;}halt b;", 6 => Returned(bytes(b"aaaaaa"));
        previous_reply_after_loop: "(bool ok,bytes b)=call($echo,0,'old');uint i=0;while{if(i==5){break;}call($echo,0,bytes(i));i=i+1;}halt b;", 0 => Returned(bytes(b"old"));
    }

    #[test]
    fn callee_observes_executor_value_and_unframed_length() {
        let code=[0x33,0x5f,0x52,0x34,0x60,0x20,0x52,0x36,0x60,0x40,0x52,0x60,0x60,0x5f,0xf3];
        let src=format!("{}(bool ok,bytes b)=call(target,callvalue(),'abc');if(!ok){{revert;}}halt b;",deploy(&code));
        for v in [0,1,255,1u128<<80] {
            let expected=[vec![0;12],runtime::VM.to_vec(),word(v),word(3)].concat();
            run(&src,&[(v,Returned(bytes(&expected)))]);
        }
    }

    #[test]
    fn failed_subcall_rolls_back_its_storage_only() {
        let code=[0x5f,0x54,0x60,1,0x01,0x80,0x5f,0x55,0x5f,0x52,0x36,0x60,18,0x57,
            0x60,32,0x5f,0xf3,0x5b,0x60,32,0x5f,0xfd];
        let src=format!("{}(bool a,bytes first)=call(target,0,0x);(bool b,bytes bad)=call(target,0,0x01);
        (bool c,bytes last)=call(target,0,0x);if(!a||b||!c){{revert 'status';}}halt uint(first)*100+uint(bad)*10+uint(last);",deploy(&code));
        run(&src,&[(0,Returned(word(122)))]);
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
}

mod properties {
    use super::*;
    use proptest::prelude::*;
    use sha3::{Digest,Keccak256};
    use std::fmt::Write;

    fn data() -> impl Strategy<Value=Vec<u8>> {
        prop_oneof![
            0usize..257,
            prop::sample::select(vec![0usize,1,3,4,19,20,27,28,31,32,33,63,64,65,255,256,257]),
        ].prop_flat_map(|n|prop::collection::vec(any::<u8>(),n))
    }

    fn destination(success: bool) -> &'static str {
        if success {"$echo"} else {"$fail"}
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases:32, failure_persistence:None, ..Default::default() })]

        #[test]
        fn raw_packet_matches_target(input in data(), success in any::<bool>()) {
            let src=format!("bytes input={};(bool ok,bytes out)=call({},0,input);halt concat(bytes(ok),out);",literal(&input),destination(success));
            run(&src,&[(0,packet(success,&input))]);
        }

        #[test]
        fn arbitrary_independent_replies(output in data(), success in any::<bool>()) {
            run(&reply(&output,success,"halt concat(bytes(ok),ret);"),&[(0,packet(success,&output))]);
        }

        #[test]
        fn arbitrary_input_and_output_sizes(input in data(), output in data(), success in any::<bool>()) {
            let src=format!("{}bytes arg={};(bool ok,bytes x)=call(target,0,arg);halt concat(bytes(ok),concat(x,arg));",
                deploy(&code_returning(&output,success)),literal(&input));
            run(&src,&[(0,packet(success,&[output,input].concat()))]);
        }

        #[test]
        fn sliced_calldata(prefix in data(), payload in data(), suffix in data()) {
            let n=prefix.len();
            let src=format!("bytes b={};(bool ok,bytes out)=call($echo,0,slice(b,callvalue(),{}));halt out;",
                literal(&[prefix,payload.clone(),suffix].concat()),payload.len());
            run(&src,&[(n as u128,Returned(bytes(&payload)))]);
        }

        #[test]
        fn reply_slice_uses_exact_length(payload in data(), i in any::<usize>(), success in any::<bool>()) {
            let start=i%(payload.len()+1);
            let src=format!("bytes b={};(bool ok,bytes out)=call({},0,b);halt slice(out,{start},callvalue());",literal(&payload),destination(success));
            let len=(payload.len()-start) as u128;
            run(&src,&[(len,Returned(bytes(&payload[start..]))),(len+1,Reverted(vec![]))]);
        }

        #[test]
        fn word_cast_needs_exact_size(data in data(), success in any::<bool>()) {
            let expected=if data.len()==32 {Returned(data.clone())} else {Reverted(vec![])};
            let src=format!("bytes b={};(bool ok,bytes out)=call({},0,b);halt uint(out);",literal(&data),destination(success));
            run(&src,&[(0,expected)]);
        }

        #[test]
        fn every_bit_of_word_survives(w in any::<[u8;32]>()) {
            let src=format!("(bool ok,bytes out)=call($echo,0,{});halt (uint256).decode(out);",literal(&w));
            run(&src,&[(0,Returned(w.to_vec()))]);
        }

        #[test]
        fn narrow_return_rejects_noncanonical_extension(n in 1usize..32, mut w in any::<[u8;32]>()) {
            w[..32-n].fill(0);
            let body=format!("halt (uint{}).decode(ret);",8*n);
            run(&reply(&w,true,&body),&[(0,Returned(w.to_vec()))]);
            w[31-n]=1;
            run(&reply(&w,true,&body),&[(0,Reverted(vec![]))]);
        }

        #[test]
        fn return_hash_has_no_prefix_or_trailer(data in data(), success in any::<bool>()) {
            let expected=Keccak256::digest(&data);
            run(&reply(&data,success,"halt keccak(ret);"),&[(0,Returned(bytes(&expected)))]);
        }

        #[test]
        fn dynamic_return_strict_consumption(data in data(), n in 1usize..34) {
            let mut raw=ethabi::encode(&[ethabi::Token::Bytes(data.clone())]);
            let body="bytes decoded=(bytes).decode(ret);halt decoded;";
            run(&reply(&raw,true,body),&[(0,Returned(bytes(&data)))]);
            raw.extend(vec![0;n]);
            run(&reply(&raw,true,body),&[(0,Reverted(vec![]))]);
        }

        #[test]
        fn dependent_call_payloads(a in data(), b in data(), ok1 in any::<bool>(), ok2 in any::<bool>()) {
            let src=format!("bytes a={};bytes b={};(bool first,bytes x)=call({},0,a);
            (bool second,bytes y)=call({},0,concat(x,b));halt concat(bytes(first),concat(bytes(second),concat(y,x)));",
                literal(&a),literal(&b),destination(ok1),destination(ok2));
            run(&src,&[(0,Returned(bytes(&[vec![ok1 as u8,ok2 as u8],a.clone(),b,a].concat())))]);
        }

        #[test]
        fn balances_follow_success_only(funds in 0u128..128, requests in prop::collection::vec((any::<bool>(),0u128..65),1..9)) {
            let mut src=String::from("bytes flags=0x;");
            let mut flags=Vec::new();
            let mut left=funds;
            for (i,(accept,amount)) in requests.into_iter().enumerate() {
                write!(src,"(bool ok{i},bytes data{i})=call({},{amount},'x');flags=concat(flags,bytes(ok{i}));",destination(accept)).unwrap();
                let paid=accept && left>=amount;
                if paid {left-=amount;}
                flags.push(paid as u8);
            }
            src.push_str("halt concat(flags,concat(bytes(balance(self())),bytes(balance($echo))));");
            run(&src,&[(funds,Returned(bytes(&[flags,word(left),word(123+funds-left)].concat())))]);
        }

        #[test]
        fn insufficient_value_differs_from_target_revert(funds in 0u128..1000, payload in prop::collection::vec(any::<u8>(),1..80)) {
            let src=format!("bytes b={};(bool ok,bytes x)=call($fail,{},b);halt concat(bytes(ok),x);",literal(&payload),funds+1);
            run(&src,&[(funds,packet(false,&[])),(funds+1,packet(false,&payload))]);
        }

        #[test]
        fn status_and_data_lifetimes_across_calls(steps in prop::collection::vec((any::<bool>(),data()),1..7)) {
            let mut src=String::new();
            for (i,(ok,data)) in steps.iter().enumerate() {
                write!(src,"bytes b{i}={};(bool ok{i},bytes x{i})=call({},0,b{i});",literal(data),destination(*ok)).unwrap();
            }
            src.push_str("bytes out=0x;");
            let mut expected=Vec::new();
            for (i,(ok,data)) in steps.iter().enumerate().rev() {
                write!(src,"out=concat(out,concat(bytes(ok{i}),x{i}));").unwrap();
                expected.push(*ok as u8);
                expected.extend(data);
            }
            src.push_str("halt out;");
            run(&src,&[(0,Returned(bytes(&expected)))]);
        }

        #[test]
        fn discarded_calls_exactly_once(steps in prop::collection::vec(0u8..4,1..11)) {
            let mut src=String::from("uint total=0;");
            let (mut count,mut total)=(0u128,0u128);
            for (i,mode) in steps.into_iter().enumerate() {
                match mode {
                    0 => src.push_str("call($fail,0,'ignored');"),
                    1 => {src.push_str("call($counter,0,0x);");count+=1;}
                    2 => {src.push_str("total=total+tick();");count+=1;total+=count;}
                    _ => {
                        write!(src,"(bool s{i},bytes x{i})=call($counter,0,0x);total=total+uint(s{i});").unwrap();
                        count+=1;
                        total+=1;
                    }
                }
            }
            src.push_str("halt total*100+tick();");
            run(&counter(&src),&[(0,Returned(word(total*100+count+1)))]);
        }

        #[test]
        fn loop_keeps_previous_result(n in 0u128..12) {
            let src="bytes b=0x;uint i=0;while{if(i==callvalue()){break;}
            (bool ok,bytes x)=call($echo,0,concat(b,bytes(i)));b=x;i=i+1;}halt b;";
            let expected:Vec<_>=(0..n).flat_map(word).collect();
            run(src,&[(n,Returned(bytes(&expected)))]);
        }
    }
}

mod performance {
    use super::*;
    use proptest::prelude::*;
    use crate::perf::{fixture, Case, Env, Cost, measure, within, num, abi, address, FUNDS};
    use revm::primitives::Address;

    #[test]
    fn benchmark_effects_and_regression_limits() {
        let f = fixture();
        let mut failures = vec![];
        let mut count = 0;
        for (key, baseline) in &f.baseline {
            let name = key.as_str();
            let case = &f.cases[name];
            let result = f.sample(name);
            let family = name.split('/').next().unwrap();
            let percent = match family {
                "pair" => 65,
                "array_literal" => 55,
                "reads" | "transfer" | "half" | "rollback" => 55,
                "batch" | "swap_v2" | "swap_v3" => 30,
                "grow" | "array_update" | "append_words" => 45,
                "middle" => 35,
                _ => 0,
            };
            let hand = Cost::read(&result.manual);
            let limit = Cost(std::array::from_fn(|i| {
                let old = baseline.0[i];
                if percent==0 { old+old.div_ceil(100) }
                else if i==5 { old }
                else { old-old.saturating_sub(hand.0[i])*percent/100 }
            }));
            let mut errors = Cost::read(&result.actual).excess(limit);
            let direct = match family {
                "affine_function" => Some("affine".to_owned()),
                "sum_calls" => Some(name.replacen("sum_calls/","sum/",1)),
                _ => None,
            };
            if let Some(other) = direct {
                let (cost,control) = measure(&f.cases[&other].source,case.value,&case.expected);
                assert_eq!(result.effects,control,"{name} vs {other}");
                let cap = Cost(std::array::from_fn(|i|cost.0[i]+LEAF[i]));
                errors.extend(Cost::read(&result.actual).excess(cap));
            }
            if !errors.is_empty() { failures.push(format!("{name}: {}",errors.join(", "))); }
            count+=1;
        }
        assert_eq!(count,88);
        assert_eq!(f.cases.len(),count);
        assert!(failures.is_empty(),"{}",failures.join("\n"));
    }


    const LEAF: [u64;6] = [2400,1800,48,576,550,96];

    const COMPACT: [u64;6] = [34000,28000,512,6000,8500,576];
    const BUFFER: [u64;6] = [73000,61000,1050,12000,18500,960];

    #[derive(Default)]
    struct Tape(Vec<u8>);

    impl Tape {
        fn push(&mut self,data: &[u8]) {
            self.0.push(0);
            self.0.extend((data.len() as u32).to_be_bytes());
            self.0.extend(data);
        }

        fn range(&mut self,op: u8,start: u32,n: u32) {
            self.push(&[start.to_be_bytes(),n.to_be_bytes()].concat());
            self.0.push(op);
        }

        fn call(&mut self,to: Address,value: u128,input: &[u8]) {
            let mut packet=input.to_vec();
            packet.extend(to.as_slice());
            packet.extend(word(value));
            packet.extend((input.len() as u32).to_be_bytes());
            self.push(&packet);
            self.0.push(5);
        }

        fn require_success(&mut self) {
            let next=self.0.len() as u32+10+14;
            self.push(&next.to_be_bytes());
            self.0.push(1);
            self.range(3,0,0);
        }
    }

    fn identity() -> Address {
        let mut addr=[0;20];
        addr[19]=4;
        Address::from(addr)
    }

    fn compare(case: Case,allowance: [u64;6]) {
        let f=fixture();
        let code=compile(&case.source);
        let (baseline,reference)=f.env.measure(&case,"handwritten",Some(&case.hand));
        let (actual,effects)=f.env.measure(&case,"Mul",Some(&code));
        assert_eq!(effects,reference,"{} downstream effects",case.name);
        within(&case.name,Cost::read(&actual),Cost::read(&baseline),allowance);
    }

    #[derive(Debug,Clone,Copy)]
    enum Use {
        Discard,
        Status,
        Data,
        Len,
        Word,
        CheckedWord,
        CheckedBytes,
    }

    fn single(to: Address,value: u128,input: &[u8],success: bool,output: &[u8],usage: Use) {
        let n=output.len() as u32;
        let mut tape=Tape::default();
        match usage {
            Use::Data | Use::CheckedBytes => tape.push(&n.to_le_bytes()),
            Use::Len => tape.push(&[0;28]),
            _ => (),
        }
        tape.call(to,value,input);
        let call=format!("call({to:#x},{value},input);");
        let mut source=format!("bytes input={};",literal(input));
        if !matches!(usage,Use::Discard) { source.push_str("(bool ok,bytes b)="); }
        source.push_str(&call);
        let mut revert=false;
        let expected=match usage {
            Use::Discard => {
                source.push_str("halt;");
                tape.range(2,0,0);
                vec![]
            }
            Use::Status => {
                source.push_str("halt ok;");
                tape.range(2,n+4,1);
                vec![success as u8]
            }
            Use::Data | Use::CheckedBytes => {
                if matches!(usage,Use::CheckedBytes) {
                    source.push_str("if(!ok){revert;}");
                    tape.require_success();
                    revert=!success;
                }
                source.push_str("halt b;");
                tape.range(2,0,n+4);
                if revert {vec![]} else {bytes(output)}
            }
            Use::Len => {
                source.push_str("halt len(b);");
                tape.range(8,28+n,4);
                tape.range(9,28,4);
                tape.range(2,0,32);
                word(n.into())
            }
            Use::Word | Use::CheckedWord => {
                assert_eq!(n,32);
                if matches!(usage,Use::CheckedWord) {
                    source.push_str("if(!ok){revert;}");
                    tape.require_success();
                    revert=!success;
                }
                source.push_str("halt uint(b);");
                tape.range(2,0,32);
                if revert {vec![]} else {output.to_vec()}
            }
        };
        let mut allowance=match usage {
            Use::Discard | Use::Status => COMPACT,
            _ => BUFFER,
        };
        allowance[5]+=input.len() as u64;
        compare(Case {name:format!("{usage:?} {to:#x} input {} output {n}",input.len()),source,value,
            expected,hand:tape.0,native:vec![],revert,calls:1},allowance);
    }

    #[test]
    fn discarded_call_near_handwritten() {
        single(identity(),0,b"abc",true,b"abc",Use::Discard);
    }

    #[test]
    fn discarded_value_transfer_near_handwritten() {
        single(Address::from([0x77;20]),17,&[],true,&[],Use::Discard);
    }

    #[test]
    fn status_only_empty_return() {
        single(Address::from([0x77;20]),0,b"unhandled",true,&[],Use::Status);
    }

    #[test]
    fn status_only_large_return() {
        let input=patterned(4096);
        single(identity(),0,&input,true,&input,Use::Status);
    }

    #[test]
    fn failed_status_only() {
        single(fixture().env.asset,0,&[0xff,0xff,0xff,0xff],false,&[],Use::Status);
    }

    #[test]
    fn checked_failure_reverts_without_payload() {
        single(fixture().env.asset,0,&[],false,&[],Use::CheckedBytes);
    }

    #[test]
    fn length_only_reply() {
        for n in [0,1,31,32,33,256,4096] {
            let b=patterned(n);
            single(identity(),0,&b,true,&b,Use::Len);
        }
    }

    #[test]
    fn direct_return_bytes() {
        for n in [0,1,20,31,32,33,255,256,257,4096] {
            let b=patterned(n);
            single(identity(),0,&b,true,&b,Use::Data);
        }
    }

    #[test]
    fn checked_return_bytes() {
        let b=patterned(65);
        single(identity(),0,&b,true,&b,Use::CheckedBytes);
    }

    #[test]
    fn word_only_reply() {
        single(identity(),0,&word(42),true,&word(42),Use::Word);
    }

    #[test]
    fn erc20_checked_balance_query() {
        let env=&fixture().env;
        let input=abi("balanceOf(address)",&[address(env.executor)]);
        single(env.asset,0,&input,true,&word(FUNDS),Use::CheckedWord);
    }

    #[test]
    fn erc20_unchecked_balance_query() {
        let env=&fixture().env;
        let input=abi("balanceOf(address)",&[address(env.executor)]);
        single(env.asset,0,&input,true,&word(FUNDS),Use::Word);
    }

    fn transfer(amount: u128,usage: Use) {
        let input=abi("transfer(address,uint256)",&[address(Address::from(runtime::USER)),num(amount)]);
        single(fixture().env.asset,0,&input,true,&word(1),usage);
    }

    #[test]
    fn discarded_token_transfer_keeps_logs_and_storage() {
        transfer(47,Use::Discard);
    }

    #[test]
    fn status_only_token_transfer_keeps_logs_and_storage() {
        transfer(113,Use::Status);
    }

    #[test]
    fn checked_token_transfer_keeps_logs_and_storage() {
        transfer(1000,Use::CheckedWord);
    }

    fn repeated_calls(schedule: &[(u8,u8)]) {
        let mut tape=Tape::default();
        let mut source=String::new();
        let mut value=0;
        let mut returned=0;
        for &(kind,amount) in schedule {
            let amount=u128::from(amount);
            let (to,input,native,reply_len)=match kind {
                0 => (identity(),word(amount),0,32),
                1 => (Address::from([0x77;20]),vec![],amount,0),
                _ => (fixture().env.asset,abi("transfer(address,uint256)",&[address(Address::from(runtime::USER)),num(amount)]),0,32),
            };
            source.push_str(&format!("call({to:#x},{native},{});",literal(&input)));
            tape.call(to,native,&input);
            tape.range(10,0,reply_len+5);
            value+=native;
            returned+=reply_len;
        }
        source.push_str("halt;");
        tape.range(2,0,0);
        let count=schedule.len() as u64;
        let allowance=[22000+25000*count,18000+21000*count,320+320*count,4000+4000*count,
            5400+6400*count,768+returned as u64];
        compare(Case {name:format!("ordered calls {schedule:?}"),source,value,expected:vec![],hand:tape.0,
            native:vec![],revert:false,calls:schedule.len()},allowance);
    }

    #[test]
    fn mixed_calls_keep_order_targets_values_and_payloads() {
        repeated_calls(&[(0,3),(2,7),(1,5),(2,11),(0,9),(1,13)]);
    }

    #[test]
    fn repeated_equal_calls_are_all_observable() {
        repeated_calls(&[(2,17);8]);
    }

    fn discard_loop(n: u128,width: usize) {
        let target=identity();
        let src=format!("bytes data={};uint i=0;while{{if(i==callvalue()){{break;}}
        call({target:#x},0,data);i=i+1;}}halt i;",literal(&patterned(width)));
        let code=compile(&src);
        let cost=|count| {
            let case=Case {name:format!("discard loop {count}x{width}"),source:src.clone(),value:count,
                expected:word(count),native:vec![],hand:vec![],revert:false,calls:count as usize};
            let (metrics,_)=fixture().env.measure(&case,"Mul",Some(&code));
            Cost::read(&metrics)
        };
        let base=cost(0);
        let actual=cost(n);
        let gas=25000+55000*n as u64;
        within(&src,actual,base,[gas,gas,0,0,gas/3,1024+2*width as u64]);
    }

    #[test]
    fn discarded_reply_storage_bounded_in_loop() {
        for n in [1,8,32,64] { discard_loop(n,256); }
    }

    #[test]
    fn discarded_empty_reply_storage_bounded_in_loop() {
        discard_loop(64,0);
    }

    #[test]
    fn downstream_transfer_rolled_back_after_guard_failure() {
        let env=&fixture().env;
        let recipient=Address::from(runtime::USER);
        let input=abi("transfer(address,uint256)",&[address(recipient),num(123)]);
        let src=format!("call({:#x},0,{});(bool ok,bytes b)=call({:#x},0,0x);
        if(!ok){{revert;}}halt 1;",env.asset,literal(&input),env.asset);
        let mut tape=Tape::default();
        tape.call(env.asset,0,&input);
        tape.range(10,0,37);
        tape.call(env.asset,0,&[]);
        tape.require_success();
        tape.push(&word(1));
        tape.range(2,4,32);
        compare(Case {name:"rollback after successful transfer".into(),source:src,value:0,
            expected:vec![],hand:tape.0,native:vec![],revert:true,calls:2},[79000,66000,1200,13000,20100,1024]);
    }

    proptest! {
        #![proptest_config(ProptestConfig {cases:16,max_shrink_iters:12,failure_persistence:None,..Default::default()})]

        #[test]
        fn arbitrary_discarded_call(input in prop::collection::vec(any::<u8>(),0..513)) {
            single(identity(),0,&input,true,&input,Use::Discard);
        }

        #[test]
        fn arbitrary_status_only(input in prop::collection::vec(any::<u8>(),0..513)) {
            single(identity(),0,&input,true,&input,Use::Status);
        }

        #[test]
        fn arbitrary_return_data(input in prop::collection::vec(any::<u8>(),0..513), checked in any::<bool>()) {
            single(identity(),0,&input,true,&input,if checked {Use::CheckedBytes} else {Use::Data});
        }

        #[test]
        fn arbitrary_word_response(input in any::<[u8;32]>()) {
            single(identity(),0,&input,true,&input,Use::CheckedWord);
        }

        #[test]
        fn arbitrary_eth_transfer(amount in 1u128..100000) {
            single(Address::from([0x77;20]),amount,&[],true,&[],Use::Status);
        }

        #[test]
        fn arbitrary_token_transfer(amount in 0u128..=FUNDS) {
            transfer(amount,Use::Discard);
        }

        #[test]
        fn arbitrary_ordered_calls(schedule in prop::collection::vec((0u8..3,any::<u8>()),1..10)) {
            repeated_calls(&schedule);
        }

        #[test]
        fn arbitrary_discard_loop(n in 1u128..49,width in 0usize..513) {
            discard_loop(n,width);
        }
    }

    mod budget_checks {
        include!("common/cost.rs");
    }
}

