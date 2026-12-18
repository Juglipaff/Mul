#[path = "common/runtime.rs"]
mod runtime;
#[path = "common/analysis.rs"]
mod support;

use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};
use support::{checked, literal, resolve, word};

fn bytes(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(),data.to_vec()].concat()
}

fn compile(source: &str) -> Vec<u8> {
    mulc::compile(source).unwrap_or_else(|e| panic!("rejected {source}: {e:#}"))
}

fn linked(source: &str, imports: &[(&str,&str)]) -> Vec<u8> {
    mulc::codegen::generate_typed(&checked(source,imports)).expect("emit imported program")
}

fn run(source: &str, cases: &[(u128,Outcome)]) {
    let code = compile(source);
    for (value,expected) in cases {
        assert_eq!(&execute(&code,*value),expected,"{source} with callvalue={value}");
    }
}

fn counter(body: &str) -> String {
    format!("fn tick()->uint{{
        (bool ok,bytes data)=call({},0,0x);
        if(!ok){{revert 'counter';}}
        return uint(data);
    }} {body}",literal(&runtime::COUNTER))
}

macro_rules! cases {
    ($($name:ident: $source:expr, $value:expr => $result:expr;)+) => {$(
        #[test]
        fn $name() {
            run($source,&[($value,$result)]);
        }
    )+};
}

mod reachability {
    use super::*;
    use mulc::sema::ErrorKind::*;

