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
