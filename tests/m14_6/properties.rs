use super::*;
use proptest::prelude::*;
use sha3::{Digest,Keccak256};
use std::fmt::Write;

fn payload() -> impl Strategy<Value=Vec<u8>> {
    prop_oneof![
        2 => prop::sample::select(vec![0usize,1,19,20,31,32,33,63,64,65,255,256,257]),
        3 => 0usize..129,
    ].prop_flat_map(|n| prop::collection::vec(any::<u8>(),n))
}

fn values() -> impl Strategy<Value=Vec<u128>> {
    prop::collection::vec(any::<u128>(),0..10)
}

fn range(n: usize, a: usize, b: usize) -> (usize,usize) {
    let start = a%(n+1);
    (start,b%(n-start+1))
}

fn histories(steps: &[(u8,usize,u16)]) -> (String,Vec<u8>) {
    let mut src = String::from("uint[] a=uint[]();uint[] b=uint[]();uint[][] history=uint[][]();");
    let mut a = Vec::new();
    let mut b = Vec::new();
    let mut snapshots = Vec::new();
    for &(op,index,value) in steps {
        let v = u128::from(value);
        match op {
            0 if !a.is_empty() => {
                src.push_str("pop(a);");
                a.pop();
            }
            1 if !a.is_empty() => {
                let i = index%a.len();
                write!(src,"a[{i}]={v};").unwrap();
                a[i]=v;
            }
            2 => {
                src.push_str("b=a;");
                b=a.clone();
            }
            3 => {
                src.push_str("a=b;");
                a=b.clone();
            }
            4 => {
                let (i,n) = range(a.len(),index,value as usize);
                write!(src,"a=slice(a,{i},{n});").unwrap();
                a=a[i..i+n].to_vec();
            }
            5 if a.len()+b.len()<=16 => {
                src.push_str("a=concat(a,b);");
                a.extend_from_slice(&b);
            }
            6 => {
                write!(src,"push(b,{v});").unwrap();
                b.push(v);
            }
            _ => {
                write!(src,"push(a,{v});").unwrap();
                a.push(v);
            }
        }
        src.push_str("push(history,a);push(history,b);");
        snapshots.extend([words(&a),words(&b)]);
    }
    src.push_str("halt history;");
    (src,sequence(&snapshots))
}

