use super::*;
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..Default::default() })]

    #[test]
    fn backward_dependencies_match_forward_evaluation(
        seed in 0u128..1000,
        edits in prop::collection::vec((0usize..4,0usize..4,0u8..5,1u128..50),1..32),
        result in 0usize..4
    ) {
        let mut values = [seed,seed+1,seed+2,seed+3];
        let mut src = String::from("uint v0=callvalue();uint v1=v0+1;uint v2=v1+1;uint v3=v2+1;");
        for (i,j,op,k) in edits {
            let (a,b) = (values[i],values[j]);
            let (rhs,expected) = match op {
                0 => (format!("{k}"),k),
                1 => (format!("v{j}+{k}"),b+k),
                2 => (format!("v{i}^v{j}"),a^b),
                3 => (format!("v{i}+v{j}*2"),a+b*2),
                _ => (format!("v{j}%{k}"),b%k),
            };
            src.push_str(&format!("v{i}={rhs};"));
            values[i] = expected;
        }
        src.push_str(&format!("halt v{result};"));
        run(&src,&[(seed,Returned(word(values[result])))]);
    }

    #[test]
    fn branch_writes_and_old_values_match_model(
        edits in prop::collection::vec((0u128..12,1u128..40,any::<bool>()),1..15),
        seed in 0u128..12
    ) {
        let mut src = String::from("uint x=callvalue();uint y=x+1;");
        let (mut x,mut y) = (seed,seed+1);
        for (cut,k,otherwise) in edits {
            src.push_str(&format!("if(callvalue()<{cut}){{x={k};x=y+{k};}}"));
            if otherwise { src.push_str(&format!("else{{y=x+{k};}}")); }
            if seed<cut { x=y+k; } else if otherwise { y=x+k; }
        }
        src.push_str("halt x;");
        run(&src,&[(seed,Returned(word(x)))]);
    }

    #[test]
    fn loop_backedges_require_transitive_liveness(
        n in 0u128..26, skip in 2u128..7, stop in 1u128..27
    ) {
        let src = format!("uint a=1;uint b=2;uint c=3;uint i=0;
            while{{if(i==callvalue()){{break;}}i=i+1;if(i=={stop}){{break;}}
            if(i%{skip}==0){{c=c+1;continue;c=0;}}
            a=b;b=c;c=i*2;}}halt a;");
        let (mut a,mut b,mut c) = (1,2,3);
        for i in 1..=n.min(stop-1) {
            if i%skip==0 { c+=1; } else { (a,b,c)=(b,c,i*2); }
        }
        run(&src,&[(n,Returned(word(a)))]);
    }

    #[test]
    fn selected_call_graph_keeps_only_required_runtime_effects(
        edges in prop::collection::vec((0usize..100,1u128..10),1..15),
        root in 0usize..100
    ) {
        let mut src = String::from("fn f0()->uint{return tick();}");
        let mut paths = vec![(1u128,0u128)];
        for (j,(edge,k)) in edges.iter().enumerate() {
            let target = *edge%(j+1);
            let (count,sum) = paths[target];
            paths.push((count+1,sum+k));
            src.push_str(&format!("fn f{}()->uint{{tick();return f{target}()+{k};}}",j+1));
        }
        let target = root%paths.len();
        let (count,sum) = paths[target];
        src.push_str(&format!("halt f{target}()*100+tick();"));
        run(&counter(&src),&[(0,Returned(word((count+sum)*100+count+1)))]);
    }

    #[test]
    fn effects_and_last_writer_follow_source_order(
        ops in prop::collection::vec(0u8..7,1..18), input in 0u128..2
    ) {
        let mut src = String::from("uint x=0;");
        let (mut x,mut calls) = (0u128,0u128);
        for op in ops {
            match op {
                0 => { src.push_str("x=tick();"); calls+=1; x=calls; }
                1 => { src.push_str("x=17;"); x=17; }
                2 => { src.push_str("tick();"); calls+=1; }
                3 => { src.push_str("{uint ignored=tick()*0;}"); calls+=1; }
                4 => { src.push_str("if(false){tick();}"); }
                5 => { src.push_str("{bool ignored=callvalue()==1 && tick()>0;}"); calls+=input; }
                _ => { src.push_str("x=x+tick();"); calls+=1; x+=calls; }
            }
        }
        src.push_str("halt x*100+tick();");
        run(&counter(&src),&[(input,Returned(word(x*100+calls+1)))]);
    }

    #[test]
    fn dead_pure_work_cannot_mask_first_failure(
        faults in prop::collection::vec(0u8..4,1..12), input in 0u128..4
    ) {
        let mut src = String::from("uint x=0;");
        let mut expected = Returned(word(77));
        let mut failed = false;
        for (i,choice) in faults.into_iter().enumerate() {
            let tag = (i+1) as u128;
            src.push_str(&format!("x=callvalue()+{tag};"));
            if choice==0 {
                src.push_str("x=1/callvalue();");
            } else {
                src.push_str(&format!("if(callvalue()=={choice}){{revert {tag};}}"));
            }
            if !failed && input==u128::from(choice) {
                expected = Reverted(if choice==0 {vec![]} else {word(tag)});
                failed = true;
            }
        }
        src.push_str("x=0;halt 77;");
        run(&src,&[(input,expected)]);
    }

    #[test]
    fn array_snapshots_and_dead_writes_respect_aliases(
        edits in prop::collection::vec((0usize..3,0usize..3,any::<bool>()),1..14),
        index in 0usize..3
    ) {
        let mut src = String::from("uint[] a=[3,5,7];uint[] b=a;");
        let mut a = [3u128,5,7];
        let mut b = a;
        for (i,j,copy) in edits {
            if copy { src.push_str("b=a;"); b=a; }
            src.push_str(&format!("a[{i}]=b[{j}]+1;"));
            a[i]=b[j]+1;
        }
        src.push_str("halt b[callvalue()];");
        run(&src,&[(index as u128,Returned(word(b[index])))]);
    }

    #[test]
    fn unused_decode_must_reject_noncanonical_boolean(n in 2u128..10000) {
        let src = "(bool a,uint b)=(bool,uint256).decode(concat(bytes(callvalue()),bytes(uint(42))));halt b;";
        run(src,&[(1,Returned(word(42))),(n,Reverted(vec![]))]);
    }

    #[test]
    fn unselected_dynamic_branch_never_executes(
        blob in prop::collection::vec(any::<u8>(),0..96), key in 0u128..64
    ) {
        let src = format!("if(callvalue()=={key}){{bytes payload={};halt payload;}}else{{revert bytes(callvalue());}}halt 0;",literal(&blob));
        run(&src,&[(key,Returned(bytes(&blob))),(key+1,Reverted(bytes(&word(key+1))))]);
    }

    #[test]
    fn discarded_index_must_still_check_bounds(n in 1usize..16, index in 0u128..24) {
        let items = vec!["1";n].join(",");
        let src = format!("uint[] xs=[{items}];uint unused=xs[callvalue()];halt 1;");
        let expected = if index<n as u128 { Returned(word(1)) } else { Reverted(vec![]) };
        run(&src,&[(index,expected)]);
    }
}
