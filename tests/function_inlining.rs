#[path = "common/runtime.rs"]
mod runtime;
#[path = "common/analysis.rs"]
mod support;

use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};
use support::{checked, literal, word};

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

macro_rules! guarded {
    ($($name:ident: $source:expr, $good:expr => $expected:expr, $bad:expr;)+) => {$(
        #[test]
        fn $name() {
            run($source,&[($good,Returned($expected)),($bad,Reverted(vec![]))]);
        }
    )+};
}

mod behavior {
    use super::*;
    use sha3::{Digest,Keccak256};

    cases! {
        zero_arg: "fn read()->uint{return callvalue();}halt read()+read();", 19 => Returned(word(38));
        constant_return: "fn answer()->uint{return 42;}halt answer();", 3 => Returned(word(42));
        forward_reference: "halt scale(callvalue());fn scale(uint n)->uint{return twice(n)+1;}fn twice(uint n)->uint{return n*2;}", 6 => Returned(word(13));
        ordered_operands: "fn diff(uint a,uint b)->uint{return a-b;}halt diff(100,diff(37,callvalue()));", 12 => Returned(word(75));
        substitute_expression_with_precedence: "fn sq(uint x)->uint{return x*x;}halt 3+sq(callvalue()+2)*2;", 4 => Returned(word(75));
        argument_reordered_in_body: "fn digits(uint a,uint b,uint c)->uint{return 100*c+10*b+a;}halt digits(1,callvalue(),3);", 2 => Returned(word(321));
        unsigned_wrap: "fn inc(uint x)->uint{return x+1;}halt inc(~callvalue());", 0 => Returned(word(0));
        full_width: "fn flip(uint x)->uint{return ~x;}halt flip(callvalue());", 0 => Returned(vec![255;32]);
        signed_division: "fn div(sint a,sint b)->sint{return a/b;}halt div(-17,sint(callvalue()));", 5 =>
            Returned([vec![255;31],vec![253]].concat());
        signed_comparison: "fn less(sint a,sint b)->bool{return a<b;}halt less(-1,sint(callvalue()));", 0 => Returned(vec![1]);
        bool_return_as_value: "fn odd(uint n)->bool{return n%2==1;}halt uint(odd(callvalue()))*10+uint(odd(4));", 3 => Returned(word(10));
        address_return: "fn who(bool b)->address{if(b){return caller();}return self();}halt who(callvalue()>0);", 1 => Returned(runtime::USER.to_vec());
        mixed_tuple: "fn pack(uint x)->(address a,bool b,uint n,bytes d){return (caller(),x>3,x+1,bytes(x));}
        (address who,bool ok,uint n,bytes d)=pack(callvalue());if(!ok||who!=caller()){revert;}halt concat(bytes(n),d);", 7 =>
            Returned(bytes(&[word(8),word(7)].concat()));
        tuple_swap: "fn swap(uint a,uint b)->(uint x,uint y){return (b,a);}(uint p,uint q)=swap(7,callvalue());halt p*10+q;", 3 => Returned(word(37));
        multiple_call_sites: "fn f(uint x)->uint{uint y=x+3;return y*y;}uint a=f(1);uint b=f(callvalue());halt a*100+b;", 2 => Returned(word(1625));
        callee_local_names: "fn f(uint x)->uint{uint y=x+1;return y*2;}uint x=7;uint y=3;uint z=f(y);halt x*100+y*10+z;", 0 => Returned(word(738));
        parameter_reassignment: "fn change(uint a)->uint{a=a+1;return a;}uint x=callvalue();uint y=change(x);halt x*10+y;", 4 => Returned(word(45));
        same_actual_two_formals: "fn change(uint a,uint b)->uint{a=7;return a*10+b;}uint x=callvalue();halt change(x,x);", 3 => Returned(word(73));
        scopes_across_calls: "fn left(uint x)->uint{uint y=x*2;return y;}fn right(uint x)->uint{uint y=x+2;return y;}
        halt left(right(callvalue()))+right(left(callvalue()));", 3 => Returned(word(18));
        overloaded_exact_type: "fn f(bool x)->uint{return uint(x)+10;}fn f(uint x)->uint{return x+1;}
        fn f(bytes x)->uint{return len(x)*100;}halt f(true)+f(callvalue())+f('abc');", 7 => Returned(word(319));
        overload_nested_call: "fn f(uint x)->bool{return x>1;}fn f(bool x)->uint{return uint(x)+10;}halt f(f(callvalue()));", 2 => Returned(word(11));
        shared_callee_diamond: "fn leaf(uint n)->uint{return n+1;}fn l(uint n)->uint{return leaf(n)*3;}
        fn r(uint n)->uint{return leaf(n+2);}halt l(callvalue())+r(callvalue());", 4 => Returned(word(22));
        early_branch: "fn pick(uint n)->uint{if(n==0){return 8;}return 42/n;}halt pick(callvalue())+1;", 0 => Returned(word(9));
        nested_returns: "fn pick(uint n)->uint{if(n>1){if(n>2){return 7;}return 9;}return 3;}
        halt pick(1)*100+pick(2)*10+pick(3);", 0 => Returned(word(397));
        void_return_resumes_caller: "fn check(bool ok){if(ok){return;}revert 'stop';}check(true);halt 7;", 0 => Returned(word(7));
        implicit_return_resumes_caller: "fn check(uint x){if(x==0){revert 'stop';}}check(callvalue());halt 9;", 1 => Returned(word(9));
        caller_loop_continue: "fn skip(uint x)->bool{return x%2==0;}uint i=0;uint s=0;while{if(i==callvalue()){break;}
        i=i+1;if(skip(i)){continue;}s=s+i;}halt s;", 6 => Returned(word(9));
        callee_loop_break_is_local: "fn first(uint n)->uint{while{if(n<3){break;}n=n-3;}return n;}
        uint i=0;uint sum=0;while{if(i==callvalue()){break;}sum=sum+first(i);i=i+1;}halt sum;", 5 => Returned(word(4));
        return_inside_loop: "fn first(uint n)->uint{while{if(n%2==0){return n;}n=n-1;}}halt first(7)+first(3);", 0 => Returned(word(8));
        live_caller_expression: "fn add(uint a,uint b)->uint{return a+b;}uint x=callvalue();halt (x+1)*add(add(x,3),add(4,x))-x;", 2 => Returned(word(31));
        call_inside_index: "fn idx(uint n)->uint{return n%3;}uint[] a=[4,5,6];a[idx(callvalue())]=7;halt a;", 4 => Returned(words(&[4,7,6]));
        call_inside_array_literal: "fn inc(uint x)->uint{return x+1;}uint[] a=[inc(2),inc(callvalue()),inc(inc(5))];halt a;", 7 => Returned(words(&[3,8,7]));
        bytes_snapshot: "fn append(bytes x)->bytes{x=concat(x,'!');return x;}bytes b='abc';halt concat(append(b),b);", 0 => Returned(bytes(b"abc!abc"));
        dynamic_tuple: "fn split(bytes x)->(bytes a,bytes b){return (slice(x,0,1),slice(x,1,len(x)-1));}
        (bytes first,bytes rest)=split('abcd');halt concat(rest,first);", 0 => Returned(bytes(b"bcda"));
        hash_wrapper: "fn digest(bytes x)->bytes{return keccak(x);}halt digest(bytes(callvalue()));", 9 =>
            Returned(bytes(&Keccak256::digest(word(9))));
        abi_wrapper: "fn payload(uint x,bytes y)->bytes{return (uint256,bytes).encode(x,y);}halt payload(callvalue(),'abc');", 9 =>
            Returned(bytes(&ethabi::encode(&[ethabi::Token::Uint(9.into()),ethabi::Token::Bytes(b"abc".to_vec())])));
        array_argument_independent: "fn bump(uint[] a)->uint[]{a[0]=a[0]+1;push(a,7);return a;}
        uint[] x=[2,3];uint[] y=bump(x);x[1]=4;halt concat(x,y);", 0 => Returned(words(&[2,4,3,3,7]));
        fixed_array_by_value: "fn swap(uint[2] a)->uint[2]{uint t=a[0];a[0]=a[1];a[1]=t;return a;}
        uint[2] a=[4,9];uint[2] b=swap(a);halt a[0]*10+b[0];", 0 => Returned(word(49));
        returned_aliases_independent: "fn pair(uint[] a)->(uint[] x,uint[] y){return (a,a);}
        (uint[] a,uint[] b)=pair([3,4]);push(a,9);pop(b);halt concat(a,b);", 0 => Returned(words(&[3,4,9,3]));
        struct_field_snapshot: "struct S {uint[] xs;bytes tag;}fn edit(S p)->S{push(p.xs,3);p.tag='new';return p;}
        S a=S([1,2],'old');S b=edit(a);halt concat(a.tag,concat(b.tag,bytes(len(a.xs)+len(b.xs))));", 0 =>
            Returned(bytes(&[b"oldnew".to_vec(),word(5)].concat()));
        repeated_dynamic_arguments: "fn merge(bytes[] a,bytes[] b)->bytes[]{a[0]='A';push(b,'B');return concat(a,b);}
        bytes[] x=['x'];halt concat(merge(x,x),x);", 0 => Returned(blobs(&[b"A",b"x",b"B",b"x"]));
    }
}

