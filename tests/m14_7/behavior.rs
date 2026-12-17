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
