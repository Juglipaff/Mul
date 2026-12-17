use super::*;
use revm::primitives::hex;
use serde_json::json;

const ABI: &str = r#"[
    {"type":"function","name":"read","stateMutability":"view","inputs":[],"outputs":[{"type":"uint256"}]},
    {"type":"function","name":"send","stateMutability":"nonpayable","inputs":[{"type":"uint256"}],"outputs":[]},
    {"type":"constructor","stateMutability":"nonpayable","inputs":[{"type":"uint256"}]},
    {"type":"error","name":"Denied","inputs":[{"type":"uint256"}]}
]"#;
const MODULE: &str = "export struct Box {uint n;} export fn identity(uint n)->uint{return n;}";

fn standalone(declarations: &str, expression: &str, files: &[(&str, &str)]) {
    let statement = format!("{expression};");
    let source = format!("{declarations}\n{statement}\nhalt 42;");
    assert_eq!(execute(&linked(&source, files), 0), Returned(word(42)), "{source}");
}

macro_rules! allowed {
    ($($name:ident => ($prefix:expr, $expression:expr)),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                standalone($prefix, $expression, &[]);
            }
        )+
    };
}

allowed! {
    struct_construction => ("struct Point {uint x;}", "Point(7)"),
    nested_construction => ("struct A {uint x;} struct B {A a;}", "B(A(1))"),
    anonymous_encode => ("", "(uint256,bytes).encode(1,'memo')"),
    empty_encode => ("", "().encode()"),
    anonymous_decode => ("", "(uint256).decode(bytes(callvalue()))"),
    discarded_empty_array => ("", "uint[]()"),
    discarded_tuple_decode => ("", "(bool,uint256).decode((bool,uint256).encode(true,7))"),
    identifier => ("uint n=callvalue();", "n"),
    array_literal => ("", "[1,2]"),
    unary => ("", "!false"),
    literal_expression => ("", "42"),
    arithmetic_expression => ("", "callvalue()+1"),
    scalar_cast => ("", "uint(true)"),
    field_read => ("struct Point {uint x;} Point p=Point(1);", "p.x"),
    array_lookup => ("uint[] a=[1,2];", "a[0]"),
    parenthesized_constructor => ("struct Point {uint x;}", "(Point(1))"),
}

#[test]
fn qualified_constructor_result_can_be_discarded() {
    standalone("import m from 'lib.mul';", "m.Box(1)", &[("lib.mul", MODULE)]);
}

macro_rules! allowed_abi {
    ($($name:ident => $expression:literal),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                standalone("import api from 'api.json';", $expression, &[("api.json", ABI)]);
            }
        )+
    };
}

allowed_abi! {
    abi_function_encode => "api.send(uint256).encode(3)",
    abi_function_decode => "api.read().decode(bytes(callvalue()))",
    abi_void_decode => "api.send(uint256).decode(0x)",
    abi_error_encode => "api.Denied(uint256).encode(4)",
    abi_error_decode => "api.Denied(uint256).decode(api.Denied(uint256).encode(4))",
    abi_constructor_encode => "api.constructor(uint256).encode(1)",
    selector_property => "api.read().selector",
}

#[test]
fn discarded_expressions_still_require_valid_names_and_types() {
    for body in ["halt;missing;", "if(false){missing;}", "fn unused(){missing;}", "while{break;missing;}"] {
        let err = resolve("main.mul", body, &[]).unwrap_err();
        assert_eq!(err.kind, ErrorKind::UnknownName);
        assert_eq!(&body[err.span], "missing");
    }
    for body in ["1+true;", "true && 1;", "struct P {uint n;} P(false);"] {
        assert_eq!(resolve("main.mul", body, &[]).unwrap_err().kind, ErrorKind::TypeMismatch);
    }
}

#[test]
fn discarded_expressions_preserve_failures_and_short_circuiting() {
    for body in [
        "struct Point {uint x;} fn stop()->uint{revert;} Point(stop());",
        "(bool).decode(0x01);", "(bool,uint256).decode(0x);",
        "1/callvalue();", "uint[] a=[1];a[1];", "true && (bool).decode(0x);",
    ] {
        expect(&format!("{body}halt 7;"), 0, Reverted(vec![]));
    }
    expect("false && (bool).decode(0x);true || (bool).decode(0x);halt 7;", 0, Returned(word(7)));
}

#[test]
fn imported_body_reports_dependency_and_preserves_output() {
    let source = "import m from 'lib/box.mul';halt m.read();";
    let module = "struct Box {uint n;}\nexport fn read()->uint{\n    Box(missing);\n    return 3;\n}";
    let dir = project(source, &[("lib/box.mul", module)]);
    let message = cli_error(&dir, true);
    location(&message, "lib/box.mul", module, "missing");
    assert!(message.contains("UnknownName"), "{message}");
}

#[test]
fn discarded_abi_expression_checks_argument_type() {
    let source = "import api from 'api.json';\n  api.read().decode(true);\nhalt;";
    let message = cli_error(&project(source, &[("api.json", ABI)]), false);
    location(&message, "main.mul", source, "true");
    assert!(message.contains("TypeMismatch"), "{message}");
}

