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
