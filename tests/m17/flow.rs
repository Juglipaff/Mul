use super::*;

#[test]
fn joins_keep_only_the_reaching_definition_on_each_path() {
    campaign("m17-joins", (0u64..4, any::<u16>(), any::<u16>()).prop_map(|(path, a, b)| {
        let src = format!("uint x=callvalue()+11;uint y=x;
            if(callvalue()<2){{x={a};if(callvalue()==1){{y=x;}}}}
            else{{y={b};if(callvalue()==3){{x=y+1;}}}}
            halt x*100000+y;");
        let (x, y) = match path {
            0 => (a as u64, 11),
            1 => (a as u64, a as u64),
            2 => (13, b as u64),
            _ => (b as u64 + 1, b as u64),
        };
        example(src, path, false, word((x * 100000 + y).into()))
    }));
}

#[test]
fn loop_carried_definitions_survive_continue_and_break() {
    campaign("m17-backedge", (0u64..15, 1u64..16, 2u64..6).prop_map(|(n, stop, skip)| {
        let src = format!("uint i=0;uint a=1;uint b=2;
            while{{if(i==callvalue()){{break;}}i=i+1;uint old=a;a=b;
                if(i=={stop}){{break;}}if(i%{skip}==0){{continue;}}b=old+b;
            }}halt a*10000+b;");
        let (mut a, mut b) = (1u128, 2u128);
        for i in 1..=n {
            let old = a;
            a = b;
            if i == stop { break; }
            if i % skip != 0 { b += old; }
        }
        example(src, n, false, word(a * 10000 + b))
    }));
}

#[test]
fn inner_loop_exit_does_not_kill_outer_live_values() {
    for n in 0..=5u64 {
        check(&example("uint i=0;uint sum=0;while{
            if(i==callvalue()){break;}i=i+1;uint j=0;
            while{if(j==i){break;}j=j+1;if(j==2){continue;}sum=sum+i;}
            sum=sum+10;}halt sum;", n, false,
            word((1..=n).map(|i| 10+i*(i-u64::from(i>=2))).sum::<u64>().into())));
    }
}

#[test]
fn reads_in_index_target_and_repeated_operands() {
    campaign("m17-target", (0u64..3, any::<u8>()).prop_map(|(i, k)| {
        let src = format!("uint[] a=[4,5,6];uint j=callvalue();uint x=a[j];
            a[j]=x*x+x+{k};halt a[0]*1000000+a[1]*1000+a[2];");
        let mut a = [4u128, 5, 6];
        let x = &mut a[i as usize];
        *x = *x * *x + *x + k as u128;
        example(src, i, false, word(a[0]*1000000 + a[1]*1000 + a[2]))
    }));
}

#[test]
fn unused_tuple_slots_do_not_shift_live_results() {
    for (expr, expected) in [("x", 7), ("y", 8), ("z", 9), ("x+y+z+x", 31)] {
        check(&example(format!("fn split(uint n)->(uint a,uint b,uint c){{
            return (n,n+1,n+2);}}(uint x,uint y,uint z)=split(callvalue());halt {expr};"),
            7, false, word(expected)));
    }
}

#[test]
fn identical_names_in_separate_modules_do_not_share_facts() {
    let mut case = example("import a from 'a.mul';import b from 'b.mul';
        uint x=callvalue();halt a.f(x)*100+b.f(x);", 3, false, word(415));
    case["imports"] = json!({
        "a.mul":"export fn f(uint x)->uint{uint y=x+1;return y;}",
        "b.mul":"export fn f(uint x)->uint{uint y=x*5;return y;}"
    });
    check(&case);
}

#[test]
fn recursive_frames_preserve_locals_across_calls() {
    campaign("m17-frames", (0u64..8).prop_map(|n| {
        example("fn f(uint x)->uint{if(x==0){return 0;}uint t=x*3;
            uint inner=f(x-1);return inner+t+x;}halt f(callvalue());",
            n, false, word((2*n*(n+1)).into()))
    }));
}

#[test]
fn removing_dead_total_expressions_preserves_cost_of_live_path() {
    let clean = codegen::generate_typed(&typed("uint x=callvalue();halt x+1;")).unwrap();
    let dirty = codegen::generate_typed(&typed("uint x=callvalue();uint y=x+9;
        uint z=y*y;uint unused=z+x;halt x+1;")).unwrap();
    let (expected, budget) = runtime::observe(&clean, 6);
    let (actual, gas) = runtime::observe(&dirty, 6);
    assert_eq!(actual, expected);
    assert!(dirty.len() <= clean.len());
    assert!(gas <= budget);
}