    cases! {
        nothing_left: "fn unused(){revert;}uint ignored=callvalue();", 5 => Returned(vec![]);
        halt_cuts_off_trap: "halt callvalue();uint bad=9/0;revert bad;", 6 => Returned(word(6));
        revert_cuts_off_halt: "revert 'first';halt 'second';", 0 => Reverted(bytes(b"first"));
        exit_in_nested_block: "{{halt 7;}revert 2;}halt 8;", 0 => Returned(word(7));
        return_cuts_off_call: &counter("fn f()->uint{return 4;tick();}halt f()*10+tick();"), 0 => Returned(word(41));
        void_return_preserves_caller: &counter("fn f(){tick();return;tick();}f();halt tick();"), 0 => Returned(word(2));
        break_cuts_off_call: &counter("while{tick();break;tick();}halt tick();"), 0 => Returned(word(2));
        continue_cuts_off_call: &counter("uint i=0;while{if(i==3){break;}i=i+1;continue;tick();}halt tick();"), 0 => Returned(word(1));
        nested_break_only_exits_inner_loop: &counter("uint i=0;while{if(i==3){break;}while{break;tick();}tick();i=i+1;}halt tick();"), 0 => Returned(word(4));
        constant_condition_keeps_selected_side: &counter("if(2*3==6){tick();}else{tick();tick();}halt tick();"), 0 => Returned(word(2));
        unselected_branch_does_not_trap: "if(false){uint bad=1/0;halt bad;}else{halt 12;}", 0 => Returned(word(12));
        forward_chain_after_halt: "halt f(callvalue());fn dead(){revert;}fn f(uint n)->uint{return g(n)+1;}fn g(uint n)->uint{return n*2;}", 7 => Returned(word(15));
        live_recursive_cycle: "fn even(uint n)->bool{if(n==0){return true;}return odd(n-1);}
        fn odd(uint n)->bool{if(n==0){return false;}return even(n-1);}
        fn gone(){gone();}halt even(callvalue());", 7 => Returned(vec![0]);
        dead_recursive_cycle: "fn a(){b();}fn b(){a();}halt 9;", 1 => Returned(word(9));
        selected_overload: "fn f(bool b)->uint{revert;}fn f(uint n)->uint{return n+3;}
        fn f(uint a,uint b)->uint{revert;}halt f(callvalue());", 6 => Returned(word(9));
        used_only_in_exit_value: "fn f(uint n)->uint{return n+2;}revert f(callvalue());", 5 => Reverted(word(7));
        used_only_in_lvalue: "fn index()->uint{return 1;}uint[] a=[3,4];a[index()]=9;halt a[1];", 0 => Returned(word(9));
        used_only_in_condition: "fn yes()->bool{return callvalue()>3;}if(yes()){halt 7;}halt 9;", 4 => Returned(word(7));
        used_only_in_argument: "fn f()->uint{return callvalue()+1;}fn g(uint a)->uint{return a*2;}halt g(f());", 4 => Returned(word(10));
        indirect_nonlocal_halt: "fn stop()->uint{halt 11;}fn f(){stop();}f();revert;", 0 => Returned(word(11));
        indirect_nonlocal_revert: "fn stop()->uint{revert 'stop';}fn f()->uint{return stop();}uint x=f();halt 1;", 0 => Reverted(bytes(b"stop"));
        same_identifier_disjoint_scopes: "uint x=0;{uint t=77;x=t;}{uint t=callvalue();x=t+1;}halt x;", 5 => Returned(word(6));
        assignment_reads_previous_value: "uint x=callvalue();x=x*3;x=x+4;halt x;", 5 => Returned(word(19));
        write_preserves_earlier_copy: "uint x=callvalue();uint old=x;x=9;halt old;", 4 => Returned(word(4));
        complete_overwrite_preserves_partial_snapshot: "uint[] a=[1,2];a[1]=9;uint[] b=a;a=[3,4];halt b[1]*10+a[0];", 0 => Returned(word(93));
        disjoint_fields: "struct S {uint a;uint b;}S x=S(4,7);x.a=8;x.b=x.a+1;x.a=0;halt x.b;", 0 => Returned(word(9));
        nested_mutation_is_live: "uint[][] a=[[1],[7]];push(a[0],a[1][0]);pop(a[1]);halt a[0][1]+len(a[1]);", 0 => Returned(word(7));
        dynamic_snapshot: "bytes x='abc';bytes y=x;x=concat(x,'!');halt concat(y,x);", 0 => Returned(bytes(b"abcabc!"));
        loop_carried_dependency_chain: "uint i=0;uint a=1;uint b=2;uint c=3;while{if(i==callvalue()){break;}
        a=b;b=c;c=i+10;i=i+1;}halt a;", 4 => Returned(word(11));
        unreachable_break_does_not_exit_loop: "uint n=callvalue();while{if(n==0){halt 8;}n=n-1;continue;break;}revert;", 4 => Returned(word(8));
    }

    #[test]
    fn both_successors_terminate() {
        run("if(callvalue()==0){halt 1;}else{revert 2;}halt 3;",
            &[(0,Returned(word(1))),(1,Reverted(word(2)))]);
    }

    #[test]
    fn only_one_successor_overwrites() {
        run("uint x=callvalue()+2;if(x>2){x=17;}halt x;",
            &[(0,Returned(word(2))),(1,Returned(word(17)))]);
    }

    #[test]
    fn live_on_only_one_exit() {
        run("uint x=callvalue()*3;if(x>0){revert x;}x=9;halt x;",
            &[(0,Returned(word(9))),(3,Reverted(word(9)))]);
    }

    #[test]
    fn continue_and_break_preserve_different_versions() {
        run("uint i=0;uint x=5;while{if(i==callvalue()){break;}i=i+1;
        if(i%2==0){x=x+10;continue;}x=x*2;}halt x;",
            &[(0,Returned(word(5))),(1,Returned(word(10))),(2,Returned(word(20))),(3,Returned(word(40)))]);
    }

    #[test]
    fn imported_roots_follow_resolved_symbols_and_skip_module_statements() {
        let code = linked("import a from 'a.mul';import b from 'b.mul';halt a.run(callvalue())*10+b.run(callvalue());",&[
            ("a.mul","import c from 'shared.mul';fn step(uint n)->uint{return c.inc(n);}
            export fn run(uint n)->uint{return step(n);}export fn unused(){revert;}revert;"),
            ("b.mul","fn step(uint n)->uint{return n*2;}export fn run(uint n)->uint{return step(n);}halt 999;"),
            ("shared.mul","export fn inc(uint n)->uint{return n+1;}fn gone(){gone();}"),
        ]);
        assert_eq!(execute(&code,3),Returned(word(46)));
    }

    #[test]
    fn eliminated_regions_still_require_valid_source() {
        for (source,kind) in [
            ("halt;uint x=missing;",UnknownName),
            ("revert;break;",InvalidControlFlow),
            ("if(false){uint x=true;}",TypeMismatch),
            ("fn f()->uint{return 1;return false;}halt;",TypeMismatch),
            ("fn f()->uint{}halt;",MissingReturn),
            ("fn f(){unknown();}halt;",UnknownName),
            ("fn f(){continue;}halt;",InvalidControlFlow),
            ("uint x=1;uint x=2;halt;",DuplicateName),
            ("halt true || absent;",UnknownName),
        ] {
            assert_eq!(resolve("main.mul",source,&[]).unwrap_err().kind,kind,"{source}");
            assert!(mulc::compile(source).is_err(),"{source}");
        }
    }

    #[test]
    fn unused_import_does_not_hide_invalid_module() {
        let err = resolve("main.mul","import a from 'a.mul';halt 1;",
            &[("a.mul","export fn f()->uint{return missing;}")]).unwrap_err();
        assert_eq!(err.kind,UnknownName);
        assert_eq!(err.file,"a.mul");
    }
}

