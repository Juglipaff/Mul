use super::*;
use proptest::prelude::*;

fn blob() -> impl Strategy<Value=Vec<u8>> {
    prop_oneof![
        prop::collection::vec(any::<u8>(),0..80),
        prop::sample::select(vec![0usize,1,19,20,31,32,33,63,64,65])
            .prop_flat_map(|n| prop::collection::vec(any::<u8>(),n))
    ]
}

fn abi_list(xs: &[u128]) -> Token {
    Token::Array(xs.iter().copied().map(num).collect())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 40, failure_persistence: None, ..Default::default() })]

    #[test]
    fn generated_live_intervals_match_snapshot_model(
        seed in 0u128..1000, edits in prop::collection::vec((0usize..5,0usize..5,0u8..4,1u128..50),1..23)
    ) {
        let mut state = [0u128;5];
        let mut source = String::new();
        for (i,x) in state.iter_mut().enumerate() {
            *x = seed+i as u128;
            source.push_str(&format!("uint v{i}=callvalue()+{i};"));
        }
        for (dst,src,op,k) in edits {
            let (a,b) = (state[dst],state[src]);
            let (rhs,result) = match op {
                0 => ("a+b+k",a+b+k),
                1 => ("a^(b+k)",a^(b+k)),
                2 => ("(a+k)%k+b", (a+k)%k+b),
                _ => ("b+k",b+k),
            };
            source.push_str(&format!("{{uint a=v{dst};uint b=uint(bytes(v{src}));uint k={k};v{dst}={rhs};}}"));
            state[dst] = result;
        }
        source.push_str("halt (uint256,uint256,uint256,uint256,uint256).encode(v0,v1,v2,v3,v4);");
        check(&source,seed,Returned(bytes(&encode(&state.map(num)))));
    }

    #[test]
    fn branch_pressure_does_not_change_live_through_values(
        seed in 0u128..100, flags in prop::collection::vec(any::<bool>(),1..13)
    ) {
        let mut source = String::from("uint x=callvalue();uint y=x+1;uint z=x+2;");
        let (mut x,mut y,z) = (seed,seed+1,seed+2);
        for flag in flags {
            let key = if flag {seed} else {seed+1};
            source.push_str(&format!("if(callvalue()=={key}){{uint a=uint(bytes(y+z));x=x+a;}}
                else{{uint[] a=[x,y];y=a[0]+a[1];}}"));
            if flag { x += y+z; } else { y += x; }
        }
        source.push_str("halt (uint256,uint256,uint256).encode(x,y,z);");
        check(&source,seed,Returned(bytes(&encode(&[num(x),num(y),num(z)]))));
    }

    #[test]
    fn loop_carried_state_matches_host(n in 0u128..24, skip in 2u128..7, stop in 1u128..25) {
        let source = format!("uint i=0;uint a=1;uint b=2;while{{if(i==callvalue()){{break;}}
            i=i+1;if(i=={stop}){{break;}}if(i%{skip}==0){{continue;}}
            uint old=uint(bytes(a));a=b+i;b=old+b;}}halt (uint256,uint256,uint256).encode(a,b,i);");
        let (mut a,mut b) = (1,2);
        for i in 1..=n.min(stop-1) {
            if i%skip!=0 { (a,b) = (b+i,a+b); }
        }
        check(&source,n,Returned(bytes(&encode(&[num(a),num(b),num(n.min(stop))]))));
    }

    #[test]
    fn generated_array_updates_keep_original_snapshot(
        edits in prop::collection::vec((0usize..4,0usize..4,1u128..64),1..12)
    ) {
        let original = [5u128,11,17,23];
        let mut current = original;
        let mut source = String::from("uint[] a=[5,11,17,23];uint[] b=a;");
        for (i,j,k) in edits {
            source.push_str(&format!("b[uint(bytes(uint({i})))]=b[{j}]+a[{i}]+{k};"));
            current[i] = current[j]+original[i]+k;
        }
        source.push_str("halt (uint256[],uint256[]).encode(a,b);");
        check(&source,0,Returned(bytes(&encode(&[abi_list(&original),abi_list(&current)]))));
    }

    #[test]
    fn varying_payloads_survive_nested_calls(a in blob(), b in blob(), c in blob()) {
        let source = format!("fn join(bytes x,bytes y)->bytes{{return concat(x,y);}}
            bytes a={};bytes b={};bytes c={};halt join(join(a,b),join(c,a));",literal(&a),literal(&b),literal(&c));
        check(&source,0,Returned(bytes(&[a.clone(),b,c,a].concat())));
    }

    #[test]
    fn decode_keeps_dynamic_tails_live_across_another_decode(a in blob(), b in blob(), n in any::<u64>()) {
        let input = encode(&[Token::Bytes(a.clone()),num(n.into()),Token::Bytes(b.clone())]);
        let source = format!("(bytes a,uint x,bytes b)=(bytes,uint256,bytes).decode({});
            (uint y,bytes c)=(uint256,bytes).decode((uint256,bytes).encode(x+1,b));
            halt (bytes,uint256,bytes,uint256,bytes).encode(c,x,a,y,b);",literal(&input));
        let expected = encode(&[Token::Bytes(b.clone()),num(n.into()),Token::Bytes(a),num(n as u128+1),Token::Bytes(b)]);
        check(&source,0,Returned(bytes(&expected)));
    }

    #[test]
    fn call_order_and_discarded_results_match_counter(pattern in prop::collection::vec(any::<bool>(),1..13)) {
        let mut body = String::from("uint sum=0;");
        let mut expected = 0;
        for (i,keep) in pattern.iter().enumerate() {
            if *keep {
                body.push_str("{uint t=tick();sum=sum*17+t;}");
                expected = expected*17+i as u128+1;
            } else {
                body.push_str("tick();");
            }
        }
        body.push_str("halt sum*17+tick();");
        check(&counter(&body),0,Returned(word(expected*17+pattern.len() as u128+1)));
    }

    #[test]
    fn recursion_preserves_each_callers_snapshot(depth in 0u128..12, seed in 1u128..100) {
        let source = format!("fn f(uint n,uint x)->uint{{if(n==0){{return x;}}
            uint saved=uint(bytes(x+n));uint child=f(n-1,x+2);return child*3+saved;}}
            halt f(callvalue(),{seed});");
        let mut expected = seed+2*depth;
        for level in (0..depth).rev() {
            expected = expected*3+seed+level+depth;
        }
        check(&source,depth,Returned(word(expected)));
    }

    #[test]
    fn temporary_width_changes_preserve_all_output_bits(n in any::<u128>(), flip in any::<bool>()) {
        let source = format!("uint x=~callvalue();address who=caller();bool flag={flip};
            {{bytes tmp=bytes(x);if(uint(tmp)!=x){{revert;}}}}
            {{bytes tmp=bytes(flag);flag=bool(tmp);}}
            {{bytes tmp=bytes(who);who=address(tmp);}}
            halt (uint256,address,bool).encode(x,who,flag);");
        let expected = encode(&[Token::Uint(!ethabi::Uint::from(n)),Token::Address(runtime::USER.into()),Token::Bool(flip)]);
        check(&source,n,Returned(bytes(&expected)));
    }

    #[test]
    fn prior_work_cannot_hide_traps(n in 1usize..10, bad in 3u128..50) {
        let body = "{uint tmp=uint(bytes(x));x=tmp+1;}".repeat(n);
        let source = format!("uint x=1;uint[] xs=[2,3,4];{body}x=xs[callvalue()];halt x;");
        check(&source,bad,Reverted(vec![]));
    }
}
