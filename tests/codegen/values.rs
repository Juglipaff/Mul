use super::*;

returns! {
    empty_bytes_have_prefix: "halt 0x;", 0 => bytes(&[]);
    utf8_byte_length: "halt len('é🦀');", 0 => word(6);
    zero_bytes_preserved: "halt 0x000100;", 0 => bytes(&[0,1,0]);
    concatenation: "halt concat('ab',concat('λ','!'));", 0 => bytes("abλ!".as_bytes());
    unicode_slice_is_bytes: "halt slice('é🦀',callvalue(),4);", 2 => bytes("🦀".as_bytes());
    end_slice: "halt slice('abc',callvalue(),0);", 3 => bytes(&[]);
    growing_slot: "bytes a='x'; uint n=callvalue(); bytes b='end'; a=concat(a,b); halt concat(a,bytes(n));", 3 => bytes(&[b"xend".to_vec(), word(3)].concat());
    shrinking_slot: "bytes a='abcdef'; uint n=callvalue(); bytes b='xyz'; a=slice(a,0,n); halt concat(a,b);", 2 => bytes(b"abxyz");
    copy_does_not_alias: "bytes a='abc'; bytes b=a; a='xyz'; halt b;", 0 => bytes(b"abc");
    equality_checks_length: "bytes a=slice('ab',0,callvalue()); halt a=='ab';", 1 => vec![0];
    equal_bytes: "halt slice('abcd',1,callvalue())=='bc';", 2 => vec![1];
    dynamic_hash: "halt keccak(slice('abc',0,callvalue()));", 3 => bytes(&Keccak256::digest(b"abc"));
    fixed_layout: "bool[3] a=[true,false,true]; halt a;", 0 => vec![1,0,1];
    dynamic_count: "uint[] xs=[1,2]; halt xs;", 0 => prefixed(2,&[word(1),word(2)].concat());
    variable_fixed_array: "bytes[2] xs=['a','bc']; halt xs;", 0 => bytes(&[bytes(b"a"),bytes(b"bc")].concat());
    empty_dynamic: "uint[] xs=uint[](); halt xs;", 0 => prefixed(0,&[]);
    fixed_slice: "uint[3] a=[4,5,6]; uint[] b=slice(a,callvalue(),2); halt b;", 1 => prefixed(2,&[word(5),word(6)].concat());
    concat_arrays: "bool[] a=[true]; bool[] b=[false,true]; halt concat(a,b);", 0 => prefixed(3,&[1,0,1]);
    push_pop: "uint[] a=uint[](); push(a,7); push(a,8); pop(a); halt a[0]+len(a);", 0 => word(8);
    nested_index: "uint[][] rows=[[1],[2,3]]; rows[0]=[8,9,10]; halt rows[1][callvalue()];", 1 => word(3);
    nested_splice: "bytes[] a=['x','z']; push(a,'tail'); a[0]='longer'; pop(a); halt a;", 0 => prefixed(2,&[bytes(b"longer"),bytes(b"z")].concat());
    array_copy: "uint[] a=[1,2]; uint[] b=a; b[0]=9; push(b,3); halt a[0]+len(a);", 0 => word(3);
    array_param_copy: "fn f(uint[] a){a[0]=7;push(a,3);} uint[] xs=[1]; f(xs); halt xs[0];", 0 => word(1);
    array_equality: "uint[] a=[1,2]; uint[] b=[1,callvalue()]; halt a==b;", 2 => vec![1];
    fixed_struct_layout: "struct P {bool b; address a; uint n;} halt P(true,caller(),callvalue());", 9 => [vec![1],runtime::USER.to_vec(),word(9)].concat();
    dynamic_struct_layout: "struct P {bool b; bytes x;} halt P(true,'abc');", 0 => bytes(&[vec![1],bytes(b"abc")].concat());
    struct_mutation: "struct P {bytes x; uint n;} P p=P('abc',7); P q=p; q.x='longer'; q.n=2; halt p.n+q.n+len(q.x);", 0 => word(15);
    array_of_structs: "struct P {bytes x; uint n;} P[] a=[P('a',1),P('b',2)]; a[0].x='larger'; a[1].n=callvalue(); halt a[1].n;", 17 => word(17);
    struct_of_arrays: "struct S {uint[] xs; bool ok;} S s=S(uint[](),true); push(s.xs,callvalue()); if(s.ok){halt s.xs[0];} revert;", 42 => word(42);
    nested_struct_copy: "struct A {bytes x;} struct B {A a;} B b=B(A('x')); B c=b; c.a.x='new'; halt b.a.x;", 0 => bytes(b"x");
}

traps! {
    invalid_slice_end: "halt slice('abc',callvalue(),2);", 2;
    overflowing_slice_end: "halt slice('abc',callvalue()-1,1);", 0;
    oversized_slice_start: "halt slice('abc',callvalue(),0);", 4294967296;
    invalid_array_read: "uint[] xs=[1]; halt xs[callvalue()];", 1;
    invalid_array_write: "uint[] xs=[1]; xs[callvalue()]=0; halt;", 1;
    invalid_fixed_index: "uint[2] xs=[1,2]; halt xs[callvalue()];", 2;
    invalid_array_slice: "bool[] xs=[true]; halt slice(xs,0,callvalue());", 2;
    pop_empty: "uint[] xs=uint[](); pop(xs);", 0;
    pop_after_last_removed: "uint[] xs=[1]; pop(xs); pop(xs);", 0;
}
