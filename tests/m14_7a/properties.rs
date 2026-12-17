use super::*;
use proptest::prelude::*;
use sha3::{Digest,Keccak256};
use std::fmt::Write;

fn data() -> impl Strategy<Value=Vec<u8>> {
    prop_oneof![0usize..128,prop::sample::select(vec![0usize,1,19,20,21,31,32,33,63,64,65,255,256,257])]
        .prop_flat_map(|n|prop::collection::vec(any::<u8>(),n))
}

proptest! {
    #![proptest_config(ProptestConfig {cases:24,max_shrink_iters:20,failure_persistence:None,..Default::default()})]

    #[test]
    fn equivalent_recursive_tail_and_iterative_sums(n in 0u128..49, seed in 0u128..1000) {
        let expected=word(seed+triangle(n));
        let recursive=format!("{SUM}halt {seed}+sum(callvalue());");
        let tail=format!("{TAIL}halt fold(callvalue(),{seed});");
        let iterative=format!("uint n=callvalue();uint total={seed};while{{if(n==0){{break;}}total=total+n;n=n-1;}}halt total;");
        for src in [recursive,tail,iterative] {
            run(&src,&[(n,Returned(expected.clone()))]);
        }
    }

    #[test]
    fn pending_arithmetic_survives_unwind(n in 0u128..13, factor in 1u128..8, seed in 0u128..100000) {
        let src=format!("fn f(uint n)->uint{{if(n==0){{return {seed};}}
            uint x=n*n+1;uint child=f(n-1);return x+child*{factor}+n;}}halt f(callvalue());");
        let expected=(1..=n).fold(seed,|a,i|i*i+1+a*factor+i);
        run(&src,&[(n,Returned(word(expected)))]);
    }

    #[test]
    fn full_width_values_cross_even_and_odd_depths(x in any::<[u8;32]>(), depth in 0u128..20) {
        let src=format!("fn f(uint x,uint n)->uint{{if(n==0){{return x;}}return ~f(x,n-1);}}
            halt f(uint({}),callvalue());",literal(&x));
        let expected=if depth%2==0 {x} else {x.map(|b|!b)};
        run(&src,&[(depth,Returned(expected.to_vec()))]);
    }

    #[test]
    fn alternating_mutual_recursion_matches_parity(n in 0u128..40) {
        run(&format!("{MUTUAL}halt even(callvalue());"),&[(n,Returned(vec![u8::from(n%2==0)]))]);
        run(&format!("{MUTUAL}halt odd(callvalue());"),&[(n,Returned(vec![u8::from(n%2!=0)]))]);
    }

    #[test]
    fn sequential_depth_schedule_preserves_each_result(depths in prop::collection::vec(0u128..9,1..9)) {
        let mut src=format!("{SUM}uint[] result=uint[]();");
        for n in &depths {write!(src,"push(result,sum({n}));").unwrap();}
        src.push_str("halt result;");
        let expected=depths.into_iter().map(triangle).collect::<Vec<_>>();
        run(&src,&[(0,Returned(words(&expected)))]);
    }

    #[test]
    fn recursive_parameter_permutation(xs in prop::collection::vec(0u128..1000,2..8), n in 0usize..10) {
        let names=(0..xs.len()).map(|i|format!("v{i}")).collect::<Vec<_>>();
        let params=names.iter().map(|s|format!("uint {s}")).collect::<Vec<_>>().join(",");
        let mut rotated=names.clone();
        rotated.rotate_left(1);
        let args=xs.iter().map(u128::to_string).collect::<Vec<_>>().join(",");
        let src=format!("fn spin(uint n,{params})->uint[]{{if(n==0){{return [{}];}}
            return spin(n-1,{});}}halt spin(callvalue(),{args});",names.join(","),rotated.join(","));
        let mut expected=xs;
        let k=n%expected.len();
        expected.rotate_left(k);
        run(&src,&[(n as u128,Returned(words(&expected)))]);
    }

    #[test]
    fn repeated_dynamic_calls_keep_both_results(seed in data(), left in 0u128..7, right in 0u128..7) {
        let src=format!("{ESCAPE}bytes src={};bytes a=build({left},src);
            bytes b=build({right},src);halt [b,src,a];",payload(&seed));
        run(&src,&[(0,Returned(blobs(&[&built(&seed,right),&seed,&built(&seed,left)])))]);
    }

    #[test]
    fn payload_returned_from_middle_frame(seed in data(), depth in 1u128..10, stop in 0u128..12) {
        let src=format!("fn f(bytes b,uint n)->bytes{{if(n==0||n=={stop}){{return b;}}
            bytes next=concat(b,bytes(n));return f(next,n-1);}}halt f({},callvalue());",payload(&seed));
        let mut expected=seed;
        for i in (1..=depth).rev() {
            if i==stop {break;}
            expected.extend(word(i));
        }
        run(&src,&[(depth,Returned(bytes(&expected)))]);
    }

    #[test]
    fn mixed_tuple_slots_survive_later_recursion(seed in data(), n in 0u128..9) {
        let src=format!("{SUM}fn f(uint n,bytes b)->(bytes data,uint total,bool flag){{
            if(n==0){{return (b,0,true);}}(bytes x,uint s,bool ok)=f(n-1,b);
            return (concat(x,bytes(n)),s+n,!ok);}}
            (bytes data,uint total,bool flag)=f(callvalue(),{});
            uint extra=sum(4);halt concat(data,concat(bytes(total+extra),bytes(flag)));",payload(&seed));
        let expected=[built(&seed,n),word(triangle(n)+10),vec![u8::from(n%2==0)]].concat();
        run(&src,&[(n,Returned(bytes(&expected)))]);
    }

    #[test]
    fn recursive_array_results_are_independent(xs in prop::collection::vec(any::<u128>(),0..9), n in 0u128..9) {
        let src=format!("fn grow(uint[] a,uint n)->uint[]{{if(n==0){{return a;}}
            push(a,n);return grow(a,n-1);}}uint[] a={};uint[] b=grow(a,callvalue());
            uint[] c=b;push(a,99);push(b,17);halt [a,b,c];",array(&xs));
        let mut child=xs.clone();
        child.extend((1..=n).rev());
        let mut old=xs;
        old.push(99);
        let mut edited=child.clone();
        edited.push(17);
        run(&src,&[(n,Returned(matrix(&[old,edited,child])))]);
    }

    #[test]
    fn retained_digest_and_sibling_bytes(seed in data(), n in 0u128..7) {
        let src=format!("{ESCAPE}bytes a=build(callvalue(),{});bytes h=keccak(a);
            bytes b=build(2,'z');halt concat(h,concat(b,a));",payload(&seed));
        let a=built(&seed,n);
        let expected=[Keccak256::digest(&a).to_vec(),built(b"z",2),a].concat();
        run(&src,&[(n,Returned(bytes(&expected)))]);
    }

    #[test]
    fn bounds_checked_in_correct_frame(len in 1usize..10, depth in 0u128..9) {
        let xs=(1..=len as u128).collect::<Vec<_>>();
        let src=format!("fn lookup(uint n,uint[] a)->uint{{if(n==0){{return a[callvalue()];}}
            return n+lookup(n-1,a);}}halt lookup({depth},{});",array(&xs));
        run(&src,&[((len-1) as u128,Returned(word(len as u128+triangle(depth)))),(len as u128,Reverted(vec![]))]);
    }

    #[test]
    fn effectful_call_tree_runs_every_leaf(depth in 0u128..5) {
        let src=counter("fn f(uint n)->uint{if(n==0){return tick();}return f(n-1)+f(n-1);}
            uint total=f(callvalue());halt [total,tick()];");
        let leaves=1u128<<depth;
        run(&src,&[(depth,Returned(words(&[triangle(leaves),leaves+1])))]);
    }

    #[test]
    fn exact_revert_at_arbitrary_depth(seed in data(), depth in 0u128..7) {
        let src=format!("fn f(uint n,bytes b)->uint{{if(n==0){{revert b;}}
            return 1+f(n-1,concat(b,'!'));}}halt f(callvalue(),{});",payload(&seed));
        let mut expected=seed;
        expected.extend(vec![33;depth as usize]);
        run(&src,&[(depth,Reverted(bytes(&expected)))]);
    }
}
