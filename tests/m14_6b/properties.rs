use super::*;
use proptest::prelude::*;
use std::fmt::Write;
use ethabi::{Token,encode};
use sha3::{Digest,Keccak256};

fn data() -> impl Strategy<Value=Vec<u8>> {
    prop_oneof![
        0usize..97,
        prop::sample::select(vec![0usize,1,19,20,21,31,32,33,63,64,65,127,128,129]),
    ].prop_flat_map(|n|prop::collection::vec(any::<u8>(),n))
}

fn values() -> impl Strategy<Value=Vec<u128>> {
    prop::collection::vec(any::<u128>(),0..10)
}

fn tokens(xs: &[u128]) -> Token {
    Token::Array(xs.iter().map(|&v|Token::Uint(v.into())).collect())
}

fn history(ops: &[(usize,u8,usize,u16)]) -> (String,Vec<u8>) {
    let mut src=String::from("uint[][] rows=[[1,2],[3],uint[]()];uint[][] saved=rows;");
    let mut rows=vec![vec![1u128,2],vec![3],vec![]];
    let mut saved=rows.clone();
    for &(i,op,seed,x) in ops {
        let other=(i+1)%3;
        let len=rows[i].len();
        match op {
            0 if len>0 => {
                writeln!(src,"pop(rows[{i}]);").unwrap();
                rows[i].pop();
            }
            1 if len>0 => {
                let k=seed%len;
                writeln!(src,"rows[{i}][{k}]={x};").unwrap();
                rows[i][k]=x.into();
            }
            2 => {
                writeln!(src,"rows[{i}]=rows[{other}];").unwrap();
                rows[i]=rows[other].clone();
            }
            3 => {
                src.push_str("saved=rows;");
                saved=rows.clone();
            }
            4 => {
                writeln!(src,"rows[{i}]=saved[{other}];").unwrap();
                rows[i]=saved[other].clone();
            }
            5 => {
                let k=seed%(len+1);
                writeln!(src,"rows[{i}]=slice(rows[{i}],{k},{});",len-k).unwrap();
                rows[i]=rows[i][k..].to_vec();
            }
            _ => {
                writeln!(src,"push(rows[{i}],{x});").unwrap();
                rows[i].push(x.into());
            }
        }
    }
    src.push_str("halt concat(saved,rows);");
    saved.extend(rows);
    (src,matrix(&saved))
}

