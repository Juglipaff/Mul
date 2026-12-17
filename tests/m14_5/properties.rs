use super::*;
use ethabi::{Token, Uint, encode};
use proptest::prelude::*;

fn payload() -> impl Strategy<Value=Vec<u8>> {
    prop_oneof![
        3 => prop::sample::select(vec![0usize,1,19,20,31,32,33,63,64,65,95,96,97]),
        2 => 0usize..129,
    ].prop_flat_map(|size| prop::collection::vec(any::<u8>(),size))
}

proptest! {
    #![proptest_config(ProptestConfig { cases:32, failure_persistence:None, ..Default::default() })]

    #[test]
    fn arbitrary_word_with_dynamic_siblings(w in any::<[u8;32]>(), a in payload(), b in payload()) {
        let source = format!("bytes a={};bytes b={};bytes w={};halt (bytes,uint256,bytes).encode(a,uint(w),b);",
            literal(&a),literal(&b),literal(&w));
        let tokens = [blob(&a),Token::Uint(Uint::from_big_endian(&w)),blob(&b)];
        run(&source,&[(0,encoded(&tokens))]);
        decode("(bytes a,uint n,bytes b)=(bytes,uint256,bytes).decode(raw);halt (bytes,bytes,uint256).encode(b,a,n);",
            &encode(&tokens),encoded(&[blob(&b),blob(&a),tokens[1].clone()]));
    }

    #[test]
    fn fixed_bytes_between_tails(data in prop::collection::vec(any::<u8>(),1..=32), tail in payload()) {
        let n = data.len();
        let src = format!("bytes d={};bytes t={};halt (bytes,bytes{n},bytes).encode(t,d,t);",literal(&data),literal(&tail));
        let args = [blob(&tail),Token::FixedBytes(data.clone()),blob(&tail)];
        run(&src,&[(0,encoded(&args))]);
        decode(&format!("(bytes a,bytes d,bytes b)=(bytes,bytes{n},bytes).decode(raw);halt d;"),
            &encode(&args),Returned(bytes(&data)));
    }

    #[test]
    fn narrow_unsigned_round_trip_and_first_illegal_bit(n in 1usize..32, mut w in any::<[u8;32]>()) {
        w[..32-n].fill(0);
        let bits = n*8;
        let src = format!("uint x=(uint{bits}).decode(raw);halt x;");
        decode(&src,&w,Returned(w.to_vec()));
        let enc = format!("halt (uint{bits}).encode(uint(raw));");
        decode(&enc,&w,Returned(bytes(&w)));
        w[31-n]=1;
        rejects(&src,&w);
        rejects(&enc,&w);
    }

    #[test]
    fn signed_extension_depends_on_sign_bit(n in 1usize..32, mut w in any::<[u8;32]>()) {
        let sign = if w[32-n]&128==0 {0} else {255};
        w[..32-n].fill(sign);
        let src = format!("sint x=(int{}).decode(raw);halt x;",n*8);
        decode(&src,&w,Returned(w.to_vec()));
        w[31-n]^=1;
        rejects(&src,&w);
    }

    #[test]
    fn arrays_have_independent_tails(items in prop::collection::vec(payload(),0..6)) {
        let mut src = String::from("bytes[] xs=bytes[]();");
        for (i,v) in items.iter().enumerate() {
            src.push_str(&format!("bytes v{i}={};push(xs,v{i});",literal(v)));
        }
        src.push_str("halt (bytes[]).encode(xs);");
        let args = [Token::Array(items.iter().map(|v|blob(v)).collect())];
        run(&src,&[(0,encoded(&args))]);
        decode("bytes[] xs=(bytes[]).decode(raw);halt xs;",&encode(&args),
            Returned(sequence(&items.iter().map(|v|bytes(v)).collect::<Vec<_>>())));
    }

    #[test]
    fn ragged_word_arrays(rows in prop::collection::vec(prop::collection::vec(any::<u16>(),0..6),0..5)) {
        let mut src = String::from("uint[][] xs=uint[][]();");
        let mut packed = vec![];
        let mut args = vec![];
        for (i,row) in rows.iter().enumerate() {
            src.push_str(&format!("uint[] r{i}=uint[]();"));
            for v in row { src.push_str(&format!("push(r{i},{v});")); }
            src.push_str(&format!("push(xs,r{i});"));
            args.push(Token::Array(row.iter().map(|&v|uint(v.into())).collect()));
            packed.push(sequence(&row.iter().map(|&v|word(v.into())).collect::<Vec<_>>()));
        }
        src.push_str("halt (uint256[][]).encode(xs);");
        let tokens = [Token::Array(args)];
        run(&src,&[(0,encoded(&tokens))]);
        decode("uint[][] xs=(uint256[][]).decode(raw);halt xs;",&encode(&tokens),Returned(sequence(&packed)));
    }

    #[test]
    fn dynamic_struct_arrays(rows in prop::collection::vec((any::<u32>(),payload()),1..5)) {
        let mut src = String::from("struct R {uint n;bytes b;}R[] xs=R[]();");
        let mut packed = vec![];
        let mut args = vec![];
        for (i,(n,b)) in rows.iter().enumerate() {
            src.push_str(&format!("bytes b{i}={};push(xs,R({n},b{i}));",literal(b)));
            args.push(Token::Tuple(vec![uint((*n).into()),blob(b)]));
            packed.push(bytes(&[word((*n).into()),bytes(b)].concat()));
        }
        src.push_str("halt (R[]).encode(xs);");
        let tokens = [Token::Array(args)];
        run(&src,&[(0,encoded(&tokens))]);
        decode("struct R {uint n;bytes b;}R[] xs=((uint256,bytes)[]).decode(raw);halt xs;",
            &encode(&tokens),Returned(sequence(&packed)));
    }

    #[test]
    fn mutated_offset_invalidates_whole_result(a in payload(), b in payload(), bit in 0usize..256, index in 0usize..2) {
        let mut raw = encode(&[blob(&a),blob(&b)]);
        raw[32*index+bit/8]^=1<<(bit%8);
        rejects("(bytes x,bytes y)=(bytes,bytes).decode(raw);halt x;",&raw);
    }

    #[test]
    fn malformed_nested_count_or_offset(items in prop::collection::vec(payload(),1..6), i in any::<usize>()) {
        let mut raw = encode(&[Token::Array(items.iter().map(|v|blob(v)).collect())]);
        raw[(1+i%(1+items.len()))*32+31]^=1;
        rejects("bytes[] xs=(bytes[]).decode(raw);halt len(xs);",&raw);
    }

    #[test]
    fn nonzero_right_padding_rejected(data in prop::collection::vec(any::<u8>(),1..32), v in 1u8..=255, i in any::<usize>()) {
        let mut raw = encode(&[blob(&data)]);
        raw[64+data.len()+i%(32-data.len())]=v;
        rejects("bytes x=(bytes).decode(raw);halt (bytes).encode(x);",&raw);
    }

    #[test]
    fn strict_consumption_of_complete_frame(a in payload(), b in payload(), i in any::<usize>(), extra in prop::collection::vec(any::<u8>(),1..65)) {
        let raw = encode(&[blob(&a),uint(5),blob(&b)]);
        let src = "(bytes x,uint n,bytes y)=(bytes,uint256,bytes).decode(raw);halt n;";
        rejects(src,&raw[..i%raw.len()]);
        rejects(src,&[raw,extra].concat());
    }

    #[test]
    fn unaligned_subslice_ignores_neighbors(prefix in payload(), data in payload(), suffix in payload()) {
        let raw = encode(&[blob(&data)]);
        let src = format!("bytes x=(bytes).decode(slice(raw,{},{}));halt x;",prefix.len(),raw.len());
        decode(&src,&[prefix,raw,suffix].concat(),Returned(bytes(&data)));
    }

    #[test]
    fn late_narrowing_failure(values in prop::collection::vec(any::<u8>(),1..12), i in any::<usize>()) {
        let mut items: Vec<_> = values.iter().map(|&v|uint(v.into())).collect();
        items[i%values.len()]=uint(256);
        rejects("uint[] xs=(uint8[]).decode(raw);halt len(xs);",&encode(&[Token::Array(items)]));
    }

    #[test]
    fn repeated_runtime_arguments_preserve_call_order(n in 1usize..8) {
        let types = vec!["uint256";n].join(",");
        let args = vec!["tick()";n].join(",");
        let src = counter(&format!("halt ({types}).encode({args});"));
        run(&src,&[(0,encoded(&(1..=n).map(|i|uint(i as u128)).collect::<Vec<_>>()))]);
    }
}