#[test]
fn ordinary_functions_can_discard_void_scalar_struct_and_tuple_results() {
    let code = linked("import m from 'lib.mul';
        fn noop(){} fn pair()->(uint x,bool y){return (1,true);}
        fn boxIt(uint n)->m.Box{return m.Box(n);}
        noop();m.identity(4);boxIt(5);pair();halt boxIt(9).n;", &[("lib.mul", MODULE)]);
    assert_eq!(execute(&code, 0), Returned(word(9)));
}

#[test]
fn constructors_and_abi_calls_remain_legal_in_value_positions() {
    let code = linked("import api from 'api.json';import m from 'lib.mul';
        fn take(m.Box b)->uint{return b.n;}
        bytes encoded=api.Denied(uint256).encode(take(m.Box(callvalue())));
        uint n=api.Denied(uint256).decode(encoded);
        bytes raw=(uint256).encode(n);
        halt api.read().decode(raw);", &[("api.json", ABI), ("lib.mul", MODULE)]);
    assert_eq!(execute(&code, 23), Returned(word(23)));
}

#[test]
fn discarded_builtins_keep_array_mutation_and_runtime_checks() {
    expect("uint[] a=uint[]();push(a,1);push(a,2);pop(a);len(a);keccak('x');halt a[0];",
        0, Returned(word(1)));
    expect("uint[] a=uint[]();pop(a);halt 1;", 0, Reverted(vec![]));
    expect("slice('abc',callvalue(),1);halt 1;", 3, Reverted(vec![]));
}

#[test]
fn external_and_deployment_tuple_results_may_be_discarded() {
    checked("call(self(),0,0x);create(0,0x);create2(bytes(uint(1)),0,0x);halt;", &[]);
    expect(&format!("call({},0,'handled');halt 1;", literal(&runtime::FAIL)), 0, Returned(word(1)));
}

#[test]
fn discarded_function_call_must_still_evaluate_fallible_arguments() {
    for body in ["consume((uint8).decode(bytes(callvalue())));", "consume(1/(callvalue()-256));"] {
        let source = format!("fn consume(uint n)->uint{{return 1;}}{body}halt 9;");
        expect(&source, 256, Reverted(vec![]));
    }
}

fn ordered_calls(values: &[u8], abort: bool) {
    let counter = literal(&runtime::COUNTER);
    let mut source = format!("fn record(uint n)->uint{{
        (bool ok,bytes reply)=call({counter},n,bytes(n));if(!ok){{revert;}}return uint(reply);
    }} fn discard(uint a,uint b)->bool{{return a==b;}}");
    let mut calls = Vec::new();
    let mut total = 0u64;
    for &value in values {
        let first = value / 2;
        let second = value - first;
        source.push_str(&format!("discard(record({first}),record({second}));"));
        total += u64::from(value);
        for n in [first, second] {
            calls.push(json!([hex::encode(runtime::COUNTER), n, hex::encode(word(n.into()))]));
        }
    }
    source.push_str(if abort { "revert;" } else { "halt;" });
    let expected = runtime::model(&json!({
        "value": total, "payload": "", "calls": calls, "revert": abort
    }));
    assert_eq!(runtime::observe(&compile(&source), total).0, expected, "{source}");
}

#[test]
fn discarded_calls_preserve_argument_order_and_rollback() {
    ordered_calls(&[3, 0, 9], false);
    ordered_calls(&[5, 7], true);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 32, failure_persistence: None, ..Default::default() })]

    #[test]
    fn discarded_expressions_in_nested_statement_contexts(
        n in any::<u64>(), depth in 0usize..5, kind in 0u8..6,
    ) {
        let statement = match kind {
            0 => format!("Point({n});"),
            1 => format!("(uint256).encode({n});"),
            2 => format!("{n};"),
            3 => format!("callvalue()+{n};"),
            4 => format!("Point({n}).x;"),
            _ => format!("(uint256).decode(bytes(uint({n})));"),
        };
        let source = format!("struct Point {{uint x;}} {}{statement}{}", "if(true){".repeat(depth), "}".repeat(depth));
        expect(&format!("{source}halt 7;"), 0, Returned(word(7)));
    }

    #[test]
    fn discarded_validation_checks_input_range(n in 0u128..512) {
        let expected = if n <= 255 { Returned(word(7)) } else { Reverted(vec![]) };
        expect("(uint8).decode(bytes(callvalue()));halt 7;", n, expected);
    }

    #[test]
    fn discarded_index_checks_bounds(n in 0u128..6) {
        let expected = if n < 3 { Returned(word(7)) } else { Reverted(vec![]) };
        expect("uint[] a=[1,2,3];a[callvalue()];halt 7;", n, expected);
    }

    #[test]
    fn discarded_results_preserve_all_observable_calls(values in prop::collection::vec(any::<u8>(), 1..6), abort in any::<bool>()) {
        ordered_calls(&values, abort);
    }

    #[test]
    fn checked_builtin_runs_even_if_its_result_is_unused(start in 0u128..10, len in 0u128..10) {
        let source = format!("slice('abcdef',callvalue(),{len});halt 7;");
        let expected = if start + len <= 6 { Returned(word(7)) } else { Reverted(vec![]) };
        expect(&source, start, expected);
    }
}
