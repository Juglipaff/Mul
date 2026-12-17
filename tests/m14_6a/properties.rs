use super::*;
use ethabi::{encode, Token};
use proptest::prelude::*;
use sha3::{Digest, Keccak256};
use std::fmt::Write;

fn payload() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        prop::sample::select(vec![0usize,1,19,20,21,31,32,33,63,64,65,127,128,129,255,256,257]),
        0usize..193
    ].prop_flat_map(|n| prop::collection::vec(any::<u8>(),n))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 32, max_shrink_iters: 48, failure_persistence: None, ..Default::default() })]

    #[test]
    fn rotating_snapshots_follow_value_semantics(seed in payload(), ops in prop::collection::vec((0u8..6,any::<u8>()),1..16)) {
        let mut src = format!("bytes a={};bytes b='keep';bytes c=0x;",blob(&seed));
        let (mut a,mut b,mut c) = (seed,b"keep".to_vec(),Vec::new());
        for (op,x) in ops {
            match op {
                0 => { src.push_str("b=a;"); b=a.clone(); }
                1 => { src.push_str("c=b;"); c=b.clone(); }
                2 => {
                    write!(src,"{{bytes t=concat(a,{});a=t;}}",blob(&[x])).unwrap();
                    a.push(x);
                }
                3 => {
                    let start = x as usize % (a.len()+1);
                    write!(src,"a=slice(a,{start},{});",a.len()-start).unwrap();
                    a=a[start..].to_vec();
                }
                4 => {
                    src.push_str("{bytes tmp=keccak(a);a=b;b=tmp;}");
                    let digest=Keccak256::digest(&a).to_vec();
                    a=b;
                    b=digest;
                }
                _ => { src.push_str("{bytes tmp=a;a=c;c=tmp;}"); std::mem::swap(&mut a,&mut c); }
            }
        }
        src.push_str("bytes[] values=[a,b,c];halt values;");
        run(&src,0,Returned(blobs(&[a,b,c])));
    }

    #[test]
    fn loop_keeps_selected_generations(seed in payload(), rounds in 1u128..12, pick in 0u128..12) {
        let chosen=pick%rounds;
        let src=format!("bytes seed={};bytes first=0x;bytes last=0x;uint i=0;
            while{{if(i==callvalue()){{break;}}bytes t=concat(seed,bytes(i));
            if(i=={chosen}){{first=t;}}last=t;i=i+1;}}bytes[] result=[seed,first,last];halt result;",blob(&seed));
        let item=|i| [seed.clone(),word(i)].concat();
        run(&src,rounds,Returned(blobs(&[seed.clone(),item(chosen),item(rounds-1)])));
    }

    #[test]
    fn temporary_encoding_matches_independent_wire_format(a in payload(), b in payload(), n in any::<u64>()) {
        let src=format!("bytes a={};bytes b={};bytes wire=(bytes,uint256,bytes).encode(a,callvalue(),b);
            bytes changed=concat(b,a);(bytes x,uint k,bytes y)=(bytes,uint256,bytes).decode(wire);
            bytes[] result=[wire,y,changed,bytes(k),x];halt result;",blob(&a),blob(&b));
        let wire=encode(&[Token::Bytes(a.clone()),Token::Uint(n.into()),Token::Bytes(b.clone())]);
        let changed=[b.clone(),a.clone()].concat();
        run(&src,n.into(),Returned(blobs(&[wire,b,changed,word(n.into()),a])));
    }

    #[test]
    fn independent_rolling_hash(seed in payload(), n in 0u128..13) {
        let src=format!("bytes h={};uint i=0;while{{if(i==callvalue()){{break;}}
            h=keccak(concat(h,bytes(i)));i=i+1;}}halt h;",blob(&seed));
        let mut digest=seed;
        for i in 0..n {
            digest=Keccak256::digest([digest,word(i)].concat()).to_vec();
        }
        run(&src,n,Returned(bytes(&digest)));
    }

    #[test]
    fn overlap_after_slice_and_reallocation(a in payload(), b in payload(), offset in any::<u16>()) {
        let cut=usize::from(offset)%(a.len()+1);
        let src=format!("bytes original={};bytes left=slice(original,0,{cut});
            bytes right=slice(original,{cut},{});bytes next=concat(right,{});
            original=concat(next,left);halt concat(left,original);",blob(&a),a.len()-cut,blob(&b));
        run(&src,0,Returned(bytes(&[a.as_slice(),&b,&a[..cut]].concat())));
    }

    #[test]
    fn mixed_call_status_and_data_lifetimes(schedule in prop::collection::vec((any::<bool>(),payload()),1..8)) {
        let mut src=String::from("bytes[] kept=bytes[]();");
        let mut expected=Vec::new();
        for (success,data) in schedule {
            let target=if success {"$echo"} else {"$fail"};
            write!(src,"{{(bool ok,bytes b)=call({target},0,{});push(kept,concat(bytes(ok),b));}}",blob(&data)).unwrap();
            expected.push([vec![u8::from(success)],data].concat());
        }
        src.push_str("halt kept;");
        run(&src,0,Returned(blobs(&expected)));
    }

    #[test]
    fn loop_control_and_revert_payload(n in 1u128..16, stop in 0u128..18, fail in any::<bool>()) {
        let exit=if fail {"revert saved;"} else {"break;"};
        let src=format!("bytes saved=0x;uint i=0;while{{if(i==callvalue()){{break;}}
            bytes t=concat(bytes(i),'!');i=i+1;if(i%3==0){{continue;}}
            saved=t;if(i=={stop}){{{exit}}}}}halt saved;");
        let mut last=Vec::new();
        let mut reverted=false;
        for i in 1..=n {
            if i%3==0 { continue; }
            last=[word(i-1),vec![33]].concat();
            if i==stop { reverted=fail; break; }
        }
        run(&src,n,if reverted {Reverted(bytes(&last))} else {Returned(bytes(&last))});
    }

    #[test]
    fn dirty_predecessor_cannot_mask_invalid_width(data in payload(), width in 0usize..66) {
        let src=format!("bytes b=bytes(callvalue());uint saved=uint(b);b=concat({},bytes(saved));
            b=slice(b,0,{});halt uint(b);",blob(&data),width);
        let mut raw=data;
        raw.extend(word(71));
        let result=if width==32 {Returned(raw[..32].to_vec())} else {Reverted(vec![])};
        run(&src,71,result);
    }
}
