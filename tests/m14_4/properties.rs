use super::*;
use proptest::prelude::*;
use ethabi::{Token,encode,Uint};

fn expected_word(value: Option<u128>) -> Outcome {
    value.map_or_else(|| Reverted(vec![]),|n| Returned(word(n)))
}

fn blob() -> impl Strategy<Value=Vec<u8>> {
    prop_oneof![
        prop::collection::vec(any::<u8>(),0..75),
        prop::sample::select(vec![0usize,1,2,19,20,21,31,32,33,63,64,65])
            .prop_flat_map(|n| prop::collection::vec(any::<u8>(),n)),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 40, failure_persistence: None, ..Default::default() })]

    #[test]
    fn repeated_nonzero_checks_follow_the_current_version(
        seed in 0u128..8, edits in prop::collection::vec((0u8..4,0u128..8),1..10)
    ) {
        let mut src = String::from("uint d=callvalue();uint acc=0;");
        let mut d = seed;
        let mut total = Some(0u128);
        for (op,k) in edits {
            match op {
                0 => { src.push_str(&format!("d={k};")); d=k; }
                1 => { src.push_str(&format!("if(callvalue()<{k}){{d=0;}}")); if seed<k { d=0; } }
                2 => { src.push_str("d=d+1;"); d+=1; }
                _ => (),
            }
            src.push_str("acc=acc+100/d+17%d;");
            total=total.and_then(|x| (d!=0).then(|| x+100/d+17%d));
        }
        src.push_str("halt acc;");
        run(&src,&[(seed,expected_word(total))]);
    }

    #[test]
    fn short_circuit_paths_keep_required_divisor_checks(
        n in 0u128..12, threshold in 0u128..12, and in any::<bool>()
    ) {
        let op = if and {"&&"} else {"||"};
        let src = format!("uint d=callvalue();halt d<{threshold} {op} 60/d>3;");
        let left = n<threshold;
        let outcome = if left!=and { Returned(vec![left as u8]) }
            else if n==0 { Reverted(vec![]) } else { Returned(vec![(60/n>3) as u8]) };
        run(&src,&[(n,outcome)]);
    }

    #[test]
    fn full_width_divisor_uses_every_bit(bit in 0usize..256, clear in any::<bool>()) {
        let value = Uint::one()<<bit;
        let raw = encode(&[Token::Uint(value)]);
        let src = format!("uint d=uint({});uint q=d/d;if(callvalue()>0){{d=d-d;}}halt q+9%d;",literal(&raw));
        let expected = if clear {Reverted(vec![])} else {
            Returned(encode(&[Token::Uint(Uint::one()+Uint::from(9u8)%value)]))
        };
        run(&src,&[(clear as u128,expected)]);
    }

    #[test]
    fn index_and_array_versions_follow_mutations(
        seed in 0usize..5, ops in prop::collection::vec((0u8..6,0usize..5),1..12)
    ) {
        let mut src = String::from("uint[] a=[5,7,11];uint i=callvalue();uint sum=0;");
        let mut a = vec![5u128,7,11];
        let mut i = seed;
        let mut sum = Some(0u128);
        for (op,k) in ops {
            match op {
                0 => { src.push_str(&format!("push(a,{k});")); a.push(k as u128); }
                1 => { src.push_str("pop(a);"); if a.pop().is_none() { sum=None; } }
                2 => { src.push_str(&format!("i={k};")); i=k; }
                3 => { src.push_str("a=[13,17];"); a=vec![13,17]; }
                4 => {
                    src.push_str(&format!("a[i]={k};"));
                    if let Some(slot)=a.get_mut(i) { *slot=k as u128; } else { sum=None; }
                }
                _ => (),
            }
            src.push_str("sum=sum+a[i];");
            sum=sum.and_then(|s| a.get(i).map(|v| s+v));
        }
        src.push_str("halt sum;");
        run(&src,&[(seed as u128,expected_word(sum))]);
    }

    #[test]
    fn shrinking_loop_rechecks_bounds(n in 0usize..9, index in 0usize..6) {
        let src = format!("uint[] a=[1,2,3,4,5];uint i=0;uint sum=0;
            while{{if(i==callvalue()){{break;}}sum=sum+a[{index}];pop(a);i=i+1;}}halt sum;");
        let valid = n==0 || index+n<=5;
        run(&src,&[(n as u128,expected_word(valid.then_some((n*(index+1)) as u128)))]);
    }

    #[test]
    fn repeated_slices_respect_both_arguments(data in blob(), start in 0usize..50, n in 0usize..40, extra in 0usize..5) {
        let src = format!("bytes b={};uint i=callvalue();bytes x=slice(b,i,{n});halt concat(x,slice(b,i,{n}+{extra}));",literal(&data));
        let expected = if start+n+extra<=data.len() {
            Returned(bytes(&[&data[start..start+n],&data[start..start+n+extra]].concat()))
        } else { Reverted(vec![]) };
        run(&src,&[(start as u128,expected)]);
    }

    #[test]
    fn additions_wrapping_to_small_values_never_prove_bounds(k in 1u128..32, overshoot in 0u128..8) {
        let src = format!("uint n=0-callvalue();uint i={};if(n+i>40){{revert 'sum';}}halt slice(bytes(uint(1)),i,n);",k+overshoot);
        run(&src,&[(k,Reverted(vec![]))]);
    }

    #[test]
    fn bytes_cast_width_is_exact(data in blob(), kind in 0u8..4) {
        let (ty,width) = match kind {0=>("uint",32),1=>("sint",32),2=>("address",20),_=>("bool",1)};
        let src = format!("bytes b={};halt {ty}(b);",literal(&data));
        let expected = if data.len()!=width { Reverted(vec![]) }
            else if kind==3 { Returned(vec![(data[0]!=0) as u8]) } else { Returned(data) };
        run(&src,&[(0,expected)]);
    }

    #[test]
    fn equal_width_join_preserves_selected_bytes(a in any::<u128>(), b in any::<u128>()) {
        let src = format!("bytes x=bytes(uint({a}));if(callvalue()!=0){{x=bytes(uint({b}));}}halt uint(x);");
        run(&src,&[(0,Returned(word(a))),(1,Returned(word(b)))]);
    }

    #[test]
    fn repeated_abi_unsigned_narrowing_is_width_specific(
        large in 2usize..17, small in 1usize..16, n in any::<u128>()
    ) {
        let src = format!("uint x=callvalue();bytes a=(uint{}).encode(x);bytes b=(uint{}).encode(x);halt concat(a,b);",large*8,small*8);
        let bits = large.min(small)*8;
        for value in [n,(1u128<<bits)-1,1u128<<bits] {
            let expected = if value < 1u128<<bits { Returned(bytes(&[word(value),word(value)].concat())) }
                else { Reverted(vec![]) };
            run(&src,&[(value,expected)]);
        }
    }

    #[test]
    fn array_abi_validation_matches_each_element(values in prop::collection::vec(0u128..280,1..10)) {
        let items = values.iter().map(u128::to_string).collect::<Vec<_>>().join(",");
        let src = format!("uint[] xs=[{items}];halt (uint8[]).encode(xs);");
        let expected = if values.iter().all(|n| *n<256) {
            let array = Token::Array(values.into_iter().map(|n|Token::Uint(n.into())).collect());
            Returned(bytes(&encode(&[array])))
        } else { Reverted(vec![]) };
        run(&src,&[(0,expected)]);
    }

    #[test]
    fn dynamic_decode_still_rejects_padding_after_valid_decode(
        data in prop::collection::vec(any::<u8>(),1..32), dirty in 1u8..=255
    ) {
        let canonical = encode(&[Token::Bytes(data.clone())]);
        let mut bad = canonical.clone();
        *bad.last_mut().unwrap()=dirty;
        let src = format!("bytes b={};bytes x=(bytes).decode(b);if(callvalue()!=0){{b={};}}
            bytes y=(bytes).decode(b);halt concat(x,y);",literal(&canonical),literal(&bad));
        run(&src,&[(0,Returned(bytes(&[data.clone(),data].concat()))),(1,Reverted(vec![]))]);
    }

    #[test]
    fn repeated_effectful_divisors_do_not_share_results(n in 1u128..9, stop in 0u128..11) {
        let mut body = String::from("uint sum=0;");
        for _ in 0..n { body.push_str("sum=sum+100/(tick()^callvalue());"); }
        body.push_str("halt sum*100+tick();");
        let expected = if (1..=n).contains(&stop) { Reverted(vec![]) } else {
            Returned(word((1..=n).map(|i|100/(i^stop)).sum::<u128>()*100+n+1))
        };
        run(&counter(&body),&[(stop,expected)]);
    }
}
