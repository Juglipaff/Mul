use super::*;
use proptest::prelude::*;
use std::fmt::Write;

fn data() -> impl Strategy<Value=Vec<u8>> {
    prop_oneof![
        0usize..100,
        prop::sample::select(vec![0usize,1,19,20,31,32,33,63,64,65]),
    ].prop_flat_map(|n|prop::collection::vec(any::<u8>(),n))
}

proptest! {
    #![proptest_config(ProptestConfig { cases:32, failure_persistence:None, ..Default::default() })]

    #[test]
    fn full_width_negation(x in any::<[u8;32]>()) {
        let src = format!("fn flip(uint n)->uint{{return ~n;}}bytes b={};halt flip(uint(b));",literal(&x));
        run(&src,&[(0,Returned(x.map(|b|!b).to_vec()))]);
    }

    #[test]
    fn composed_helpers_match_arithmetic(x in any::<u16>(), layers in prop::collection::vec((1u8..8,0u8..32),1..10)) {
        let mut src = String::from("fn f0(uint x)->uint{return x;}");
        let mut expected = u128::from(x);
        for (i,(a,b)) in layers.iter().enumerate() {
            write!(src,"fn f{}(uint x)->uint{{return f{i}(x)*{a}+{b};}}",i+1).unwrap();
            expected=expected*u128::from(*a)+u128::from(*b);
        }
        write!(src,"halt f{}(callvalue());",layers.len()).unwrap();
        run(&src,&[(x.into(),Returned(word(expected)))]);
    }

    #[test]
    fn shared_leaf_dag(x in 0u128..100, links in prop::collection::vec((0usize..8,0usize..8),1..7)) {
        let mut src = String::from("fn f0(uint x)->uint{return x+1;}");
        let mut expected = vec![x+1];
        for (i,(l,r)) in links.iter().enumerate() {
            let (a,b) = (*l%(i+1),*r%(i+1));
            write!(src,"fn f{}(uint x)->uint{{return f{a}(x)*2+f{b}(x);}}",i+1).unwrap();
            expected.push(2*expected[a]+expected[b]);
        }
        write!(src,"halt f{}(callvalue());",links.len()).unwrap();
        run(&src,&[(x,Returned(word(expected[links.len()])))]);
    }

    #[test]
    fn arbitrary_arity_and_use_order(n in 1usize..10, uses in prop::collection::vec(0usize..20,1..12)) {
        let params = (0..n).map(|i|format!("uint p{i}")).collect::<Vec<_>>().join(",");
        let args = vec!["tick()";n].join(",");
        let mut body = String::from("0");
        let mut expected = 0u128;
        for i in uses {
            let k = i%n;
            body=format!("({body}*10+p{k})");
            expected=expected*10+(k+1) as u128;
        }
        let src = counter(&format!("fn f({params})->uint{{return {body};}}halt f({args})*100+tick();"));
        run(&src,&[(0,Returned(word(expected*100+(n+1) as u128)))]);
    }

    #[test]
    fn unused_actuals_still_checked(n in 2usize..9, slot in 0usize..9) {
        let params = (0..n).map(|i|format!("uint p{i}")).collect::<Vec<_>>().join(",");
        let mut args = vec!["11";n];
        args[1+slot%(n-1)]="7/callvalue()";
        let src = format!("fn f({params})->uint{{return p0;}}halt f({});",args.join(","));
        run(&src,&[(1,Returned(word(11))),(0,Reverted(vec![]))]);
    }

    #[test]
    fn tuple_argument_permutation(x in any::<u32>(), y in any::<u32>(), z in any::<u32>()) {
        let src = format!("fn f(uint x,uint y,uint z)->(uint a,uint b,uint c){{return (z,x,y);}}
            (uint p,uint q,uint r)=f(callvalue(),{y},{z});uint[] out=[p,q,r];halt out;");
        run(&src,&[(x.into(),Returned(words(&[z.into(),x.into(),y.into()])))]);
    }

    #[test]
    fn local_mutation_does_not_capture_caller(x in 0u128..10000, k in 1u16..999) {
        let src = format!("fn f(uint x)->uint{{uint y=x+{k};x=y*2;return x;}}
            uint x=callvalue();uint y=5;uint[] out=[f(x),x,f(y),y];halt out;");
        let k=u128::from(k);
        run(&src,&[(x,Returned(words(&[2*(x+k),x,2*(5+k),5])))]);
    }

    #[test]
    fn checked_division_and_branch_selection(x in any::<u64>(), d in 1u16..1000) {
        let src = format!("fn f(uint n,uint d)->uint{{if(d==0){{return 17;}}return n/d;}}halt f({x},callvalue());");
        run(&src,&[(0,Returned(word(17))),(d.into(),Returned(word(u128::from(x)/u128::from(d))))]);
    }

    #[test]
    fn strict_narrowing_per_call(bits in 1u32..16) {
        let width=bits*8;
        let limit=1u128<<width;
        let src=format!("fn f(uint x)->bytes{{return (uint{width}).encode(x);}}bytes first=f(0);halt concat(first,f(callvalue()));");
        run(&src,&[(limit-1,Returned(bytes(&[word(0),word(limit-1)].concat()))),(limit,Reverted(vec![]))]);
    }

    #[test]
    fn dynamic_arguments_and_multiple_results(a in data(), b in data()) {
        let src=format!("fn join(bytes a,bytes b)->(bytes x,bytes y){{return (concat(b,a),concat(a,b));}}
            bytes a={};bytes b={};(bytes x,bytes y)=join(a,b);bytes[] out=[x,y,a,b];halt out;",literal(&a),literal(&b));
        run(&src,&[(0,Returned(blobs(&[&[b.clone(),a.clone()].concat(),&[a.clone(),b.clone()].concat(),&a,&b])))]);
    }

    #[test]
    fn array_parameter_isolation(xs in prop::collection::vec(any::<u128>(),1..9), n in 0usize..12, v in any::<u128>()) {
        let i=n%xs.len();
        let src=format!("fn change(uint[] a,uint[] b)->uint[]{{a[{i}]=callvalue();push(b,9);return concat(a,b);}}
            uint[] xs={};uint[] changed=change(xs,xs);halt concat(changed,xs);",array(&xs));
        let mut expected=xs.clone();
        expected[i]=v;
        expected.extend_from_slice(&xs);
        expected.push(9);
        expected.extend_from_slice(&xs);
        run(&src,&[(v,Returned(words(&expected)))]);
    }

    #[test]
    fn slice_guards_survive_wrapper(b in data(), i in 0usize..128) {
        let start=i%(b.len()+1);
        let src=format!("fn cut(bytes x,uint n)->bytes{{return slice(x,{start},n);}}bytes b={};halt cut(b,callvalue());",literal(&b));
        let len=(b.len()-start) as u128;
        run(&src,&[(len,Returned(bytes(&b[start..]))),(len+1,Reverted(vec![]))]);
    }

    #[test]
    fn loop_call_count_and_order(n in 0u128..13) {
        let src=counter("fn add(uint a,uint b)->uint{return a+b+b;}uint i=0;uint sum=0;
            while{if(i==callvalue()){break;}sum=add(sum,tick());i=i+1;}halt sum*100+tick();");
        run(&src,&[(n,Returned(word(n*(n+1)*100+n+1)))]);
    }

    #[test]
    fn mutual_recursion_with_live_arguments(n in 0u128..18, seed in 0u128..1000) {
        let src=format!("fn a(uint n,uint s)->uint{{if(n==0){{return s;}}return n+b(n-1,s+1);}}
            fn b(uint n,uint s)->uint{{if(n==0){{return s;}}return 2*n+a(n-1,s+1);}}halt a(callvalue(),{seed});");
        let expected=seed+n+(0..n).map(|i|(n-i)*(1+i%2)).sum::<u128>();
        run(&src,&[(n,Returned(word(expected)))]);
    }

    #[test]
    fn deep_early_exit_dominates_caller(n in 1u128..14, stop in 0u128..14, fail in any::<bool>()) {
        let k=stop%n;
        let op=if fail {"revert"} else {"halt"};
        let src=format!("fn f(uint x)->uint{{if(x=={k}){{{op} x;}}return x+f(x-1);}}halt 100+f(callvalue());");
        let expected=if fail {Reverted(word(k))} else {Returned(word(k))};
        run(&src,&[(n,expected)]);
    }

    #[test]
    fn imported_namespaces_remain_distinct(x in 0u128..500, a in 1u16..100, b in 1u16..100) {
        let left=format!("fn inc(uint x)->uint{{return x+{a};}}export fn run(uint x)->uint{{return inc(x);}}");
        let right=format!("fn inc(uint x)->uint{{return x*{b};}}export fn run(uint x)->uint{{return inc(x);}}");
        let code=linked("import l from 'l.mul';import r from 'r.mul';halt l.run(callvalue())+r.run(callvalue());",
            &[("l.mul",&left),("r.mul",&right)]);
        prop_assert_eq!(execute(&code,x),Returned(word(x+u128::from(a)+x*u128::from(b))));
    }
}