proptest! {
    #![proptest_config(ProptestConfig {cases:24,max_shrink_iters:24,failure_persistence:None,..Default::default()})]

    #[test]
    fn nested_mutation_history_matches_value_model(
        ops in prop::collection::vec((0usize..3,0u8..8,0usize..32,any::<u16>()),1..17)
    ) {
        let (src,expected)=history(&ops);
        run(&src,&[(0,Returned(expected))]);
    }

    #[test]
    fn runtime_dispatch_matches_stack_model(ops in prop::collection::vec(0u128..6,1..22)) {
        let src=format!("uint[] ops={};uint[] a=[7];uint[] old=a;uint i=0;
            while{{if(i==callvalue()){{break;}}uint op=ops[i];i=i+1;
            if(op==0){{old=a;continue;}}if(op==1){{a=old;continue;}}
            if(op==2&&len(a)>0){{pop(a);continue;}}
            if(op==3&&len(a)>0){{a[0]=i;continue;}}push(a,i);}}halt [old,a];",array(&ops));
        let mut a=vec![7];
        let mut old=a.clone();
        let mut cases=vec![(0,Returned(matrix(&[old.clone(),a.clone()])))];
        for (k,&op) in ops.iter().enumerate() {
            let i=k as u128+1;
            match op {
                0=>old=a.clone(),
                1=>a=old.clone(),
                2 if !a.is_empty()=>{a.pop();},
                3 if !a.is_empty()=>a[0]=i,
                _=>a.push(i),
            }
            if k+1==ops.len() || k==ops.len()/2 {
                cases.push((i,Returned(matrix(&[old.clone(),a.clone()]))));
            }
        }
        run(&src,&cases);
    }

    #[test]
    fn first_invalid_operation_reverts_even_if_output_discarded(ops in prop::collection::vec(any::<bool>(),1..20)) {
        let mut src=String::from("uint[] xs=[0];");
        let mut len=Some(1usize);
        for push in ops {
            if push {
                src.push_str("push(xs,callvalue());");
                len=len.map(|n|n+1);
            } else {
                src.push_str("pop(xs);");
                len=len.and_then(|n|n.checked_sub(1));
            }
        }
        src.push_str("halt 42;");
        run(&src,&[(7,if len.is_some() {Returned(word(42))} else {Reverted(vec![])})]);
    }

    #[test]
    fn filtered_helper_and_inline_forms_agree(n in 0u128..41) {
        for src in [FILTER,SKIP,HELPER] {run(src,&[(n,Returned(evens(n)))]);}
    }

    #[test]
    fn branch_selects_snapshot_before_independent_edits(a in values(), b in values(), x in any::<u128>()) {
        let src=format!("uint[] a={};uint[] b={};uint[] c=a;if(callvalue()!=0){{c=b;}}
            push(a,5);push(b,7);push(c,{x});halt [a,b,c];",array(&a),array(&b));
        let cases=[0,1].map(|n|{
            let mut c=if n==0 {a.clone()} else {b.clone()};
            c.push(x);
            (n,Returned(matrix(&[[a.clone(),vec![5]].concat(),[b.clone(),vec![7]].concat(),c])))
        });
        run(&src,&cases);
    }

    #[test]
    fn overlapping_children_after_slice_and_concat(xs in values(), seed in 0usize..64, x in any::<u128>()) {
        let k=seed%(xs.len()+1);
        let src=format!("uint[] a={};uint[] b=slice(a,callvalue(),len(a)-callvalue());
            uint[] c=concat(b,b);push(b,{x});push(a,4);push(c,5);halt [a,b,c];",array(&xs));
        let tail=xs[k..].to_vec();
        let result=matrix(&[[xs,vec![4]].concat(),[tail.clone(),vec![x]].concat(),[tail.clone(),tail,vec![5]].concat()]);
        run(&src,&[(k as u128,Returned(result))]);
    }

    #[test]
    fn changing_record_widths_preserves_original(tag in any::<u128>(), xs in values(), a in data(), b in data()) {
        let src=format!("struct Bucket {{uint tag;uint[] cells;bytes memo;}}
            Bucket r=Bucket({tag},{},{});Bucket[] out=[r,r];out[1].memo={};
            push(out[1].cells,callvalue());out[1].tag=8;halt out;",array(&xs),payload(&a),payload(&b));
        let old=bucket(tag,&xs,&a);
        let new=bucket(8,&[xs,vec![17]].concat(),&b);
        run(&src,&[(17,Returned(sequence(&[old,new])))]);
    }

    #[test]
    fn bytes_history_keeps_mixed_width_snapshots(parts in prop::collection::vec(data(),1..8)) {
        let mut src=String::from("bytes b=0x;bytes[] log=bytes[]();");
        let mut b=Vec::new();
        let mut expected=Vec::new();
        for part in parts {
            write!(src,"push(log,b);b=concat(b,{});",payload(&part)).unwrap();
            expected.push(bytes(&b));
            b.extend(part);
        }
        src.push_str("push(log,b);halt log;");
        expected.push(bytes(&b));
        run(&src,&[(0,Returned(sequence(&expected)))]);
    }

    #[test]
    fn replacing_array_fields_keeps_wire_snapshots(xs in values(), ys in values(), tag in any::<u128>()) {
        let src=format!("struct R {{uint n;uint[] values;}}R[] rows=[R({tag},{}),R(0,{})];
            bytes old=(R[]).encode(rows);rows[0].values=rows[1].values;
            push(rows[1].values,callvalue());halt concat(old,(R[]).encode(rows));",array(&xs),array(&ys));
        let wire=|left:&[u128],right:&[u128]|encode(&[Token::Array(vec![
            Token::Tuple(vec![Token::Uint(tag.into()),tokens(left)]),
            Token::Tuple(vec![Token::Uint(0.into()),tokens(right)])])]);
        let result=[wire(&xs,&ys),wire(&ys,&[ys.clone(),vec![9]].concat())].concat();
        run(&src,&[(9,Returned(bytes(&result)))]);
    }

    #[test]
    fn indexing_after_helper_checks_current_count(xs in values(), n in 0usize..14) {
        let src=format!("fn grow(uint[] a)->uint[]{{push(a,7);return a;}}
            uint[] a=grow({});pop(a);a[callvalue()]=8;halt a;",array(&xs));
        let expected=if n<xs.len() {
            let mut out=xs;
            out[n]=8;
            Returned(words(&out))
        } else {Reverted(vec![])};
        run(&src,&[(n as u128,expected)]);
    }

    #[test]
    fn simultaneous_accumulators_survive_unrelated_allocations(n in 0u128..21, divisor in 2u128..7) {
        let src=format!("uint[] a=uint[]();uint[] b=uint[]();uint i=0;while{{if(i==callvalue()){{break;}}
            bytes tmp=concat(bytes(i),'!');uint x=uint(slice(tmp,0,32));
            if(i%{divisor}==0){{push(a,x);}}else{{push(b,x);}}i=i+1;}}halt [a,b];");
        let (a,b):(Vec<_>,Vec<_>)=(0..n).partition(|i|*i%divisor==0);
        run(&src,&[(n,Returned(matrix(&[a,b])))]);
    }

    #[test]
    fn effect_count_tracks_taken_branch(n in 0u128..18, period in 2u128..6) {
        let src=counter(&format!("uint[] a=uint[]();uint i=0;while{{if(i==callvalue()){{break;}}
            if(i%{period}==0){{push(a,tick());}}i=i+1;}}push(a,tick());halt a;"));
        let count=(0..n).filter(|i|i%period==0).count() as u128;
        run(&src,&[(n,Returned(words(&(1..=count+1).collect::<Vec<_>>())))]);
    }

    #[test]
    fn shrink_regrow_hash_matches_logical_payload(data in data(), cut in 0usize..256, suffix in data()) {
        let k=cut%(data.len()+1);
        let src=format!("bytes b={};bytes saved=b;b=slice(b,0,callvalue());
            b=concat(b,{});halt concat(keccak(saved),keccak(b));",payload(&data),payload(&suffix));
        let next=[&data[..k],suffix.as_slice()].concat();
        let expected=[Keccak256::digest(&data).to_vec(),Keccak256::digest(next).to_vec()].concat();
        run(&src,&[(k as u128,Returned(bytes(&expected)))]);
    }
}
