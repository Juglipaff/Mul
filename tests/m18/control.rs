use super::*;

#[test]
fn nested_calls_keep_mixed_width_arguments_and_results_in_order() {
    let code = emit("fn split(bytes p,uint n)->(bool ok,address who,bytes prefix,uint rest){
            return (n>0,caller(),slice(p,0,n),len(p)-n);}
        fn render(bytes p,uint n)->bytes{
            (bool flag,address user,bytes first,uint left)=split(p,n);
            return concat(concat(bytes(flag),bytes(user)),concat(first,bytes(left)));}
        halt render('abc',callvalue());");
    for n in 0..=4usize {
        let expected = if n > 3 { Reverted(vec![]) } else {
            Returned(frame(&[vec![(n>0) as u8], runtime::USER.to_vec(),
                b"abc"[..n].to_vec(), word((3-n) as u128)].concat()))
        };
        assert_eq!(execute(&code,n as u128), expected);
    }
}

#[test]
fn distinct_jump_targets_survive_opcode_like_data_and_large_offsets() {
    for len in [0, 1, 31, 32, 251, 255, 256, 257, 1025] {
        let bytes: Vec<_> = (0..len).map(|i| [0,0xff,1,2,3,8,9,10][i%8]).collect();
        let src = format!("if(callvalue()==1){{halt {};}}
            if(callvalue()==2){{revert {};}}halt callvalue();",literal(&bytes),literal(&bytes));
        let code = emit(&src);
        for (n, expected) in [(0,Returned(word(0))), (1,Returned(frame(&bytes))),
            (2,Reverted(frame(&bytes))), (3,Returned(word(3)))] {
            assert_eq!(execute(&code,n),expected);
        }
    }
}

#[test]
fn deep_exit_terminates_whole_program_while_return_resumes_caller() {
    let code = emit("fn down(uint depth,uint mode)->uint{
        if(depth==0){if(mode==1){halt 'done';}if(mode==2){revert 'stop';}return 5;}
        return down(depth-1,mode)+depth;}
        uint x=down(5,callvalue());halt x*2;");
    for (n, expected) in [(0,Returned(word(40))), (1,Returned(frame(b"done"))),
        (2,Reverted(frame(b"stop")))] {
        assert_eq!(execute(&code,n),expected);
    }
}

#[test]
fn independent_frames_survive_two_non_tail_recursive_calls() {
    let code = emit("fn fib(uint n)->uint{if(n<2){return n;}
        uint a=fib(n-1);uint b=fib(n-2);return a+b;}halt fib(callvalue());");
    let (mut a, mut b) = (0,1);
    for n in 0..=7 {
        assert_eq!(execute(&code,n),Returned(word(a)));
        (a,b) = (b,a+b);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn nested_loop_transfers_keep_correct_frame(n in 0u128..7, skip in 0u128..6,
        stop in 1u128..7, exit in 1u128..8) {
        let src = format!("fn sum(uint n)->uint{{uint i=0;uint total=0;
            while{{if(i==n){{break;}}i=i+1;uint j=0;
                while{{if(j==i){{break;}}j=j+1;bytes tmp=bytes(i*10+j);
                    if(j=={skip}){{continue;}}if(j=={stop}){{break;}}
                    if(i=={exit}){{return total;}}total=total+uint(tmp);
                }}total=total+100;
            }}return total;}}halt sum(callvalue())+1;");
        let mut total = 0;
        'outer: for i in 1..=n {
            for j in 1..=i {
                if j==skip {continue;}
                if j==stop {break;}
                if i==exit {break 'outer;}
                total += i*10+j;
            }
            total += 100;
        }
        expect(&src,n,Returned(word(total+1)));
    }

    #[test]
    fn recursive_byte_results_survive_reentry(seed in payloads(), depth in 0u128..7) {
        let src = format!("fn wrap(bytes p,uint n)->bytes{{if(n==0){{return p;}}
            bytes saved=bytes(n);bytes rest=wrap(p,n-1);return concat(saved,concat(rest,saved));}}
            halt wrap({},callvalue());",literal(&seed));
        let mut expected = seed;
        for i in 1..=depth { expected = [word(i),expected,word(i)].concat(); }
        expect(&src,depth,Returned(frame(&expected)));
    }
}
