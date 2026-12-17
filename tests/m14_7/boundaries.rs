use super::*;

guarded! {
    checked_divisor: "fn ratio(uint n,uint d)->uint{return n/d;}halt ratio(22,callvalue());", 2 => word(11), 0;
    discarded_division: "fn divide(uint d)->uint{return 3/d;}divide(callvalue());halt 8;", 1 => word(8), 0;
    unused_argument: "fn first(uint a,uint b)->uint{return a;}halt first(7,1/callvalue());", 1 => word(7), 0;
    checked_before_return: "fn run(uint[] a,uint i)->uint{uint unused=a[i];return 9;}halt run([1,2],callvalue());", 1 => word(9), 2;
    nested_index: "fn at(uint[] a,uint i)->uint{return a[i];}fn second(uint[] a,uint i)->uint{return at(a,i+1);}
        halt second([4,5],callvalue());", 0 => word(5), 1;
    slice_length: "fn cut(bytes b,uint n)->bytes{return slice(b,1,n);}halt cut('abc',callvalue());", 2 => bytes(b"bc"), 3;
    unused_slice_argument: "fn ignore(bytes b)->uint{return 7;}halt ignore(slice('abc',callvalue(),1));", 2 => word(7), 3;
    dynamic_cast: "fn asWord(bytes b)->uint{return uint(b);}halt asWord(slice(bytes(uint(7)),0,callvalue()));", 32 => word(7), 31;
    narrowing: "fn pack(uint n)->bytes{return (uint8).encode(n);}halt pack(callvalue());", 255 => bytes(&word(255)), 256;
    strict_decode: "fn flag(bytes b)->bool{return (bool).decode(b);}halt flag(bytes(callvalue()));", 1 => vec![1], 2;
    trailing_bytes: "fn read(bytes b)->uint{return (uint256).decode(b);}halt read(concat(bytes(uint(7)),slice('x',0,callvalue())));", 0 => word(7), 1;
    guarded_and_unguarded_sites: "fn pack(uint n)->bytes{return (uint8).encode(n);}uint x=callvalue();
        if(x<256){bytes a=pack(x);}halt pack(x);", 255 => bytes(&word(255)), 256;
    stale_argument_after_mutation: "fn at(uint[] a)->uint{return a[1];}uint[] a=[2,5];uint n=at(a);
        if(callvalue()>0){pop(a);}halt n+at(a);", 0 => word(10), 1;
    loop_rechecks_each_call: "fn calc(uint d)->uint{return 20/d;}uint i=2;uint n=0;
        while{if(n==callvalue()){break;}uint x=calc(i);i=i-1;n=n+1;}halt n;", 2 => word(2), 3;
    no_speculation_in_branch: "fn fail(uint d)->uint{return 9/d;}if(callvalue()==0){halt 10;}halt fail(0);", 0 => word(10), 1;
}

