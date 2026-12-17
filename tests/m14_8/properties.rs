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
