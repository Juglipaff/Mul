use super::*;

returns! {
    inner_scope_updates_outer: "uint n=callvalue(); {uint step=3; n=n+step;} halt n;", 2 => word(5);
    local_cleanup: "uint n=7; {bytes b=bytes(callvalue()); bool flag=true; n=n+len(b);} halt n;", 0 => word(39);
    if_without_else: "uint n=3; if(callvalue()>1){n=5;} halt n;", 1 => word(3);
    else_if: "if(callvalue()==0){halt 0;}else if(callvalue()==1){halt 1;}else{halt 2;}", 1 => word(1);
    nested_branch: "if(callvalue()>0){if(callvalue()==3){halt 7;} revert;} halt 0;", 3 => word(7);
    short_and: "halt callvalue()!=0 && 1/callvalue()==1;", 0 => vec![0];
    short_or: "halt callvalue()==0 || 1/callvalue()==1;", 0 => vec![1];
    guarded_loop: "uint i=0; while{if(i==callvalue()){break;} i=i+1;} halt i;", 0 => word(0);
    continue_cleans_locals: "uint i=0; uint s=0; while{ i=i+1; bytes b=bytes(i); if(i>callvalue()){break;} if(i%2==0){continue;} s=s+i;} halt s;", 5 => word(9);
    nested_break: "uint i=0; uint n=0; while{if(i==callvalue()){break;} i=i+1; while{n=n+1;break;} n=n+2;} halt n;", 4 => word(12);
    forward_call: "halt sub(11,callvalue()); fn sub(uint a,uint b)->uint{return a-b;}", 4 => word(7);
    explicit_void_return: "fn f(){return; revert;} f(); halt 1;", 0 => word(1);
    implicit_void_return: "fn f(){uint x=1;} f(); halt 2;", 0 => word(2);
    nested_calls: "fn f(uint x)->uint{return x+3;} fn g(uint x)->uint{return f(x)*2;} halt f(g(f(callvalue())));", 1 => word(17);
    early_return_in_loop: "fn f(uint n)->uint{while{if(n==0){return 9;} n=n-1;}} halt f(callvalue());", 3 => word(9);
    halt_crosses_frames: "fn f(){halt 4;} fn g(){f();} g(); revert;", 0 => word(4);
    recursion: "fn fact(uint n)->uint{if(n==0){return 1;} return n*fact(n-1);} halt fact(callvalue());", 6 => word(720);
    mutual_recursion: "fn even(uint n)->bool{if(n==0){return true;}return odd(n-1);} fn odd(uint n)->bool{if(n==0){return false;}return even(n-1);} halt even(callvalue());", 7 => vec![0];
    overloaded_symbols: "fn f(bool x)->uint{return 9;} fn f(uint x)->uint{return x+1;} halt f(true)+f(callvalue());", 2 => word(12);
    tuple_return: "fn pair(uint x)->(uint a,bool b){return (x+1,x>0);} (uint n,bool ok)=pair(callvalue()); if(ok){halt n;} revert;", 5 => word(6);
    dynamic_frame: "fn pair(bytes x)->(bytes a,bytes b){return (concat(x,'!'),x);} uint n=callvalue(); (bytes p,bytes q)=pair('abc'); halt concat(q,p);", 7 => bytes(b"abcabc!");
    discard_results: "fn f()->(bytes x,bool y){return ('hello',true);} uint n=callvalue(); f(); f(); halt n;", 11 => word(11);
    no_function_fallthrough: "fn f(){revert;} uint n=1;", 0 => vec![];
}

traps! {
    required_and_rhs: "halt callvalue()==0 && 1/callvalue()==1;", 0;
    required_or_rhs: "halt callvalue()!=0 || 1/callvalue()==1;", 0;
}

#[test]
fn revert_crosses_frames() {
    expect("fn f(bytes x){revert x;} fn g(){f('stop');} g(); halt;", 0, Reverted(bytes(b"stop")));
}

#[test]
fn forward_jump_skips_large_variable_length_body() {
    let source = format!("if(callvalue()==0){{halt '{}';}} halt 7;", "λ".repeat(400));
    let program = emit(&source);
    assert_eq!(execute(&program, 1), Returned(word(7)));
    assert_eq!(execute(&program, 0), Returned(bytes("λ".repeat(400).as_bytes())));
}

#[test]
fn imported_functions_link_once_and_imported_statements_do_not_execute() {
    let program = emit_with("import a from 'lib/a.mul'; import b from 'b.mul'; halt a.run(b.run(callvalue()));", &[
        ("lib/a.mul","import m from '../shared.mul'; export fn run(uint x)->uint{return m.inc(x)*2;} revert;"),
        ("b.mul","import m from 'shared.mul'; export fn run(uint x)->uint{return m.inc(x)+3;}"),
        ("shared.mul","fn step()->uint{return 1;} export fn inc(uint x)->uint{return x+step();}"),
    ]);
    assert_eq!(execute(&program, 2), Returned(word(14)));
}
