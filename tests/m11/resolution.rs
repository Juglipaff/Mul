use super::*;

fn imported(delta: u128) -> Analysis {
    let lib = format!("export fn add(uint x)->uint{{return x+{delta};}}");
    let main = String::from("import m from 'lib.mul';halt m.add(callvalue());");
    checked(&main, &[("lib.mul", &lib)])
}

#[test]
fn independent_programs_with_identical_paths_can_be_emitted_interleaved() {
    let a = imported(3);
    let b = imported(8);
    let first = emit(&a);
    assert_eq!(execute(&first, 1), Returned(word(4)));
    assert_eq!(execute(&emit(&b), 1), Returned(word(9)));
    drop(b);
    assert_eq!(emit(&a), first);
}

#[test]
fn changing_inputs_after_analysis_only_affects_new_programs() {
    let mut source = String::from("import m from 'lib.mul';halt m.f();");
    let mut lib = String::from("export fn f()->uint{return 12;}");
    let original = checked(&source, &[("lib.mul", &lib)]);
    lib.replace_range(.., "export fn f()->uint{return 99;}");
    let revised = checked(&source, &[("lib.mul", &lib)]);
    source.clear();
    lib.clear();
    assert_eq!(execute(&emit(&revised), 0), Returned(word(99)));
    assert_eq!(execute(&emit(&original), 0), Returned(word(12)));
}

#[test]
fn custom_entry_path_and_relative_imports_are_bound_during_analysis() {
    let a = resolve("app/start.mul", "import m from '../lib/m.mul';halt m.run(3);", &[
        ("lib/m.mul", "import h from './helpers/h.mul';export fn run(uint n)->uint{return h.f(n);}"),
        ("lib/helpers/h.mul", "export fn f(uint x)->uint{return x*4;}"),
    ]).unwrap();
    assert_eq!(execute(&emit(&a), 0), Returned(word(12)));
}