cases! {
    explicit_revert: "fn ensure(bool ok){if(!ok){revert 'bad';}}ensure(false);halt 7;", 0 => Reverted(bytes(b"bad"));
    halt_through_expression: "fn stop(uint x)->uint{halt x;}fn f(uint x)->uint{return 3+stop(x);}revert f(callvalue());", 9 => Returned(word(9));
    empty_halt: "fn stop(){halt;}fn wrapper(){stop();}wrapper();revert 'after';", 0 => Returned(vec![]);
    empty_revert: "fn stop(){revert;}fn wrapper(){stop();}wrapper();halt 8;", 0 => Reverted(vec![]);
    dynamic_revert: "fn fail(bytes b)->uint{revert concat(b,'!');}fn wrap(uint n)->uint{return fail(bytes(n));}halt wrap(8);", 0 =>
        Reverted(bytes(&[word(8),vec![33]].concat()));
    first_revert_wins: "fn fail(bytes b)->uint{revert b;}fn choose(uint a,uint b)->uint{return b;}
        halt choose(fail('first'),fail('second'));", 0 => Reverted(bytes(b"first"));
    failed_argument_before_body: "fn bad()->uint{revert 'arg';}fn f(uint n)->uint{revert 'body';}halt f(bad());", 0 => Reverted(bytes(b"arg"));
    argument_halt_before_revert: "fn stop()->uint{halt 3;}fn fail(uint x){revert 'body';}fail(stop());halt 7;", 0 => Returned(word(3));
    direct_recursion: "fn fact(uint n)->uint{if(n==0){return 1;}return n*fact(n-1);}halt fact(callvalue());", 7 => Returned(word(5040));
    tail_recursion: "fn sum(uint n,uint s)->uint{if(n==0){return s;}return sum(n-1,n+s);}halt sum(callvalue(),3);", 10 => Returned(word(58));
    mutual_recursion: "fn a(uint n)->bool{if(n==0){return true;}return b(n-1);}
        fn b(uint n)->bool{if(n==0){return false;}return a(n-1);}halt a(9)||b(10);", 0 => Returned(vec![0]);
    multiple_recursive_calls: "fn fib(uint n)->uint{if(n<2){return n;}return fib(n-1)+fib(n-2);}halt fib(7);", 0 => Returned(word(13));
    recursive_callee_with_leaf: "fn square(uint x)->uint{return x*x;}fn sum(uint n)->uint{if(n==0){return 0;}
        return square(n)+sum(n-1);}halt square(2)+sum(4);", 0 => Returned(word(34));
    live_slots_across_recursion: "fn f(uint n)->uint{if(n==0){return 1;}uint x=n+2;uint t=f(n-1);return x+t*n;}
        uint saved=callvalue()+1;halt saved+f(3);", 8 => Returned(word(50));
    recursive_dynamic_arguments: "fn f(bytes b,uint n)->bytes{if(n==0){return b;}bytes child=f(concat(b,'x'),n-1);
        return concat(child,b);}halt f('a',3);", 0 => Returned(bytes(b"axxxaxxaxa"));
    recursive_nonlocal_revert: "fn f(uint n)->uint{if(n==2){revert n;}return n+f(n-1);}halt f(7);", 0 => Reverted(word(2));
    recursive_nonlocal_halt: "fn f(uint n)->uint{if(n==0){halt 42;}return f(n-1);}revert f(4);", 0 => Returned(word(42));
}

#[test]
fn same_spelling_resolves_in_defining_module() {
    let code = linked("import a from 'a.mul';import b from 'b.mul';fn step(uint x)->uint{return x+10;}
        halt a.run(2)*100+b.run(2)*10+step(2);",&[
        ("a.mul","fn step(uint x)->uint{return x+1;}export fn run(uint x)->uint{return step(x);}revert;"),
        ("b.mul","fn step(uint x)->uint{return x*3;}export fn run(uint x)->uint{return step(x);}halt 0;"),
    ]);
    assert_eq!(execute(&code,0),Returned(word(372)));
}

#[test]
fn shared_dependency_and_forward_references() {
    let code = linked("import a from 'dir/a.mul';import b from 'b.mul';halt a.run(callvalue())+b.run(callvalue());",&[
        ("dir/a.mul","import m from '../shared.mul';export fn run(uint x)->uint{return m.f(x)+1;}"),
        ("b.mul","import lib from 'shared.mul';export fn run(uint n)->uint{return lib.f(n)*2;}"),
        ("shared.mul","export fn f(uint x)->uint{return square(x);}fn square(uint x)->uint{return x*x;}"),
    ]);
    assert_eq!(execute(&code,3),Returned(word(28)));
}

#[test]
fn module_specific_abi_survives_wrapper_calls() {
    let src = "import a from 'a/f.mul';import b from 'b/f.mul';halt a.read(bytes(callvalue()))+b.read(bytes(callvalue()));";
    let read_number = "import t from 'api.json';export fn read(bytes data)->uint{return t.get().decode(data);}";
    let module = "import t from 'api.json';export fn read(bytes data)->uint{return uint(t.get().decode(data));}";
    let flag = r#"[{"type":"function","name":"get","stateMutability":"view","inputs":[],"outputs":[{"type":"bool"}]}]"#;
    let number = r#"[{"type":"function","name":"get","stateMutability":"view","inputs":[],"outputs":[{"type":"uint256"}]}]"#;
    let code = linked(src,&[("a/f.mul",read_number),("b/f.mul",module),("a/api.json",number),("b/api.json",flag)]);
    assert_eq!(execute(&code,1),Returned(word(2)));
    assert_eq!(execute(&code,2),Reverted(vec![]));
}