mod effects {
    use super::*;

    cases! {
        unused_initializer: &counter("uint x=tick();halt tick();"), 0 => Returned(word(2));
        overwritten_initializer: &counter("uint x=tick();x=7;halt x*10+tick();"), 0 => Returned(word(72));
        overwritten_assignment: &counter("uint x=0;x=tick();x=tick();halt x*10+tick();"), 0 => Returned(word(23));
        discarded_result: &counter("tick();halt tick();"), 0 => Returned(word(2));
        multiplied_by_zero: &counter("uint x=tick()*0;halt tick();"), 0 => Returned(word(2));
        eager_binary_operands: &counter("uint x=tick()+tick()*tick();halt tick();"), 0 => Returned(word(4));
        eager_boolean_operands: &counter("bool unused=(tick()>0) | (tick()>0);halt tick();"), 0 => Returned(word(3));
        discarded_array: &counter("uint[] xs=[tick(),tick(),tick()];halt tick();"), 0 => Returned(word(4));
        discarded_struct: &counter("struct S {uint n;bytes data;}S x=S(tick(),bytes(tick()));halt tick();"), 0 => Returned(word(3));
        discarded_fields: &counter("struct S {uint n;uint m;}uint x=S(tick(),tick()).m;halt tick();"), 0 => Returned(word(3));
        discarded_hash: &counter("keccak(bytes(tick()));halt tick();"), 0 => Returned(word(2));
        discarded_concat: &counter("concat(bytes(tick()),bytes(tick()));halt tick();"), 0 => Returned(word(3));
        discarded_abi: &counter("bytes x=(uint256,bytes).encode(tick(),bytes(tick()));halt tick();"), 0 => Returned(word(3));
        discarded_length: &counter("uint x=len([tick(),tick()]);halt tick();"), 0 => Returned(word(3));
        discarded_constant_length: &counter("uint x=len(keccak(bytes(tick())));halt tick();"), 0 => Returned(word(2));
        unused_parameter: &counter("fn first(uint a,uint b)->uint{return a;}halt first(tick(),tick())*10+tick();"), 0 => Returned(word(13));
        unused_parameter_of_discarded_pure_call: &counter("fn ignore(uint x)->uint{return 1;}ignore(tick());halt tick();"), 0 => Returned(word(2));
        side_effect_hidden_by_call_chain: &counter("fn leaf()->uint{return tick();}fn mid()->uint{return leaf();}mid();halt tick();"), 0 => Returned(word(2));
        tuple_fully_unused: &counter("fn pair()->(uint a,uint b){return (tick(),tick());}
        (uint left,uint right)=pair();halt tick();"), 0 => Returned(word(3));
        tuple_first_unused: &counter("fn pair()->(uint a,uint b){return (tick(),tick());}
        (uint left,uint right)=pair();halt right*10+tick();"), 0 => Returned(word(23));
        tuple_second_unused: &counter("fn pair()->(uint a,uint b){return (tick(),tick());}
        (uint left,uint right)=pair();halt left*10+tick();"), 0 => Returned(word(13));
        dead_indexed_write: &counter("uint[] a=[0];a[tick()-1]=tick();halt tick();"), 0 => Returned(word(3));
        dead_push_argument: &counter("uint[] a=uint[]();push(a,tick());halt tick();"), 0 => Returned(word(2));
        empty_branch_condition: &counter("if(tick()==1){}else{}halt tick();"), 0 => Returned(word(2));
        dead_branches_live_condition: &counter("uint x=0;if(tick()>0){x=1;}else{x=2;}halt tick();"), 0 => Returned(word(2));
        effect_before_break: &counter("while{uint unused=tick();break;}halt tick();"), 0 => Returned(word(2));
        effect_in_loop_test: &counter("while{if(tick()==4){break;}}halt tick();"), 0 => Returned(word(5));
        discarded_call_moves_value: &format!("call({},callvalue(),0x);halt balance(self());",literal(&runtime::ECHO)), 7 => Returned(word(0));
        unused_external_tuple: &format!("(bool ok,bytes data)=call({},callvalue(),0x);halt balance({});",literal(&runtime::ECHO),literal(&runtime::ECHO)), 8 => Returned(word(131));
        failed_call_still_evaluates_inputs: &counter(&format!("call({},0,bytes(tick()));halt tick();",literal(&runtime::FAIL))), 0 => Returned(word(2));
        discarded_creation: "create(callvalue(),0x60015ff3);halt balance(self());", 7 => Returned(word(0));
        discarded_create2_causes_collision: "bytes salt=bytes(callvalue());create2(salt,0,0x60015ff3);
        (bool ok,address a)=create2(salt,0,0x60015ff3);halt ok;", 3 => Returned(vec![0]);
        first_fault_is_left: "fn fail()->uint{revert 'left';}uint unused=fail()+1/callvalue();halt;", 0 => Reverted(bytes(b"left"));
        first_fault_is_guard: "fn fail()->uint{revert 'right';}uint unused=1/callvalue()+fail();halt;", 0 => Reverted(vec![]);
        target_check_precedes_rhs: "fn fail()->uint{revert 'rhs';}uint[] xs=[1];xs[callvalue()]=fail();halt;", 1 => Reverted(vec![]);
        discarded_revert_data: &counter("uint ignored=tick();revert bytes(tick());"), 0 => Reverted(bytes(&word(2)));
        recursive_effects: &counter("fn walk(uint n){if(n==0){return;}tick();walk(n-1);}walk(4);halt tick();"), 0 => Returned(word(5));
        gas_observations_are_ordered: "uint before=gas();uint after=gas();halt before>after;", 0 => Returned(vec![1]);
    }

    #[test]
    fn short_circuit_preserves_conditional_effects_for_discarded_results() {
        for (op,zero,one) in [("&&",2,1),("||",1,2)] {
            let source = counter(&format!("bool unused=(callvalue()==0) {op} (tick()>0);halt tick();"));
            run(&source,&[(0,Returned(word(zero))),(1,Returned(word(one)))]);
        }
    }

    #[test]
    fn unused_call_can_terminate_or_return() {
        run("fn f(uint x)->uint{if(x==0){halt 3;}if(x==1){revert 4;}return 7;}f(callvalue());halt 5;",
            &[(0,Returned(word(3))),(1,Reverted(word(4))),(2,Returned(word(5)))]);
    }

    macro_rules! traps {
        ($($name:ident: $body:literal, $good:expr, $bad:expr;)+) => {$(
            #[test]
            fn $name() {
                let source = concat!($body,"halt 73;");
                run(source,&[($good,Returned(word(73))),($bad,Reverted(vec![]))]);
            }
        )+};
    }

    traps! {
        unused_division: "uint d=1/callvalue();", 2, 0;
        unused_modulo: "uint d=8%callvalue();", 5, 0;
        signed_division: "sint d= -9/sint(callvalue());", 3, 0;
        signed_remainder: "sint d= -9%sint(callvalue());", 2, 0;
        overwritten_trap: "uint x=9/callvalue();x=4;", 1, 0;
        unused_call_argument: "fn f(uint n){}f(5/callvalue());", 2, 0;
        discarded_function_with_trap: "fn f(uint n)->uint{return 9/n;}f(callvalue());", 3, 0;
        condition_with_empty_body: "if(7/callvalue()==1){}", 7, 0;
        short_circuit_and: "bool x=callvalue()!=0 && 1/(callvalue()-1)>0;", 0, 1;
        short_circuit_or: "bool x=callvalue()==0 || 1/(callvalue()-1)>0;", 0, 1;
        dynamic_index: "uint[] a=[3];uint unused=a[callvalue()];", 0, 1;
        fixed_index: "uint[2] a=[7,8];uint unused=a[callvalue()];", 1, 2;
        dead_write: "uint[] a=[1];a[callvalue()]=7;", 0, 1;
        nested_write: "uint[][] a=[[1]];a[callvalue()][0]=7;", 0, 1;
        nested_push: "uint[][] a=[[1]];push(a[callvalue()],2);", 0, 1;
        pop_underflow: "uint[] a=uint[]();if(callvalue()>0){push(a,9);}pop(a);", 1, 0;
        unused_slice: "slice('abc',callvalue(),2);", 1, 2;
        array_slice: "uint[] a=[1,2];slice(a,callvalue(),1);", 1, 2;
        cast_to_word: "uint n=uint(slice(bytes(uint(8)),0,callvalue()));", 32, 31;
        cast_to_address: "address a=address(slice(bytes(self()),0,callvalue()));", 20, 19;
        cast_to_bool: "bool b=bool(slice(0x0100,0,callvalue()));", 1, 2;
        abi_unsigned: "bytes data=(uint8).encode(callvalue());", 255, 256;
        abi_signed: "bytes data=(int8).encode(-sint(callvalue()));", 128, 129;
        abi_fixed_bytes: "bytes data=(bytes2).encode(slice('abc',0,callvalue()));", 2, 3;
        abi_array: "uint[] a=[1,callvalue()];bytes data=(uint8[]).encode(a);", 255, 256;
        invalid_bool: "bool b=(bool).decode(bytes(callvalue()));", 1, 2;
        unused_decoded_field: "(uint x,bool b)=(uint256,bool).decode(concat(bytes(uint(9)),bytes(callvalue())));if(x!=9){revert;}", 1, 2;
        invalid_create2_salt: "create2(slice(bytes(uint(1)),0,callvalue()),0,0x60015ff3);", 32, 31;
        unreachable_constant_divide: "if(callvalue()!=0){uint x=1/0;}", 0, 1;
    }

    #[test]
    fn unused_dynamic_decode_still_requires_canonical_tails() {
        use ethabi::{Token,encode};
        let valid = encode(&[Token::Bytes(vec![1]),Token::Bytes(vec![2])]);
        let mut alias = valid.clone();
        alias[32..64].copy_from_slice(&word(64));
        let mut padding = valid.clone();
        *padding.last_mut().unwrap() = 1;
        let mut trailing = valid.clone();
        trailing.extend(word(0));
        let source = |payload: &[u8]| format!("(bytes a,bytes b)=(bytes,bytes).decode({});halt 7;",literal(payload));
        run(&source(&valid),&[(0,Returned(word(7)))]);
        for data in [alias,padding,trailing,valid[..valid.len()-32].to_vec()] {
            run(&source(&data),&[(0,Reverted(vec![]))]);
        }
    }
}

mod properties {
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
}

mod performance {
    use super::*;
    use ethabi::{Token, encode};
    use revm::primitives::hex;
    use sha3::{Digest, Keccak256};
    use proptest::prelude::*;
    use revm::primitives::Address;
    use serde_json::{Value, json};
    use std::{collections::BTreeMap, sync::OnceLock};

    mod engine {
        include!("../benches/performance/engine.rs");
    }

    mod hand {
        include!("../benches/performance/hand.rs");
    }

    mod workloads {
        include!("../benches/performance/workloads.rs");
    }

    use engine::Env;
    use workloads::Case;

    const FUNDS: u128 = 100_001;
    const RESERVE_IN: u128 = 1_000_000;
    const RESERVE_OUT: u128 = 2_000_000;

    fn num(n: u128) -> Token {
        Token::Uint(n.into())
    }

    fn address(a: Address) -> Token {
        Token::Address(ethabi::Address::from_slice(a.as_slice()))
    }

    fn selector(signature: &str) -> Vec<u8> {
        Keccak256::digest(signature.as_bytes())[..4].to_vec()
    }

    fn abi(signature: &str, args: &[Token]) -> Vec<u8> {
        [selector(signature),encode(args)].concat()
    }

    struct Fixture {
        env: Env,
        imports: BTreeMap<String,String>,
        cases: BTreeMap<String,Case>,
    }

    fn fixture() -> &'static Fixture {
        static FIXTURE: OnceLock<Fixture> = OnceLock::new();
        FIXTURE.get_or_init(|| {
            let (env, imports) = Env::fixture();
            let cases = workloads::all(&env).into_iter().map(|c| (c.name.clone(),c)).collect();
            Fixture {env,imports,cases}
        })
    }

    const FIELDS: [&str;6] = ["transaction gas","execution gas","program bytes","calldata gas","EVM steps","peak frame bytes"];

    #[derive(Clone,Copy,Debug)]
    struct Cost([u64;6]);

    impl Cost {
        fn read(metrics: &Value) -> Self {
            Self([&metrics["tx_gas"],&metrics["execution_gas"],&metrics["program"]["bytes"],
                &metrics["calldata_gas"],&metrics["steps"],&metrics["peak_frame_bytes"]]
                .map(|v| v.as_u64().expect("benchmark metric")))
        }

        fn excess(self, limit: Self) -> Vec<String> {
            FIELDS.iter().zip(self.0).zip(limit.0).filter_map(|((field,value),cap)| {
                (value>cap).then(|| format!("{field} {value} exceeds {cap}"))
            }).collect()
        }
    }

    fn compare(case: &Case, clean: &[u8], extra: &[u8]) -> Vec<String> {
        let env = &fixture().env;
        let (baseline,expected) = env.measure(case,"live only",Some(clean));
        let (actual,observed) = env.measure(case,"with dead code",Some(extra));
        assert_eq!(observed,expected,"{} changed downstream effects",case.name);
        Cost::read(&actual).excess(Cost::read(&baseline))
    }

    fn pair(clean: &str, extra: &str, value: u128, outcome: Outcome) {
        let revert = matches!(&outcome,Reverted(_));
        let expected = match outcome { Returned(data) | Reverted(data) => data };
        let case = Case {
            name:extra.into(),source:extra.into(),value,expected,revert,
            hand:vec![],native:vec![],calls:0,
        };
        let issues = compare(&case,&compile(clean),&compile(extra));
        assert!(issues.is_empty(),"{}\ncontrol: {clean}\nsource: {extra}",issues.join(", "));
    }

    macro_rules! equivalent {
        ($($name:ident: $clean:expr, $extra:expr, $input:expr => $result:expr;)+) => {$(
            #[test]
            fn $name() {
                pair($clean,$extra,$input,$result);
            }
        )+};
    }

    equivalent! {
        unused_function_in_empty_program: "", "fn never(){revert;}", 0 => Returned(vec![]);
        unused_function_before_literal: "halt 42;", "fn never(uint n)->uint{return n+5;}halt 42;", 1 => Returned(word(42));
        unreachable_export: "halt callvalue();", "export fn unused(){revert;}halt callvalue();", 9 => Returned(word(9));
        dead_self_recursion: "halt callvalue();", "fn gone(){gone();}halt callvalue();", 7 => Returned(word(7));
        dead_mutual_recursion: "halt callvalue();", "fn a(){b();}fn b(){a();}halt callvalue();", 4 => Returned(word(4));
        unused_function_references_live_one: "fn f(uint x)->uint{return x+1;}halt f(callvalue());",
            "fn g(){f(7);}fn f(uint x)->uint{return x+1;}halt f(callvalue());", 3 => Returned(word(4));
        dead_overload_does_not_expand_frame: "fn f(uint n)->uint{return n+2;}halt f(callvalue());",
            "fn f(uint a,uint b,uint c,uint d,uint e,uint g)->uint{return a+b+c+d+e+g;}
         fn f(uint n)->uint{return n+2;}halt f(callvalue());", 5 => Returned(word(7));
        unreachable_call_does_not_root_function: "halt callvalue();",
            "fn trap(){revert 'trap';}halt callvalue();trap();", 2 => Returned(word(2));
        dead_callee_after_constant_fold: "halt callvalue();",
            "fn bomb(){revert;}if(1+2==4){bomb();}halt callvalue();", 7 => Returned(word(7));
        short_circuited_reference: "halt true;", "fn f()->bool{revert;}halt true || f();", 1 => Returned(vec![1]);
        after_halt: "halt callvalue();", "halt callvalue();call(caller(),0,0x);revert;", 8 => Returned(word(8));
        after_revert: "revert 'no';", "revert 'no';create(0,0x60015ff3);halt;", 0 => Reverted(bytes(b"no"));
        after_block_exit: "{halt callvalue();}", "{halt callvalue();}revert 88;", 9 => Returned(word(9));
        after_return: "fn f()->uint{return callvalue();}halt f();",
            "fn f()->uint{return callvalue();revert 91;}halt f();", 8 => Returned(word(8));
        after_break: "while{break;}halt callvalue();",
            "while{break;call(caller(),0,0x);}halt callvalue();", 2 => Returned(word(2));
        after_continue: "uint i=0;while{if(i==3){break;}i=i+1;continue;}halt i;",
            "uint i=0;while{if(i==3){break;}i=i+1;continue;revert 99;}halt i;", 0 => Returned(word(3));
        after_terminating_if: "if(callvalue()==0){halt 1;}else{revert 2;}",
            "if(callvalue()==0){halt 1;}else{revert 2;}call(caller(),0,0x);", 2 => Reverted(word(2));
        after_terminating_loop: "while{halt callvalue();}", "while{halt callvalue();}revert 'oops';", 4 => Returned(word(4));
        constant_false: "halt callvalue();", "if(false){revert 'dead';}halt callvalue();", 5 => Returned(word(5));
        constant_true: "halt callvalue();", "if(true){halt callvalue();}else{revert 'dead';}", 2 => Returned(word(2));
        unused_initializer: "halt callvalue();", "uint x=callvalue()*37;halt callvalue();", 6 => Returned(word(6));
        dead_dataflow_chain: "halt callvalue();", "uint x=callvalue();uint y=x*9;uint z=y+x;halt callvalue();", 6 => Returned(word(6));
        dead_store_between_live_uses: "uint x=callvalue();uint y=x+1;x=y*2;halt x;",
            "uint x=callvalue();uint y=x+1;x=999;x=y*2;halt x;", 5 => Returned(word(12));
        both_arms_overwrite: "uint x=0;if(callvalue()>0){x=7;}else{x=3;}halt x;",
            "uint x=0;x=callvalue()*11;if(callvalue()>0){x=7;}else{x=3;}halt x;", 1 => Returned(word(7));
        discarded_environment_reads: "halt callvalue();", "caller();chainid();timestamp();halt callvalue();", 5 => Returned(word(5));
        discarded_hash: "halt callvalue();", "keccak(bytes(callvalue()));halt callvalue();", 9 => Returned(word(9));
        discarded_array_and_struct: "halt callvalue();", "struct S {uint n;uint[] v;}S s=S(callvalue(),[1,2]);halt callvalue();", 9 => Returned(word(9));
        dead_dynamic_chain: "halt callvalue();", "bytes a=bytes(callvalue());bytes b=concat(a,'abc');uint n=len(b);halt callvalue();", 2 => Returned(word(2));
        empty_conditional: "halt callvalue();", "if(callvalue()>3){uint x=7;}else{uint y=5;}halt callvalue();", 5 => Returned(word(5));
        unused_pure_call: "halt callvalue();", "fn f(uint n)->uint{return n+1;}f(callvalue());halt callvalue();", 3 => Returned(word(3));
        transitive_pure_calls: "halt callvalue();",
            "fn f(uint n)->uint{return n*3;}fn g(uint n)->uint{return f(n)+2;}uint z=g(callvalue());halt callvalue();", 7 => Returned(word(7));
        discarded_pure_tuple: "halt callvalue();",
            "fn pair(uint n)->(uint a,uint b){return (n,n*2);}(uint a,uint b)=pair(callvalue());halt callvalue();", 9 => Returned(word(9));
        dead_loop_work: "uint n=callvalue();while{if(n==0){break;}n=n-1;}halt n;",
            "uint n=callvalue();while{if(n==0){break;}uint t=n*2;bytes b=bytes(t);n=n-1;}halt n;", 16 => Returned(word(0));
        dead_work_in_recursive_body: "fn f(uint n)->uint{if(n==0){return 0;}return n+f(n-1);}halt f(callvalue());",
            "fn f(uint n)->uint{uint t=n+1;bytes b=bytes(t);if(n==0){return 0;}return n+f(n-1);}halt f(callvalue());", 8 => Returned(word(36));
    }

    #[test]
    fn unused_imported_exports_and_private_dependencies_are_free() {
        let entry = "import m from 'lib.mul';halt m.f(callvalue());";
        let live = "export fn f(uint x)->uint{return x*3;}";
        let extra = format!("fn dead(){{dead();}}export fn unused(){{dead();}}{live}");
        let clean = linked(entry,&[("lib.mul",live)]);
        let code = linked(entry,&[("lib.mul",&extra)]);
        let case = Case {name:"import".into(),source:entry.into(),value:4,expected:word(12),
            hand:vec![],native:vec![],revert:false,calls:0};
        let issues = compare(&case,&clean,&code);
        assert!(issues.is_empty(),"{}",issues.join(", "));
    }

    #[test]
    fn large_unreachable_literal_does_not_expand_calldata() {
        let payload = literal(&vec![0xa5;8192]);
        pair("halt 7;",&format!("halt 7;revert {payload};"),0,Returned(word(7)));
    }

    #[test]
    fn unused_effectful_tuple_costs_no_more_than_discarded_call() {
        let target = literal(&[0x77;20]);
        let clean = format!("call({target},1,'hello');halt balance(self());");
        let extra = format!("(bool ok,bytes data)=call({target},1,'hello');uint n=len(data)+uint(ok);halt balance(self());");
        let case = Case {name:"effectful call".into(),source:extra.clone(),value:5,expected:word(4),
            hand:vec![],native:vec![],revert:false,calls:1};
        let issues = compare(&case,&compile(&clean),&compile(&extra));
        assert!(issues.is_empty(),"{}",issues.join(", "));
    }

    fn emit_case(source: &str) -> Vec<u8> {
        use mulc::{lexer::lex,parser::parse,sema::analyze,codegen::generate_typed};
        let ast = parse(&lex(source).unwrap(),source.len()).unwrap();
        let typed = analyze(&ast,"main.mul",&fixture().imports).unwrap_or_else(|e| panic!("{source}: {e}"));
        generate_typed(&typed).expect("valid benchmark source")
    }

    #[test]
    fn benchmark_unused_function_series_matches_live_affine_and_handwritten_cost() {
        let f = fixture();
        let live = emit_case(&f.cases["affine"].source);
        let mut failures = vec![];
        for name in ["unused/1","unused/4","unused/16"] {
            let case = &f.cases[name];
            let code = emit_case(&case.source);
            let (native,expected) = f.env.measure(case,"Solidity",None);
            let (hand,reference) = f.env.measure(case,"handwritten",Some(&case.hand));
            let (actual,effects) = f.env.measure(case,"Mul",Some(&code));
            assert_eq!(effects,expected);
            assert_eq!(effects,reference);
            assert!(native["tx_gas"].is_u64());
            let mut issues = compare(case,&live,&code);
            let slack = [800,700,16,192,240,64];
            let cap = Cost::read(&hand);
            issues.extend(Cost::read(&actual).excess(Cost(std::array::from_fn(|i| cap.0[i]+slack[i]))));
            if !issues.is_empty() { failures.push(format!("{name}: {}",issues.join(", "))); }
        }
        assert!(failures.is_empty(),"{}",failures.join("\n"));
    }

    #[test]
    fn adding_unreachable_code_to_every_benchmark_workload_is_free() {
        let f = fixture();
        assert_eq!(f.cases.len(),88);
        let mut failures = vec![];
        for case in f.cases.values() {
            let live = emit_case(&case.source);
            let extra = format!("{}\nfn unreachableHelper(uint deadArg0,uint deadArg1,uint deadArg2,uint deadArg3,uint deadArg4,uint deadArg5){{call(caller(),deadArg0,bytes(deadArg5));}}",case.source);
            let code = emit_case(&extra);
            let issues = compare(case,&live,&code);
            if !issues.is_empty() { failures.push(format!("{}: {}",case.name,issues.join(", "))); }
        }
        assert!(failures.is_empty(),"{}",failures.join("\n"));
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 20, max_shrink_iters: 16, failure_persistence: None, ..Default::default() })]