mod boundaries {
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
}

mod effects {
    use super::*;

    cases! {
        duplicated_parameter_once: &counter("fn f(uint x)->uint{return x*10+x;}uint n=f(tick());halt n*10+tick();"), 0 => Returned(word(112));
        reordered_parameters: &counter("fn f(uint a,uint b,uint c)->uint{return c*100+b*10+a;}halt f(tick(),tick(),tick());"), 0 => Returned(word(321));
        ignored_argument: &counter("fn f(uint x,uint y)->uint{return y;}halt f(tick(),tick())*10+tick();"), 0 => Returned(word(23));
        eager_argument_to_conditional: &counter("fn f(bool b,uint n)->uint{if(b){return n;}return 9;}halt f(false,tick())*10+tick();"), 0 => Returned(word(92));
        arguments_before_body: &counter("fn f(uint x,uint y)->uint{return tick()*100+y*10+x;}halt f(tick(),tick());"), 0 => Returned(word(321));
        nested_side_effects: &counter("fn f(uint n)->uint{return n*10+tick();}halt f(f(tick()));"), 0 => Returned(word(123));
        sibling_calls: &counter("fn f()->uint{return tick();}halt f()*100+f()*10+f();"), 0 => Returned(word(123));
        tuple_order: &counter("fn pair(uint x)->(uint a,uint b){return (tick(),x*10+tick());}
        (uint a,uint b)=pair(tick());halt a*100+b;"), 0 => Returned(word(213));
        discarded_tuple: &counter("fn pair()->(uint a,uint b){return (tick(),tick());}pair();halt tick();"), 0 => Returned(word(3));
        discarded_result: &counter("fn f(uint x)->uint{return x+tick();}f(tick());halt tick();"), 0 => Returned(word(3));
        skipped_and: &counter("fn check(uint n)->bool{return tick()==n;}if(callvalue()>0&&check(tick())){revert;}halt tick();"), 0 => Returned(word(1));
        skipped_or: &counter("fn test()->bool{return tick()>0;}if(callvalue()==0||test()){halt tick();}revert;"), 0 => Returned(word(1));
        eager_argument_inside_short_circuit: &counter("fn check(bool a,bool b)->bool{return a&&b;}bool ok=check(false,tick()>0);halt tick();"), 0 => Returned(word(2));
        untaken_branch: &counter("fn f()->uint{return tick();}uint x=7;if(callvalue()>0){x=f();}halt x*10+tick();"), 0 => Returned(word(71));
        target_before_rhs: &counter("fn id(uint x)->uint{return x;}uint[] a=[7,8];a[id(tick()-1)]=id(tick());halt a[0]*10+tick();"), 0 => Returned(word(23));
        call_inside_push: &counter("fn twice(uint n)->uint{return n+n;}uint[][] a=[[1],[2]];push(a[tick()-1],twice(tick()));halt a[0][1]*10+tick();"), 0 => Returned(word(43));
        void_early_return: &counter("fn act(bool skip){if(skip){return;}tick();}act(true);act(false);halt tick();"), 0 => Returned(word(2));
        recursive_side_effects: &counter("fn f(uint n)->uint{if(n==0){return tick();}uint a=tick();return a+f(n-1);}halt f(3)*10+tick();"), 0 => Returned(word(105));
        repeated_loop_site: &counter("fn twice(uint n)->uint{return n+n;}uint i=0;uint s=0;
        while{if(i==callvalue()){break;}s=s+twice(tick());i=i+1;}halt s*10+tick();"), 3 => Returned(word(124));
    }

    #[test]
    fn external_return_and_revert_payloads_survive_wrapper() {
        let src = format!("fn request(address to,bytes b)->(bool status,bytes result){{
        (bool ok,bytes out)=call(to,0,b);return (ok,out);}}
        (bool a,bytes x)=request({},'abc');(bool b,bytes y)=request({},'def');
        if(!a||b){{revert 'status';}}halt concat(y,x);",literal(&runtime::ECHO),literal(&runtime::FAIL));
        run(&src,&[(0,Returned(bytes(b"defabc")))]);
    }

    #[test]
    fn single_value_transfer_when_parameter_used_twice() {
        let src = format!("fn send()->uint{{(bool ok,bytes b)=call({},2,'abc');if(!ok){{revert 'transfer';}}return len(b);}}
        fn twice(uint n)->uint{{return n+n;}}uint x=twice(send());halt x*10+balance(self());",literal(&runtime::ECHO));
        run(&src,&[(5,Returned(word(63))),(1,Reverted(bytes(b"transfer")))]);
    }
}

mod properties {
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

    fn measure(source: &str, value: u128, expected: &[u8]) -> (Cost,engine::Effects) {
        let case = Case {
            name:source.into(),source:source.into(),value,expected:expected.to_vec(),
            native:vec![],hand:vec![],revert:false,calls:0,
        };
        let code = compile(source);
        let (metrics,effects) = fixture().env.measure(&case,"Mul",Some(&code));
        (Cost::read(&metrics),effects)
    }

    fn within(name: &str, actual: Cost, control: Cost, allowance: [u64;6]) {
        let cap = Cost(std::array::from_fn(|i| control.0[i]+allowance[i]));
        let issues = actual.excess(cap);
        assert!(issues.is_empty(),"{name}: {}\nactual {actual:?}, reference {control:?}",issues.join(", "));
    }

    fn equivalent(source: &str, control: &str, value: u128, expected: Vec<u8>, allowance: [u64;6]) {
        let (actual,effects) = measure(source,value,&expected);
        let (baseline,reference) = measure(control,value,&expected);
        assert_eq!(effects,reference,"{source}");
        within(source,actual,baseline,allowance);
    }

    #[test]
    fn benchmark_effects_and_regression_limits() {
        use mulc::{lexer::lex,parser::parse,sema::analyze,codegen::generate_typed};
        let f = fixture();
        let mut failures = vec![];
        let mut count = 0;
        for row in include_str!("fixtures/benchmark_baseline.txt").lines().skip(1) {
            let mut columns = row.split_ascii_whitespace();
            let name = columns.next().unwrap();
            let baseline = Cost(std::array::from_fn(|_| columns.next().unwrap().parse().unwrap()));
            let case = &f.cases[name];
            let ast = parse(&lex(&case.source).unwrap(),case.source.len()).unwrap();
            let typed = analyze(&ast,"main.mul",&f.imports).unwrap_or_else(|e| panic!("{name}: {e}"));
            let code = generate_typed(&typed).unwrap();
            let (_,native) = f.env.measure(case,"Solidity",None);
            let (manual,reference) = f.env.measure(case,"handwritten",Some(&case.hand));
            let (actual,effects) = f.env.measure(case,"Mul",Some(&code));
            assert_eq!(effects,reference,"{name}: V1 effects");
            assert_eq!(effects,native,"{name}: Solidity effects");
            let family = name.split('/').next().unwrap();
            let percent = match family {
                "pair" => 65,
                "array_literal" => 55,
                "reads" | "transfer" | "half" | "rollback" => 30,
                "batch" | "swap_v2" | "swap_v3" => 20,
                "grow" | "array_update" | "append_words" => 45,
                "middle" => 35,
                _ => 0,
            };
            let hand = Cost::read(&manual);
            let limit = Cost(std::array::from_fn(|i| {
                let old = baseline.0[i];
                if percent==0 { old+old.div_ceil(100) }
                else if i==5 { old }
                else { old-old.saturating_sub(hand.0[i])*percent/100 }
            }));
            let mut errors = Cost::read(&actual).excess(limit);
            let direct = match family {
                "affine_function" => Some("affine".to_owned()),
                "sum_calls" => Some(name.replacen("sum_calls/","sum/",1)),
                _ => None,
            };
            if let Some(other) = direct {
                let (cost,control) = measure(&f.cases[&other].source,case.value,&case.expected);
                assert_eq!(effects,control,"{name} vs {other}");
                let cap = Cost(std::array::from_fn(|i|cost.0[i]+LEAF[i]));
                errors.extend(Cost::read(&actual).excess(cap));
            }
            if !errors.is_empty() { failures.push(format!("{name}: {}",errors.join(", "))); }
            count+=1;
        }
        assert_eq!(count,88);
        assert_eq!(f.cases.len(),count);
        assert!(failures.is_empty(),"{}",failures.join("\n"));
    }


    const LEAF: [u64;6] = [2400,1800,48,576,550,96];
    const WRAPPER: [u64;6] = [16000,13000,240,3000,4000,192];

    macro_rules! paired {
        ($($name:ident: $source:expr, $control:expr, $value:expr => $expected:expr, $budget:expr;)+) => {$(
            #[test]
            fn $name() {
                equivalent($source,$control,$value,$expected,$budget);
            }
        )+};
    }

    paired! {
        identity: "fn id(uint x)->uint{return x;}halt id(callvalue());",
            "halt callvalue();", 73 => word(73), LEAF;
        nullary_builtin: "fn value()->uint{return callvalue();}halt value();",
            "halt callvalue();", 9 => word(9), LEAF;
        constant: "fn answer()->uint{return 42;}halt answer();",
            "halt 42;", 0 => word(42), LEAF;
        affine: "fn f(uint x)->uint{return x*3+7;}halt f(callvalue());",
            "halt callvalue()*3+7;", 17 => word(58), LEAF;
        multi_argument: "fn f(uint a,uint b,uint c)->uint{return a*b+c;}halt f(callvalue(),4,3);",
            "halt callvalue()*4+3;", 11 => word(47), LEAF;
        checked_division: "fn f(uint a,uint d)->uint{return a/d;}halt f(100,callvalue());",
            "halt 100/callvalue();", 7 => word(14), LEAF;
        nested_leaves: "fn inc(uint x)->uint{return x+1;}fn twice(uint x)->uint{return x*2;}halt twice(inc(callvalue()));",
            "halt (callvalue()+1)*2;", 9 => word(20), LEAF;
        overloaded_leaf: "fn f(uint x)->uint{return x+1;}fn f(bool b)->uint{return uint(b);}halt f(callvalue());",
            "halt callvalue()+1;", 10 => word(11), LEAF;
        boolean_predicate: "fn gt(uint x)->bool{return x>5;}if(gt(callvalue())){halt 7;}halt 4;",
            "if(callvalue()>5){halt 7;}halt 4;", 6 => word(7), LEAF;
        address_wrapper: "fn who()->address{return caller();}halt who();",
            "halt caller();", 0 => runtime::USER.to_vec(), LEAF;
        repeated_parameter: "fn sq(uint x)->uint{return x*x;}halt sq(callvalue());",
            "halt callvalue()*callvalue();", 7 => word(49), WRAPPER;
        single_local: "fn f(uint x)->uint{uint y=x*2;return y+1;}halt f(callvalue());",
            "uint y=callvalue()*2;halt y+1;", 8 => word(17), WRAPPER;
        early_return: "fn f(uint x)->uint{if(x==0){return 7;}return 100/x;}halt f(callvalue());",
            "uint x=callvalue();if(x==0){halt 7;}halt 100/x;", 5 => word(20), WRAPPER;
        tuple_wrapper: "fn f(uint x)->(uint a,uint b){return (x+1,x*2);}(uint a,uint b)=f(callvalue());halt a+b;",
            "uint x=callvalue();uint a=x+1;uint b=x*2;halt a+b;", 6 => word(19), WRAPPER;
        bytes_identity: "fn id(bytes x)->bytes{return x;}halt id(bytes(callvalue()));",
            "halt bytes(callvalue());", 33 => bytes(&word(33)), WRAPPER;
        array_length: "fn size(uint[] a)->uint{return len(a);}uint[] a=[1,callvalue(),7];halt size(a);",
            "uint[] a=[1,callvalue(),7];halt len(a);", 9 => word(3), WRAPPER;
        array_index: "fn at(uint[] a,uint i)->uint{return a[i];}uint[] a=[3,4,5];halt at(a,callvalue());",
            "uint[] a=[3,4,5];halt a[callvalue()];", 1 => word(4), WRAPPER;
        hash_wrapper: "fn hash(bytes x)->bytes{return keccak(x);}halt hash(bytes(callvalue()));",
            "halt keccak(bytes(callvalue()));", 13 => bytes(&Keccak256::digest(word(13))), WRAPPER;
        abi_wrapper: "fn pack(uint x)->bytes{return (uint256).encode(x);}halt pack(callvalue());",
            "halt (uint256).encode(callvalue());", 21 => bytes(&word(21)), WRAPPER;
    }

    fn chain(depth: usize, input: u128) {
        let mut src = String::from("fn f0(uint n)->uint{return n;}");
        for i in 1..=depth {
            src.push_str(&format!("fn f{i}(uint n)->uint{{return f{}(n);}}",i-1));
        }
        src.push_str(&format!("halt f{depth}(callvalue());"));
        equivalent(&src,"halt callvalue();",input,word(input),LEAF);
    }

    #[test]
    fn forwarding_chain_has_bounded_overhead() {
        for depth in [1,4,16,32,64] { chain(depth,19); }
    }

    fn repeated(n: usize, input: u128) {
        let src = format!("fn inc(uint a)->uint{{return a+1;}}uint x=callvalue();{}halt x;","x=inc(x);".repeat(n));
        let direct = format!("uint x=callvalue();{}halt x;","x=x+1;".repeat(n));
        equivalent(&src,&direct,input,word(input+n as u128),LEAF);
    }

    #[test]
    fn repeated_sites_have_no_per_call_frame_cost() {
        for n in [1,4,16,32] { repeated(n,5); }
    }

    fn loop_sum(n: u128) {
        let body = "uint s=0;uint i=callvalue();while{if(i==0){break;}s=EXPR;i=i-1;}halt s;";
        let helper = format!("fn add(uint x,uint y)->uint{{return x+y;}}{}",body.replace("EXPR","add(s,i)"));
        equivalent(&helper,&body.replace("EXPR","s+i"),n,word(n*(n+1)/2),LEAF);
    }

    #[test]
    fn loop_overhead_does_not_scale_with_iterations() {
        for n in [0,1,4,16,32,64,128] { loop_sum(n); }
    }

    #[test]
    fn two_leaf_helpers_in_loop() {
        let template = "uint i=0;uint s=0;while{if(i==callvalue()){break;}s=SUM;i=NEXT;}halt s;";
        let src = format!("fn sq(uint n)->uint{{return n*n;}}fn inc(uint n)->uint{{return n+1;}}{}",
            template.replace("SUM","s+sq(i)").replace("NEXT","inc(i)"));
        let direct = template.replace("SUM","s+i*i").replace("NEXT","i+1");
        equivalent(&src,&direct,32,word((0..32u128).map(|i|i*i).sum()),WRAPPER);
    }

    #[test]
    fn imported_leaf_near_local_expression() {
        let source = "import math from 'math.mul';halt math.f(callvalue());";
        let code = linked(source,&[("math.mul","fn twice(uint x)->uint{return x*2;}export fn f(uint n)->uint{return twice(n)+1;}")]);
        let case = Case {name:"imported leaf".into(),source:source.into(),value:8,expected:word(17),
            native:vec![],hand:vec![],revert:false,calls:0};
        let (actual,effects) = fixture().env.measure(&case,"Mul",Some(&code));
        let (baseline,reference) = measure("halt callvalue()*2+1;",8,&case.expected);
        assert_eq!(effects,reference);
        within(source,Cost::read(&actual),baseline,LEAF);
    }

    #[test]
    fn division_failure_near_direct_guard() {
        let src = "fn divBy(uint d)->uint{return 100/d;}halt divBy(callvalue());";
        let case = Case {name:"checked leaf".into(),source:src.into(),value:0,expected:vec![],
            native:vec![],hand:vec![],revert:true,calls:0};
        let env = &fixture().env;
        let (actual,effects) = env.measure(&case,"Mul",Some(&compile(src)));
        let (baseline,reference) = env.measure(&case,"direct",Some(&compile("halt 100/callvalue();")));
        assert_eq!(effects,reference);
        within(src,Cost::read(&actual),Cost::read(&baseline),LEAF);
    }

    fn shared_literal(size: usize, sites: usize) {
        let data: Vec<u8> = (0..size).map(|i|(i*73+19) as u8).collect();
        let declaration = format!("fn digest(uint n)->uint{{bytes b={};return uint(keccak(concat(b,bytes(n))));}}",literal(&data));
        let mut src = declaration;
        let mut expected = Vec::new();
        for i in 0..sites {
            src.push_str(&format!("if(callvalue()=={i}){{halt digest({i});}}"));
            expected.push(Keccak256::digest([data.clone(),word(i as u128)].concat()).to_vec());
        }
        src.push_str("revert;");
        let code = compile(&src);
        let cap = size+5500+sites*650;
        assert!(code.len()<=cap,"{sites} sites with {size} bytes: {} program bytes exceed {cap}",code.len());
        for i in [0,sites-1] {
            assert_eq!(execute(&code,i as u128),Returned(expected[i].clone()));
        }
        assert_eq!(execute(&code,sites as u128),Reverted(vec![]));
    }

    #[test]
    fn large_shared_literal_has_bounded_program_size() {
        shared_literal(4096,12);
    }

    fn diamond(depth: usize) {
        let mut source = String::from("fn f0(uint n)->uint{return n+1;}");
        for i in 1..=depth {
            let prev=i-1;
            source.push_str(&format!("fn f{i}(uint n)->uint{{if(n%2==0){{return f{prev}(n+1);}}return f{prev}(n+3);}}"));
        }
        source.push_str(&format!("halt f{depth}(callvalue());"));
        let code=compile(&source);
        let cap=4000+depth*3000;
        assert!(code.len()<=cap,"depth {depth}: {} program bytes exceed {cap}",code.len());
        for input in [0u128,1,10,19] {
            let mut expected=input;
            for _ in 0..depth { expected+=if expected%2==0 {1} else {3}; }
            assert_eq!(execute(&code,input),Returned(word(expected+1)));
        }
    }

    #[test]
    fn branching_call_graph_avoids_exponential_code_growth() {
        for depth in [4,8,12] { diamond(depth); }
    }

    #[test]
    fn recursive_calls_keep_bounded_frame_growth() {
        let src = "fn inc(uint x)->uint{return x+1;}fn f(uint n)->uint{if(n==0){return 0;}return inc(f(n-1));}halt f(callvalue());";
        let direct = "fn f(uint n)->uint{if(n==0){return 0;}return f(n-1)+1;}halt f(callvalue());";
        for depth in [0,1,8,32] {
            equivalent(src,direct,depth,word(depth),[30000,25000,512,5000,7600,512]);
        }
    }

    #[test]
    fn external_transfer_wrapper_preserves_effects_and_rollback() {
        let f = fixture();
        for name in ["transfer","rollback"] {
            let case = &f.cases[name];
            let exit = if case.revert {"revert;"} else {"halt result;"};
            let src = format!("import t from 'Asset.json';
            fn send(address token,uint amount)->uint{{
                (bool sent,bytes reply)=call(token,0,t.transfer(address,uint256).encode(caller(),amount));
                if(!sent){{revert;}}return uint(reply);
            }}uint result=send({:#x},callvalue());{exit}",f.env.asset);
            let code = linked(&src,&[("Asset.json",f.imports["Asset.json"].as_str())]);
            let (actual,effects)=f.env.measure(case,"wrapped",Some(&code));
            let (baseline,reference)=f.env.measure(case,"direct",Some(&linked(&case.source,&[("Asset.json",f.imports["Asset.json"].as_str())])));
            let (_,native)=f.env.measure(case,"Solidity",None);
            assert_eq!(effects,reference,"{name}");
            assert_eq!(effects,native,"{name}");
            within(name,Cost::read(&actual),Cost::read(&baseline),[110000,95000,1700,15000,29000,768]);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases:16, max_shrink_iters:12, failure_persistence:None, ..Default::default() })]

        #[test]
        fn affine_leaf_vs_expression(a in 1u128..1000, b in 0u128..1000, x in 0u128..100000) {
            let source=format!("fn f(uint n)->uint{{return n*{a}+{b};}}halt f(callvalue());");
            let direct=format!("halt callvalue()*{a}+{b};");
            equivalent(&source,&direct,x,word(x*a+b),LEAF);
        }

        #[test]
        fn forwarding_depth(depth in 1usize..33, x in 0u128..100000) {
            chain(depth,x);
        }

        #[test]
        fn leaf_site_count(n in 1usize..33, x in 0u128..100000) {
            repeated(n,x);
        }

        #[test]
        fn arbitrary_loop_trip_count(n in 0u128..97) {
            loop_sum(n);
        }

        #[test]
        fn arbitrary_shared_payload(size in 1024usize..4097, sites in 3usize..10) {
            shared_literal(size,sites);
        }

        #[test]
        fn branching_graph_size(depth in 2usize..11) {
            diamond(depth);
        }

        #[test]
        fn variable_arity(n in 1usize..9, x in 0u128..100000) {
            let params=(0..n).map(|i|format!("uint x{i}")).collect::<Vec<_>>().join(",");
            let args=vec!["callvalue()";n].join(",");
            let body=(0..n).map(|i|format!("x{i}")).collect::<Vec<_>>().join("+");
            let direct=format!("halt {};",vec!["callvalue()";n].join("+"));
            let src=format!("fn add({params})->uint{{return {body};}}halt add({args});");
            equivalent(&src,&direct,x,word(x*n as u128),LEAF);
        }
    }

    mod budget_checks {
        include!("common/cost.rs");
    }
}


fn sequence(items: &[Vec<u8>]) -> Vec<u8> {
    [(items.len() as u32).to_le_bytes().to_vec(),items.concat()].concat()
}

fn words(values: &[u128]) -> Vec<u8> {
    sequence(&values.iter().copied().map(word).collect::<Vec<_>>())
}

fn blobs(values: &[&[u8]]) -> Vec<u8> {
    sequence(&values.iter().map(|v| bytes(v)).collect::<Vec<_>>())
}

fn array(values: &[u128]) -> String {
    if values.is_empty() { return "uint[]()".into(); }
    format!("[{}]",values.iter().map(u128::to_string).collect::<Vec<_>>().join(","))
}