proptest! {
    #![proptest_config(ProptestConfig {cases:32, failure_persistence:None, ..Default::default()})]

    #[test]
    fn operation_history_matches_vector_snapshots(steps in prop::collection::vec((0u8..10,any::<usize>(),any::<u16>()),1..12)) {
        let (src,expected) = histories(&steps);
        run(&src,&[(0,Returned(expected))]);
    }

    #[test]
    fn push_pop_restore_complete_value(xs in values(), tail in values()) {
        let mut src = format!("uint[] a={};",array(&xs));
        for n in &tail { write!(src,"push(a,{n});").unwrap(); }
        for _ in &tail { src.push_str("pop(a);"); }
        src.push_str("halt a;");
        run(&src,&[(0,Returned(words(&xs)))]);
    }

    #[test]
    fn runtime_pop_count(xs in values(), extra in 0usize..12) {
        let src = format!("uint[] a={};uint i=0;while{{if(i==callvalue()){{break;}}pop(a);i=i+1;}}halt a;",array(&xs));
        let good = extra%(xs.len()+1);
        run(&src,&[(good as u128,Returned(words(&xs[..xs.len()-good]))),((xs.len()+1) as u128,Reverted(vec![]))]);
    }

    #[test]
    fn fixed_and_dynamic_writes(xs in prop::collection::vec(any::<u128>(),1..10), k in any::<usize>(), v in any::<u128>()) {
        let i = k%xs.len();
        let mut expected = xs.clone();
        expected[i]=v;
        for size in [String::new(),xs.len().to_string()] {
            let src = format!("uint[{size}] a={};a[callvalue()]={v};halt a;",array(&xs));
            let out = if size.is_empty() { words(&expected) } else { expected.iter().copied().flat_map(word).collect() };
            run(&src,&[(i as u128,Returned(out)),(xs.len() as u128,Reverted(vec![]))]);
        }
    }

    #[test]
    fn nested_snapshot_mutation(xs in values(), v in any::<u128>(), k in 0usize..3) {
        let src = format!("uint[] row={};uint[][] a=[row,row,row];uint[][] old=a;
            push(a[callvalue()],{v});halt concat(old,a);",array(&xs));
        let mut expected = vec![words(&xs);6];
        let mut next = xs;
        next.push(v);
        expected[k+3]=words(&next);
        run(&src,&[(k as u128,Returned(sequence(&expected)))]);
    }

    #[test]
    fn branch_merge_preserves_selected_snapshot(a in values(), b in values(), n in any::<u16>()) {
        let src = format!("uint[] a={};uint[] b={};uint[] c=a;if(callvalue()>0){{c=b;}}
            push(c,{n});halt concat(c,concat(a,b));",array(&a),array(&b));
        for (value,initial) in [(0,&a),(1,&b)] {
            let mut expected = initial.clone();
            expected.push(n.into());
            expected.extend_from_slice(&a);
            expected.extend_from_slice(&b);
            run(&src,&[(value,Returned(words(&expected)))]);
        }
    }

    #[test]
    fn slice_snapshot_and_growth(xs in values(), x in any::<usize>(), y in any::<usize>()) {
        let (start,n) = range(xs.len(),x,y);
        let src = format!("uint[] a={};uint[] b=slice(a,callvalue(),{n});push(a,7);push(b,9);halt concat(a,b);",array(&xs));
        let expected = [&xs[..],&[7],&xs[start..start+n],&[9]].concat();
        run(&src,&[(start as u128,Returned(words(&expected))),((xs.len()-n+1) as u128,Reverted(vec![]))]);
    }

    #[test]
    fn arrays_split_and_rejoin(xs in values(), k in any::<usize>()) {
        let i = k%(xs.len()+1);
        let src = format!("uint[] a={};uint i=callvalue();halt concat(slice(a,0,i),slice(a,i,len(a)-i));",array(&xs));
        run(&src,&[(i as u128,Returned(words(&xs)))]);
    }

    #[test]
    fn byte_ranges_match_rust(data in payload(), x in any::<usize>(), y in any::<usize>()) {
        let (i,n) = range(data.len(),x,y);
        let src = format!("bytes a={};halt slice(a,callvalue(),{n});",literal(&data));
        run(&src,&[(i as u128,Returned(bytes(&data[i..i+n]))),((data.len()-n+1) as u128,Reverted(vec![]))]);
    }

    #[test]
    fn repeated_byte_operations(data in payload(), steps in prop::collection::vec((any::<bool>(),any::<u8>(),any::<u8>()),1..14)) {
        let mut src = format!("bytes a={};bytes old=a;",literal(&data));
        let mut out = data.clone();
        for (append,x,y) in steps {
            if append {
                write!(src,"a=concat(a,{});",literal(&[x,y])).unwrap();
                out.extend([x,y]);
            } else {
                let (i,n) = range(out.len(),x.into(),y.into());
                write!(src,"a=slice(a,{i},{n});").unwrap();
                out=out[i..i+n].to_vec();
            }
        }
        src.push_str("halt concat(a,old);");
        out.extend(data);
        run(&src,&[(0,Returned(bytes(&out)))]);
    }

    #[test]
    fn byte_array_replacement_preserves_all_other_elements(items in prop::collection::vec(payload(),1..7), x in any::<usize>(), replacement in payload()) {
        let mut src = String::from("bytes[] a=bytes[]();");
        for (i,item) in items.iter().enumerate() {
            write!(src,"bytes v{i}={};push(a,v{i});",literal(item)).unwrap();
        }
        write!(src,"bytes[] old=a;bytes next={};a[callvalue()]=next;halt concat(old,a);",literal(&replacement)).unwrap();
        let i = x%items.len();
        let mut result: Vec<_> = items.iter().map(|v|bytes(v)).collect();
        result.extend_from_within(..);
        result[items.len()+i]=bytes(&replacement);
        run(&src,&[(i as u128,Returned(sequence(&result)))]);
    }

    #[test]
    fn byte_loop_hash_matches_concatenation(data in payload(), n in 0usize..13) {
        let src = format!("bytes step={};bytes b=0x;uint i=0;while{{if(i==callvalue()){{break;}}
            b=concat(b,step);i=i+1;}}halt keccak(b);",literal(&data));
        run(&src,&[(n as u128,Returned(bytes(&Keccak256::digest(data.repeat(n)))))]);
    }

    #[test]
    fn array_abi_encoding_uses_live_elements(xs in values(), ys in values()) {
        let src = format!("uint[] a={};uint[] b={};a=concat(a,b);push(a,42);pop(a);halt (uint256[]).encode(a);",array(&xs),array(&ys));
        let tokens = xs.into_iter().chain(ys).map(|n|ethabi::Token::Uint(n.into())).collect();
        run(&src,&[(0,Returned(bytes(&ethabi::encode(&[ethabi::Token::Array(tokens)]))))]);
    }

    #[test]
    fn effectful_push_and_pop_count(n in 0u128..10) {
        let src = counter("uint[] a=uint[]();uint i=0;while{if(i==callvalue()){break;}
            push(a,tick());if(i%2==1){pop(a);}i=i+1;}push(a,tick());halt a;");
        let expected: Vec<_> = (1..=n).step_by(2).chain([n+1]).collect();
        run(&src,&[(n,Returned(words(&expected)))]);
    }

    #[test]
    fn high_bits_cannot_wrap_into_live_region(xs in prop::collection::vec(any::<u128>(),1..7), bit in 32u32..256, low in 0usize..7) {
        let src = format!("uint[] a={};uint i=(1<<{bit})+callvalue();a[i]=9;halt a;",array(&xs));
        run(&src,&[((low%xs.len()) as u128,Reverted(vec![]))]);
    }

    #[test]
    fn external_echo_of_sliced_buffer(a in payload(), b in payload()) {
        let src = format!("bytes a={};bytes b={};bytes joined=concat(a,b);
            (bool ok,bytes out)=call({},0,slice(joined,callvalue(),len(b)));if(!ok){{revert;}}halt out;",
            literal(&a),literal(&b),literal(&runtime::ECHO));
        run(&src,&[(a.len() as u128,Returned(bytes(&b)))]);
    }
}