        #[test]
        fn generated_unreachable_function_graphs_have_no_cost(
            targets in prop::collection::vec(0usize..64,1..26), input in 0u128..10000
        ) {
            let mut src = String::new();
            for (i,target) in targets.iter().enumerate() {
                let next = *target%targets.len();
                src.push_str(&format!("fn dead{i}(uint n)->uint{{if(n==0){{revert;}}return dead{next}(n-1);}}"));
            }
            src.push_str("halt callvalue()*3+7;");
            pair("halt callvalue()*3+7;",&src,input,Returned(word(input*3+7)));
        }

        #[test]
        fn generated_unused_dependency_chains_have_no_cost(
            ops in prop::collection::vec(0u8..5,1..30), input in 0u128..1000
        ) {
            let mut src = String::from("uint v0=callvalue();");
            for (i,op) in ops.into_iter().enumerate() {
                let rhs = match op {
                    0 => format!("v{i}+7"),
                    1 => format!("v{i}*v{i}"),
                    2 => format!("v{i}^callvalue()"),
                    3 => format!("v{i}>>3"),
                    _ => format!("~v{i}"),
                };
                src.push_str(&format!("uint v{}={rhs};",i+1));
            }
            src.push_str("halt callvalue();");
            pair("halt callvalue();",&src,input,Returned(word(input)));
        }

