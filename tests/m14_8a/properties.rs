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
