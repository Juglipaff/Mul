#[path = "common/analysis.rs"]
mod support;

use support::*;
use mulc::sema::{Analysis, ErrorKind::*, SemanticType as Ty};
use proptest::prelude::*;
use std::ops::Range;

fn span(source: &str, expression: &str) -> Range<usize> {
    let mut hits = source.match_indices(expression);
    let start = hits.next().unwrap_or_else(|| panic!("missing {expression:?} in {source}")).0;
    assert!(hits.next().is_none(), "ambiguous fixture {expression:?}");
    start..start + expression.len()
}

fn typed(a: &Analysis, source: &str, expression: &str, expected: Ty) {
    assert_eq!(a.type_at(span(source, expression)), Some(&expected), "{expression} in {source}");
}

fn constant(a: &Analysis, source: &str, expression: &str, expected: &[u8]) {
    assert_eq!(a.constant_bytes(span(source, expression)), Some(expected), "{expression} in {source}");
}

#[test]
fn nested_expressions_keep_types_and_constants_after_sources_are_dropped() {
    let source = "// λ\nuint n=callvalue()+3*7; halt n>10;";
    let a = checked(source, &[]);
    for expr in ["callvalue()", "3*7", "callvalue()+3*7"] {
        typed(&a, source, expr, Ty::Uint);
    }
    typed(&a, source, "n>10", Ty::Bool);
    constant(&a, source, "3*7", &word(21));
    for expr in ["callvalue()", "callvalue()+3*7", "n>10"] {
        assert_eq!(a.constant_bytes(span(source, expr)), None);
    }
}

#[test]
fn overload_attempts_do_not_leak_literal_types() {
    let good = "fn pick(sint x,bool b)->sint{return x;}";
    let bad = "fn pick(uint x,bytes b)->uint{return x;}";
    for declarations in [format!("{good}{bad}"), format!("{bad}{good}")] {
        let source = format!("{declarations} halt pick(17,true);");
        let a = checked(&source, &[]);
        typed(&a, &source, "17", Ty::Sint);
        typed(&a, &source, "pick(17,true)", Ty::Sint);
        constant(&a, &source, "17", &word(17));
    }
}

#[test]
fn alias_normalization_retains_declaring_module_and_array_shape() {
    let source = "import a from 'types.mul'; import b from './dir/../types.mul';
        b.Row[2][] rows=[[a.Row(4),b.Row(5)]]; halt rows[0][1].id;";
    let a = checked(source, &[("types.mul", "export struct Row {uint id;}")]);
    let row = Ty::Struct { module: "types.mul".into(), name: "Row".into() };
    let pair = Ty::Array(Box::new(row.clone()), Some(2));
    typed(&a, source, "a.Row(4)", row.clone());
    typed(&a, source, "b.Row(5)", row.clone());
    typed(&a, source, "[[a.Row(4),b.Row(5)]]", Ty::Array(Box::new(pair.clone()), None));
    typed(&a, source, "rows[0]", pair);
    typed(&a, source, "rows[0][1]", row);
    typed(&a, source, "rows[0][1].id", Ty::Uint);
}

#[test]
fn same_byte_ranges_in_sibling_modules_are_independent() {
    let left = "export fn f()->uint{return 1234;}";
    let right = "export fn f()->bool{return true;}";
    let a = checked("import l from 'l.mul'; import r from 'r.mul'; if(r.f()){halt l.f();}",
        &[("l.mul", left), ("r.mul", right)]);
    let range = span(left, "1234");
    assert_eq!(range, span(right, "true"));
    typed(&a.imports["l.mul"], left, "1234", Ty::Uint);
    typed(&a.imports["r.mul"], right, "true", Ty::Bool);
    constant(&a.imports["l.mul"], left, "1234", &word(1234));
    constant(&a.imports["r.mul"], right, "true", &[1]);
}

#[test]
fn tuple_void_and_builtin_results_remain_distinct() {
    let source = "fn split(uint n)->(uint a,bytes b){return (n,bytes(n));}
        (uint x,bytes y)=split(5); uint[] xs=uint[](); push(xs,x);
        (bool ok,bytes ret)=call(self(),0,y); halt ok;";
    let a = checked(source, &[]);
    typed(&a, source, "split(5)", Ty::Tuple(vec![Ty::Uint, Ty::Bytes]));
    typed(&a, source, "push(xs,x)", Ty::Void);
    typed(&a, source, "call(self(),0,y)", Ty::Tuple(vec![Ty::Bool, Ty::Bytes]));
}