        #[test]
        fn generated_dead_stores_do_not_scale_with_overwrites(
            values in prop::collection::vec(0u32..10000,1..40), input in 0u128..1000
        ) {
            let mut src = String::from("uint x=callvalue();");
            for v in values { src.push_str(&format!("x=callvalue()+{v};")); }
            src.push_str("x=callvalue()*2;halt x;");
            pair("uint x=callvalue();x=callvalue()*2;halt x;",&src,input,Returned(word(input*2)));
        }

        #[test]
        fn generated_unreachable_suffixes_do_not_expand_either_exit(
            ops in prop::collection::vec(0u8..5,1..16), fail in any::<bool>(), input in 0u128..1000
        ) {
            let (clean,outcome) = if fail { ("revert callvalue();",Reverted(word(input))) }
                else { ("halt callvalue();",Returned(word(input))) };
            let mut src = clean.to_owned();
            for op in ops {
                src.push_str(match op {
                    0 => "call(caller(),0,0x);",
                    1 => "revert 'dead';",
                    2 => "while{continue;}",
                    3 => "{uint x=1/0;}",
                    _ => "create(0,0x60015ff3);",
                });
            }
            pair(clean,&src,input,outcome);
        }

        #[test]
        fn generated_inactive_branches_do_not_expand_live_program(
            payload in prop::collection::vec(any::<u8>(),0..256), flag in any::<bool>(), input in 0u128..1000
        ) {
            let dead = format!("call(caller(),0,{});revert;",literal(&payload));
            let live = "halt callvalue()+1;";
            let src = if flag { format!("if(true){{{live}}}else{{{dead}}}") }
                else { format!("if(false){{{dead}}}else{{{live}}}") };
            pair(live,&src,input,Returned(word(input+1)));
        }
    }

    mod budget_checks {
        include!("common/cost.rs");
    }
}