#[test]
fn diamond_imports_share_types_but_keep_private_functions_separate() {
    run("import l from 'l/a.mul';import r from 'r/a.mul';halt r.read(l.make(callvalue()));", &[
        ("l/a.mul", "import t from '../types.mul';fn step(uint x)->uint{return x+2;}
            export fn make(uint x)->t.S{return t.S(step(x));} revert;"),
        ("r/a.mul", "import t from '.././types.mul';fn step(uint x)->uint{return x*3;}
            export fn read(t.S x)->uint{return step(x.n);} halt 99;"),
        ("types.mul", "export struct S {uint n;}"),
    ], &[(4, Returned(word(18)))]);
}

#[test]
fn identical_names_in_two_imports_select_nominal_overloads() {
    let lib = "export struct Item {uint n;}";
    run("import l from 'a.mul';import r from 'b.mul';import p from 'pick.mul';
        halt p.f(l.Item(4))*100+p.f(r.Item(4));", &[
        ("a.mul", lib), ("b.mul", lib),
        ("pick.mul", "import x from 'b.mul';import y from 'a.mul';
            export fn f(x.Item v)->uint{return v.n+1;}
            export fn f(y.Item v)->uint{return v.n+2;}"),
    ], &[(0, Returned(word(605)))]);
}

#[test]
fn same_field_name_at_different_positions_uses_owning_layout() {
    run("import a from 'a.mul';import b from 'b.mul';
        a.S x=a.S(1,'abc');b.S y=b.S('d',2);x.n=y.n+callvalue();
        halt x.n*100+len(x.data)*10+len(y.data);", &[
        ("a.mul", "export struct S {uint n; bytes data;}"),
        ("b.mul", "export struct S {bytes data; uint n;}"),
    ], &[(3, Returned(word(531)))]);
}

#[test]
fn recursive_imported_types_keep_runtime_depth() {
    run("import t from 'tree.mul';t.Node n=t.leaf(1);
        uint i=0;while{if(i==callvalue()){break;}i=i+1;n=t.Node(i,[n]);}
        halt t.sum(n);", &[("tree.mul", "export struct Node {uint n;Node[] children;}
        export fn leaf(uint n)->Node{return Node(n,Node[]());}
        export fn sum(Node x)->uint{if(len(x.children)==0){return x.n;}
        return x.n+sum(x.children[0]);}")], &[(0, Returned(word(1))), (4, Returned(word(11)))]);
}

#[test]
fn public_compiler_and_detached_emission_agree_with_expected_behavior() {
    let source = "fn f(uint x)->uint{return 20/x;}if(callvalue()==0){revert 'zero';}halt f(callvalue());";
    let typed = emit(&checked(source, &[]));
    let public = mulc::compile(source).unwrap();
    for (x, expected) in [(0, Reverted(bytes(b"zero"))), (4, Returned(word(5)))] {
        assert_eq!(execute(&typed, x), expected);
        assert_eq!(execute(&public, x), expected);
    }
}

examples! {
    empty_program: "", 0 => Returned(vec![]);
    implicit_halt: "uint x=callvalue();", 9 => Returned(vec![]);
    constant_exit: "halt 2+3*4;", 0 => Returned(word(14));
    negative_literal: "halt -1;", 0 => Returned(vec![255;32]);
    folded_revert_payload: "revert concat('a','bc');", 0 => Reverted(bytes(b"abc"));
    contextual_bytes: "bytes x=0x1111111111111111111111111111111111111111;halt x;", 0 => Returned(bytes(&[17;20]));
    contextual_address: "address x=0x1111111111111111111111111111111111111111;halt x;", 0 => Returned(vec![17;20]);
    overload_by_arity: "fn f()->uint{return 2;}fn f(uint x)->uint{return x+3;}halt f(f());", 0 => Returned(word(5));
    overload_by_shape: "fn f(uint[] x)->uint{return 3;}fn f(uint[2] x)->uint{return 4;}
        uint[2] a=[1,2];uint[] b=[1,2];halt f(a)*10+f(b);", 0 => Returned(word(43));
    signed_and_unsigned_dispatch: "fn f(uint x)->uint{return 1;}fn f(sint x)->uint{return 2;}
        halt f(sint(callvalue()))*10+f(callvalue());", 7 => Returned(word(21));
    forward_reference: "halt f(7);fn f(uint x)->uint{return g(x);}fn g(uint x)->uint{return x+1;}", 0 => Returned(word(8));
    mutual_recursion: "fn even(uint n)->bool{if(n==0){return true;}return odd(n-1);}
        fn odd(uint n)->bool{if(n==0){return false;}return even(n-1);}halt odd(callvalue());", 5 => Returned(vec![1]);
    disjoint_locals: "uint n=0;{uint x=3;n=x;}{bytes x='hi';n=n+len(x);}halt n;", 0 => Returned(word(5));
    inner_and_outer_loop_targets: "uint i=0;uint n=0;while{if(i==3){break;}i=i+1;
        uint j=0;while{j=j+1;if(j==1){continue;}n=n+i;break;}}halt n;", 0 => Returned(word(6));
    tuple_order: "fn split(uint x)->(bytes b,uint n){return (bytes(x),x+1);}
        (bytes a,uint k)=split(callvalue());halt uint(a)*10+k;", 6 => Returned(word(67));
    recursive_serialization: "struct R {uint n; R[] kids;} halt R(1,[R(2,R[]())]);", 0 =>
        Returned(bytes(&[word(1),framed(1,&bytes(&[word(2),framed(0,&[])].concat()))].concat()));
    nested_copy_on_mutation: "struct S {bytes[] data;} S a=S(['hi']); S b=a;
        push(b.data,'!');b.data[0]='x';halt concat(a.data[0],concat(b.data[0],b.data[1]));", 0 => Returned(bytes(b"hix!"));
    parameter_copy: "fn f(uint[] xs)->uint{xs[0]=7;return xs[0];}uint[] a=[1];halt f(a)*10+a[0];", 0 => Returned(word(71));
    external_tuple: &format!("(bool ok,bytes b)=call({},0,'hi');if(!ok){{revert;}}halt b;",literal(&runtime::ECHO)), 0 => Returned(bytes(b"hi"));
    propagated_failure: &format!("(bool ok,bytes b)=call({},0,'bad');if(!ok){{revert b;}}halt;",literal(&runtime::FAIL)), 0 => Reverted(bytes(b"bad"));
    create_result_types: "(bool ok,address addr)=create(0,0x60015ff3);if(!ok){revert;}halt extcodesize(addr);", 0 => Returned(word(1));
}
