use super::*;
use ethabi::{Token,encode};
use proptest::prelude::*;

fn data() -> impl Strategy<Value=Vec<u8>> {
    prop_oneof![0usize..97,prop::sample::select(vec![0usize,1,19,20,21,31,32,33,63,64,65,127,128,129])]
        .prop_flat_map(|n|prop::collection::vec(any::<u8>(),n))
}

fn records(min: usize) -> impl Strategy<Value=Vec<(u128,Vec<u8>)>> {
    prop::collection::vec((any::<u128>(),data()),min..=5)
}

proptest! {
    #![proptest_config(ProptestConfig {cases:24,max_shrink_iters:24,failure_persistence:None,..Default::default()})]

    #[test]
    fn record_encoding_matches_reference(xs in records(0)) {
        let src=format!("{}halt (Row[]).encode(rows);",rows_source(&xs));
        run(&src,&[(0,encoded(&[rows_token(&xs)]))]);
    }

    #[test]
    fn reference_frames_decode_to_exact_values(xs in records(0)) {
        let raw=encode(&[rows_token(&xs)]);
        decode(&format!("{ROWS}halt rows;"),&raw,Returned(rows_value(&xs)));
    }

    #[test]
    fn random_access_uses_element_relative_base(xs in records(1), pick in 0usize..100) {
        let i=pick%xs.len();
        let raw=encode(&[rows_token(&xs)]);
        let src=format!("bytes raw={};{ROWS}halt rows[callvalue()].memo;",payload(&raw));
        run(&src,&[(i as u128,Returned(bytes(&xs[i].1)))]);
    }

    #[test]
    fn replacing_tail_relocates_successors_without_changing_source(
        mut xs in records(1), pick in 0usize..100, next in data()
    ) {
        let i=pick%xs.len();
        let raw=encode(&[rows_token(&xs)]);
        let src=format!("bytes raw={};{ROWS}rows[callvalue()].memo={};
            halt concat((Row[]).encode(rows),raw);",payload(&raw),payload(&next));
        xs[i].1=next;
        run(&src,&[(i as u128,Returned(bytes(&[encode(&[rows_token(&xs)]),raw].concat())))]);
    }

    #[test]
    fn expanded_head_between_dynamic_tails(a in data(), b in data(), x in any::<u64>()) {
        let src=format!("uint[2] pair=[callvalue(),42];halt (bytes,uint256[2],bytes).encode({},pair,{});",
            payload(&a),payload(&b));
        let args=[blob(&a),Token::FixedArray(vec![uint(x.into()),uint(42)]),blob(&b)];
        run(&src,&[(x.into(),encoded(&args))]);
        decode("(bytes a,uint[2] pair,bytes b)=(bytes,uint256[2],bytes).decode(raw);
            halt concat(concat(b,bytes(pair[0])),a);",&encode(&args),Returned(bytes(&[b,word(x.into()),a].concat())));
    }

    #[test]
    fn ragged_arrays_retain_empty_children(groups in prop::collection::vec(prop::collection::vec(any::<u32>(),0..5),1..5)) {
        let init=groups.iter().map(|g|if g.is_empty() {"uint[]()".to_owned()} else {
            format!("[{}]",g.iter().map(u32::to_string).collect::<Vec<_>>().join(","))
        }).collect::<Vec<_>>().join(",");
        let token=Token::Array(groups.iter().map(|g|Token::Array(g.iter().map(|&n|uint(n.into())).collect())).collect());
        let args=[token];
        run(&format!("uint[][] xs=[{init}];halt (uint256[][]).encode(xs);"),&[(0,encoded(&args))]);
        let items=groups.iter().map(|g|sequence(&g.iter().map(|&n|word(n.into())).collect::<Vec<_>>())).collect::<Vec<_>>();
        decode("uint[][] xs=(uint256[][]).decode(raw);halt xs;",&encode(&args),Returned(sequence(&items)));
    }

    #[test]
    fn runtime_split_and_repeated_tails(data in data(), seed in 0usize..256) {
        let src=format!("bytes raw={};bytes a=slice(raw,0,callvalue());
            bytes b=slice(raw,callvalue(),len(raw)-callvalue());bytes[] xs=[b,a,b];
            halt (bytes[],bytes).encode(xs,a);",payload(&data));
        let cases=[0,seed%(data.len()+1),data.len()].map(|i|{
            let (a,b)=data.split_at(i);
            (i as u128,encoded(&[Token::Array(vec![blob(b),blob(a),blob(b)]),blob(a)]))
        });
        run(&src,&cases);
    }

    #[test]
    fn call_roundtrip_preserves_all_fields(xs in records(0), tag in data()) {
        let src=format!("{}(bool ok,bytes raw)=call({},0,(Row[],bytes).encode(rows,{}));
            if(!ok){{revert;}}(Row[] out,bytes label)=(Row[],bytes).decode(raw);
            halt (bytes,Row[]).encode(label,out);",rows_source(&xs),literal(&runtime::ECHO),payload(&tag));
        run(&src,&[(0,encoded(&[blob(&tag),rows_token(&xs)]))]);
    }

    #[test]
    fn noncanonical_element_offset_rejected(xs in records(1), seed in 0usize..100, delta in 1u128..64) {
        let raw=encode(&[rows_token(&xs)]);
        let index=2+seed%xs.len();
        let old=u128::from_be_bytes(raw[index*32+16..index*32+32].try_into().unwrap());
        let body=format!("{ROWS}halt len(rows);");
        decode(&body,&raw,Returned(word(xs.len() as u128)));
        rejects(&body,&replace_word(&raw,index,old+delta));
    }

    #[test]
    fn unobserved_padding_still_checked(mut xs in records(1), dirty in 1u8..=255) {
        xs.push((9,vec![1;33]));
        let mut raw=encode(&[rows_token(&xs)]);
        let body=format!("{ROWS}halt rows[0].id;");
        decode(&body,&raw,Returned(word(xs[0].0)));
        *raw.last_mut().unwrap()=dirty;
        rejects(&body,&raw);
    }

    #[test]
    fn every_proper_prefix_invalid(xs in records(0), seed in any::<usize>()) {
        let raw=encode(&[rows_token(&xs)]);
        rejects(&format!("{ROWS}halt 1;"),&raw[..seed%raw.len()]);
    }

    #[test]
    fn excess_bytes_never_accepted(xs in records(0), extra in prop::collection::vec(any::<u8>(),1..65)) {
        let mut raw=encode(&[rows_token(&xs)]);
        raw.extend(extra);
        rejects(&format!("{ROWS}halt len(rows);"),&raw);
    }

    #[test]
    fn dynamic_narrow_field_checks_before_encoding(memo in data(), n in 0u128..256, high in 1u128..65536) {
        let src=format!("struct Row {{uint id;bytes memo;}}Row[] rows=[Row(0,0x),Row(callvalue(),{})];
            halt ((uint8,bytes)[]).encode(rows);",payload(&memo));
        run(&src,&[(n,encoded(&[Token::Array(vec![row(0,&[]),row(n,&memo)])])),(n+high*256,Reverted(vec![]))]);
    }
}