#[test]
fn abi_decisions_include_output_types_and_canonical_selector() {
    let source = "import t from 'api.json';bytes sig=t.transfer(address,uint256).selector;
        bool ok=t.transfer(address,uint256).decode(bytes(callvalue()));halt ok;";
    let json = r#"[{"type":"function","name":"transfer","stateMutability":"nonpayable",
        "inputs":[{"type":"address"},{"type":"uint"}],"outputs":[{"type":"bool"}]}]"#;
    let a = checked(source, &[("api.json", json)]);
    let selector = "t.transfer(address,uint256).selector";
    typed(&a, source, selector, Ty::Bytes);
    constant(&a, source, selector, &[0xa9,0x05,0x9c,0xbb]);
    typed(&a, source, "t.transfer(address,uint256).decode(bytes(callvalue()))", Ty::Bool);
}

#[test]
fn invalid_transitive_reference_points_into_owning_source() {
    let lib = "// λ\nexport fn run()->uint{return unknown;}";
    let err = resolve("main.mul", "import m from 'lib/m.mul';halt m.f();", &[
        ("lib/m.mul", "import n from '../n.mul';export fn f()->uint{return n.run();}"),
        ("n.mul", lib),
    ]).unwrap_err();
    assert_eq!(err.kind, UnknownName);
    assert_eq!(err.file, "n.mul");
    assert_eq!(err.span, span(lib, "unknown"));
}

macro_rules! reject {
    ($($case:ident: $kind:ident => $source:literal;)+) => {$(
        #[test]
        fn $case() {
            let err = resolve("main.mul", $source, &[]).unwrap_err();
            assert_eq!(err.kind, $kind, "{err}");
            assert_eq!(err.file, "main.mul");
            assert!(!err.span.is_empty() && $source.get(err.span).is_some());
        }
    )+};
}

reject! {
    ambiguous_literal: AmbiguousOverload => "fn f(uint x){}fn f(sint x){}f(1);";
    unmatched_signature: NoMatchingOverload => "fn f(uint x){}fn f(sint x){}f(false);";
    ambiguous_array_shape: AmbiguousOverload => "fn f(uint[] a){}fn f(uint[1] a){}f([1]);";
    unresolved_dead_branch: UnknownName => "if(false){halt unknown;}halt;";
    unresolved_short_circuit: UnknownName => "halt true || unknown;";
    invalid_field: UnknownField => "struct S {uint x;} S s=S(1);halt s.y;";
    escaped_branch_binding: UnknownName => "if(true){uint x=1;}halt x;";
    invalid_mutation_root: TypeMismatch => "struct R {uint[] xs;} pop(R([1]).xs);";
    nominal_mismatch: TypeMismatch => "struct A {uint x;}struct B {uint x;}A a=B(1);";
    impossible_cycle: RecursiveType => "struct A {B b;}struct B {A[1] a;}";
    nonfinite_abi: InvalidAbiType => "struct A {A[] xs;}halt (A).encode(A(A[]()));";
    invalid_decode_destination: TypeMismatch => "bool ok=(uint8).decode(0x);";
    invalid_control_transfer: InvalidControlFlow => "fn f(){break;}while{f();break;}";
    missing_return_path: MissingReturn => "fn f(bool ok)->uint{if(ok){return 1;}}";
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn contextual_hex_literals_survive_failed_overload_probes(raw in any::<[u8;20]>(), reverse in any::<bool>()) {
        let good = "fn f(bytes x,bool ok)->bytes{return x;}";
        let other = "fn f(address x,uint n)->address{return x;}";
        let defs = if reverse { format!("{other}{good}") } else { format!("{good}{other}") };
        let hex = literal(&raw);
        let source = format!("{defs} halt f({hex},true);");
        let a = checked(&source, &[]);
        typed(&a, &source, &hex, Ty::Bytes);
        constant(&a, &source, &hex, &raw);
    }

    #[test]
    fn generated_constant_subtrees_keep_precise_byte_locations(
        x in any::<u32>(), y in any::<u32>(), prefix in 0usize..32
    ) {
        let expr = format!("{x}*{y}");
        let source = format!("// {}\nhalt callvalue()+{expr};", "λ".repeat(prefix));
        let a = checked(&source, &[]);
        typed(&a, &source, &expr, Ty::Uint);
        constant(&a, &source, &expr, &word(u128::from(x)*u128::from(y)));
    }

    #[test]
    fn identical_local_names_do_not_unify_unrelated_imports(id in 1u16..5000, reverse in any::<bool>()) {
        let decl = "export struct R {uint x;}";
        let (a,b) = if reverse { ("b","a") } else { ("a","b") };
        let source = format!("import a from 'a.mul';import b from 'b.mul';{a}.R x={b}.R({id});");
        let err = resolve("main.mul", &source, &[("a.mul",decl),("b.mul",decl)]).unwrap_err();
        prop_assert_eq!(err.kind, TypeMismatch);
    }
}
