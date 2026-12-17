use super::*;
use sema::ErrorKind::*;

pub(super) fn linked(source: &str, imports: &[(&str,&str)], input: u128, expected: Outcome) {
    let generated = emit(source, imports);
    let dir = Workspace::new();
    for &(path, text) in imports {
        let path = dir.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fs::write(dir.0.join("main.mul"), source).unwrap();
    let result = dir.run(&["main.mul","out.bin"]);
    assert!(result.status.success(), "{source}: {result:?}");
    let published = fs::read(dir.0.join("out.bin")).unwrap();
    assert_eq!(execute(&generated,input),expected,"direct pipeline");
    assert_eq!(execute(&published,input),expected,"published binary");
}

#[test]
fn normalized_imports_share_nominal_type_identity() {
    linked("import a from 'lib/types.mul';import b from './lib/../lib/types.mul';
        a.Box x=b.Box(callvalue());halt a.get(x);", &[
        ("lib/types.mul","export struct Box {uint n;} export fn get(Box b)->uint{return b.n;}"),
    ], 23, Returned(word(23)));
}

#[test]
fn identical_export_names_do_not_cross_link() {
    linked("import a from 'a.mul';import b from 'b.mul';halt a.run(1)*10+b.run(1);", &[
        ("a.mul","fn step(uint x)->uint{return x+1;}export fn run(uint x)->uint{return step(x);}"),
        ("b.mul","fn step(uint x)->uint{return x+2;}export fn run(uint x)->uint{return step(x);}"),
    ],0,Returned(word(23)));
}

#[test]
fn imported_overload_resolves_by_full_qualified_type() {
    linked("import a from 'a.mul'; import b from 'b.mul'; import c from 'c.mul';
        halt c.pick(a.S(1))*10+c.pick(b.S(1));", &[
        ("a.mul","export struct S {uint n;}"),
        ("b.mul","export struct S {uint n;}"),
        ("c.mul","import first from 'a.mul';import second from 'b.mul';
            export fn pick(first.S x)->uint{return 1;} export fn pick(second.S x)->uint{return 2;}"),
    ],0,Returned(word(12)));
}

#[test]
fn qualified_nested_arrays_link_across_files() {
    linked("import m from 'lib/m.mul';import t from 'types.mul';
        t.S[] xs=[t.S(7),t.S(8)]; halt m.select(xs,callvalue());", &[
        ("lib/m.mul","import t from '../types.mul';export fn select(t.S[] xs,uint i)->uint{return xs[i].n;}"),
        ("types.mul","export struct S {uint n;}"),
    ],1,Returned(word(8)));
}

#[test]
fn later_failed_overload_cannot_change_argument_types() {
    for declarations in [
        "fn f(uint x,bool y)->uint{return x;} fn f(sint x,bytes y)->uint{return 99;}",
        "fn f(sint x,bytes y)->uint{return 99;} fn f(uint x,bool y)->uint{return x;}",
    ] {
        let source = format!("{declarations} halt f(7,true);");
        assert_eq!(execute(&emit(&source,&[]),0),Returned(word(7)));
    }
}

#[test]
fn overload_resolution_does_not_depend_on_return_context() {
    rejected("fn f(uint x)->bool{return true;}fn f(sint x)->uint{return 0;}bool b=f(1);", AmbiguousOverload);
}

#[test]
fn ambiguous_twenty_byte_literal_needs_context() {
    rejected("fn f(address a){}fn f(bytes b){} f(0x00112233445566778899aabbccddeeff00112233);", AmbiguousOverload);
}

#[test]
fn nested_mutation_requires_a_writable_root() {
    for source in [
        "struct S {uint[] a;} push(S(uint[]()).a,1);",
        "fn rows()->uint[][]{return [[1]];}pop(rows()[0]);",
        "push([[1]][0],2);",
    ] {
        rejected(source, TypeMismatch);
    }
}

#[test]
fn self_referential_types_have_no_finite_abi_signature() {
    rejected("struct S {S[] children;} S x=S(S[]()); halt (S).encode(x);", InvalidAbiType);
}

#[test]
fn invalid_non_dynamic_type_cycles_are_diagnostics() {
    for source in [
        "struct A {A selfRef;}",
        "struct A {B[2] bs;}struct B {A a;}",
        "struct A {B b;}struct B {C c;}struct C {A a;}",
    ] {
        rejected(source, RecursiveType);
    }
}

#[test]
fn overdeep_expression_fails_cleanly_and_preserves_output() {
    let dir = Workspace::new();
    let source = format!("halt {}1{};", "(".repeat(256), ")".repeat(256));
    fs::write(dir.0.join("main.mul"),source).unwrap();
    fs::write(dir.0.join("out.bin"),b"previous").unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_mulc"));
    command.args(["main.mul","out.bin"]);
    let result = isolated(&dir,command);
    assert_eq!(result.status.code(),Some(1),"{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("main.mul"));
    assert_eq!(fs::read(dir.0.join("out.bin")).unwrap(),b"previous");
}

#[test]
fn many_source_modules_keep_each_import_context() {
    let dir = Workspace::new();
    for i in 0..32 {
        let text = if i==31 {
            "export fn f()->uint{return 1;}".to_owned()
        } else {
            format!("import m from 'm{}.mul'; export fn f()->uint{{return m.f()+1;}}",i+1)
        };
        fs::write(dir.0.join(format!("m{i}.mul")),text).unwrap();
    }
    fs::write(dir.0.join("main.mul"),"import m from 'm0.mul'; halt m.f();").unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_mulc"));
    command.args(["main.mul","out.bin"]);
    let result = isolated(&dir,command);
    assert!(result.status.success(),"{result:?}");
    let code = fs::read(dir.0.join("out.bin")).unwrap();
    assert_eq!(execute(&code,0),Returned(word(32)));
}
