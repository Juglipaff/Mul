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
