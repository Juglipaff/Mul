mod common;
#[path = "common/analysis.rs"]
mod support;

mod runtime {
    include!("common/runtime.rs");
    include!("common/observe.rs");
}

use common::Workspace;
use mulc::sema::ErrorKind;
use proptest::prelude::*;
use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};
use std::fs;
use support::{checked, literal, resolve, word};

fn compile(source: &str) -> Vec<u8> {
    mulc::compile(source).unwrap_or_else(|e| panic!("rejected {source:?}: {e:#}"))
}

fn expect(source: &str, input: u128, expected: Outcome) {
    assert_eq!(execute(&compile(source), input), expected, "{source}, input={input}");
}

fn linked(source: &str, files: &[(&str, &str)]) -> Vec<u8> {
    mulc::codegen::generate_typed(&checked(source, files))
        .unwrap_or_else(|e| panic!("emission failed for {source:?}: {e:#}"))
}

fn project(source: &str, imports: &[(&str, &str)]) -> Workspace {
    let dir = Workspace::new();
    fs::write(dir.0.join("main.mul"), source).unwrap();
    for (name, contents) in imports {
        let path = dir.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    dir
}

fn cli_error(dir: &Workspace, restricted: bool) -> String {
    let mut messages = Vec::new();
    for name in ["new.bin", "old.bin"] {
        let path = dir.0.join(name);
        if name == "old.bin" {
            fs::write(&path, b"previous").unwrap();
        }
        let mut args = vec!["main.mul", name];
        if restricted {
            args.extend(["--import-root", "."]);
        }
        let result = dir.run(&args);
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(result.stdout.is_empty() && !result.stderr.is_empty(), "{result:?}");
        if name == "old.bin" {
            assert_eq!(fs::read(path).unwrap(), b"previous");
        } else {
            assert!(!path.exists(), "published a failed compilation");
        }
        messages.push(String::from_utf8(result.stderr).unwrap());
    }
    assert_eq!(messages[0], messages[1], "source diagnostic depends on destination");
    messages.remove(0)
}

fn location(message: &str, file: &str, source: &str, target: &str) {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let start = source.find(target).expect("fixture contains target");
    let before = &source[..start];
    let line = before.matches('\n').count() + 1;
    let prefix = before.rsplit('\n').next().unwrap();
    let column = prefix.chars().count() + 1;
    let header = format!("{file}:{line}:{column}:");
    let text = source.lines().nth(line - 1).unwrap();
    let lines: Vec<_> = message.lines().collect();
    let pos = lines.iter().position(|s| s.contains(&header))
        .unwrap_or_else(|| panic!("expected {header} in {message}"));
    let context = lines.get(pos + 1).expect("missing source line");
    let margin = context.strip_suffix(text)
        .unwrap_or_else(|| panic!("expected source line {text:?} in {message}"));
    let marker = lines.get(pos + 2).expect("missing caret");
    let indent = marker.split_once('^').unwrap_or_else(|| panic!("missing caret in {message}")).0;
    assert_eq!(indent.chars().count(), margin.chars().count() + column - 1, "{message}");
    assert!(indent.chars().all(char::is_whitespace), "{message}");
}

mod inference {
    use super::*;
    use num_bigint::BigInt;

    const OPS: [(&str, &str); 6] = [
        ("<", ">"), ("<=", ">="), ("==", "=="), ("!=", "!="), (">=", "<="), (">", "<"),
    ];

    fn compare(a: &BigInt, op: &str, b: &BigInt) -> bool {
        match op {
            "<" => a < b,
            "<=" => a <= b,
            "==" => a == b,
            "!=" => a != b,
            ">=" => a >= b,
            ">" => a > b,
            _ => unreachable!(),
        }
    }

    fn boolean(value: bool) -> Outcome {
        Returned(vec![u8::from(value)])
    }

    fn signed_case(data: &[u8], threshold: &BigInt, index: usize) {
        let x = BigInt::from_signed_bytes_be(data);
        let mut raw = vec![if data[0] >= 128 { 255 } else { 0 }; 32 - data.len()];
        raw.extend_from_slice(data);
        let decode = format!("(int{}).decode({})", data.len() * 8, literal(&raw));
        let (op, reversed) = OPS[index];
        let result = compare(&x, op, threshold);
        for source in [
            format!("sint n={decode};sint cutoff={threshold};halt n{op}cutoff;"),
            format!("bool b={decode}{op}{threshold};halt b;"),
            format!("bool b={threshold}{reversed}{decode};halt b;"),
        ] {
            expect(&source, 0, boolean(result));
        }
    }

    #[test]
    fn signed_decoder_right_of_zero_in_condition() {
        let code = compile("bytes raw=bytes(callvalue());if(0<(int256).decode(raw)){halt true;}halt false;");
        for n in [0, 1, 127, u128::MAX] {
            assert_eq!(execute(&code, n), boolean(n > 0));
        }
    }

    #[test]
    fn signed_operands_agree_for_all_comparisons() {
        for i in 0..OPS.len() {
            for x in [i8::MIN, -1, 0, 1, i8::MAX] {
                signed_case(&x.to_be_bytes(), &BigInt::from(0), i);
            }
        }
    }

    #[test]
    fn canonical_negative_and_positive_extrema_at_every_abi_width() {
        for width in 1..=32 {
            let mut minimum = vec![0; width];
            minimum[0] = 128;
            let mut maximum = vec![255; width];
            maximum[0] = 127;
            signed_case(&minimum, &BigInt::from(0), 0);
            signed_case(&maximum, &BigInt::from_signed_bytes_be(&maximum), 2);
        }
    }

    #[test]
    fn signed_minimum_literal_and_explicit_signed_cast_are_valid_controls() {
        let min = -(BigInt::from(1) << 255usize);
        let raw = literal(&min.to_signed_bytes_be());
        expect(&format!("halt {min}==(int256).decode({raw});"), 0, boolean(true));
        expect("halt sint(0)<(int256).decode(bytes(callvalue()));", 1, boolean(true));
    }

    #[test]
    fn signed_inference_survives_parentheses_negation_and_short_circuit() {
        let code = compile("bytes raw=bytes(callvalue());bool b=!(1>=(int64).decode(raw));halt b && true;");
        for n in [0, 1, 2, 5] {
            assert_eq!(execute(&code, n), boolean(n > 1));
        }
    }

    #[test]
    fn signed_decode_as_arithmetic_operand_preserves_operand_order() {
        expect("halt 2-(int256).decode(bytes(callvalue()));", 3, Returned(vec![255; 32]));
        expect("halt (int256).decode(bytes(callvalue()))-2;", 3, Returned(word(1)));
    }

    #[test]
    fn imported_signed_output_in_function_argument() {
        let abi = r#"[{"type":"function","name":"read","stateMutability":"view",
        "inputs":[],"outputs":[{"type":"int16"}]}]"#;
        let code = linked("import api from 'feed.json';fn invert(bool b)->bool{return !b;}
        halt invert(7<api.read().decode(bytes(callvalue())));", &[("feed.json", abi)]);
        for n in [0, 7, 8, 32767] {
            assert_eq!(execute(&code, n), boolean(n <= 7));
        }
        assert_eq!(execute(&code, 32768), Reverted(vec![]));
    }

    #[test]
    fn twenty_byte_literal_takes_bytes_context_in_either_order() {
        let data = [0x91; 20];
        let encoded = ethabi::encode(&[ethabi::Token::FixedBytes(data.to_vec())]);
        let x = literal(&data);
        let decode = format!("(bytes20).decode({})", literal(&encoded));
        for expr in [format!("{x}=={decode}"), format!("{decode}=={x}")] {
            expect(&format!("halt {expr};"), 0, boolean(true));
        }
    }

    #[test]
    fn a_typed_operand_cannot_be_reinterpreted_by_a_decoder() {
        for pair in [
            ("uint(1)", "(int256).decode(bytes(callvalue()))"),
            ("sint(1)", "(uint256).decode(bytes(callvalue()))"),
            ("true", "(int8).decode(bytes(callvalue()))"),
            ("caller()", "(bytes20).decode(bytes(callvalue()))"),
        ] {
            for (a, b) in [pair, (pair.1, pair.0)] {
                let source = format!("halt {a}=={b};");
                let error = resolve("main.mul", &source, &[]).unwrap_err();
                assert_eq!(error.kind, ErrorKind::TypeMismatch, "{source}");
            }
        }
    }

    #[test]
    fn positive_magnitude_outside_sint_range_is_rejected_in_either_order() {
        let too_large = BigInt::from(1) << 255usize;
        let rhs = "(int256).decode(bytes(callvalue()))";
        for expr in [format!("{too_large}=={rhs}"), format!("{rhs}=={too_large}")] {
            let source = format!("halt {expr};");
            assert!(resolve("main.mul", &source, &[]).is_err(), "{source}");
        }
    }

    #[test]
    fn skipped_decode_never_reverts_but_evaluated_invalid_words_do() {
        for raw in ["0x".to_owned(), literal(&[0; 31]), literal(&[0; 33]), literal(&word(128))] {
            let source = format!("halt callvalue()==0 || 0<(int8).decode({raw});");
            let code = compile(&source);
            assert_eq!(execute(&code, 0), boolean(true));
            assert_eq!(execute(&code, 1), Reverted(vec![]));
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..Default::default() })]

        #[test]
        fn signed_relations_match_big_integer_order(
            value in prop::collection::vec(any::<u8>(), 1..=32),
            cutoff in any::<u128>(),
            op in 0usize..6,
        ) {
            signed_case(&value, &BigInt::from(cutoff), op);
        }

        #[test]
        fn unsigned_runtime_control_remains_symmetric(n in any::<u128>(), k in any::<u128>(), i in 0usize..6) {
            let (op, reverse) = OPS[i];
            let expected = compare(&n.into(), op, &k.into());
            let decode = "(uint256).decode(bytes(callvalue()))";
            for expr in [format!("{decode}{op}{k}"), format!("{k}{reverse}{decode}")] {
                expect(&format!("halt {expr};"), n, boolean(expected));
            }
        }

        #[test]
        fn dirty_signed_extension_reverts_in_both_orders(
            width in 1usize..32, low in any::<u8>(), i in 0usize..6,
        ) {
            let mut raw = [0u8; 32];
            raw[31] = low;
            raw[0] = 1;
            let decoder = format!("(int{}).decode({})", width * 8, literal(&raw));
            let (op, reverse) = OPS[i];
            for expr in [format!("{decoder}{op}0"), format!("0{reverse}{decoder}")] {
                expect(&format!("halt {expr};"), 0, Reverted(vec![]));
            }
        }
    }
}

mod statements {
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
}

mod diagnostics {
    use super::*;
    use mulc::codegen::generate_typed;

    const FIRST_OVERFLOW: u32 = 134_217_728;

    fn expression(count: u32) -> String {
        format!("(uint256[{count}]).decode(bytes(callvalue()))")
    }

    fn source(count: u32, prefix: &str) -> String {
        format!("{prefix}uint[{count}] items = {}; halt items[0];", expression(count))
    }

    fn stage(message: &str) {
        let text = message.to_lowercase();
        assert!(["codegen", "code generation", "bytecode", "emission", "emit"]
            .iter().any(|term| text.contains(term)), "missing stage in {message}");
    }

    fn cause(message: &str) {
        let text = message.to_lowercase();
        assert!(text.contains("abi"), "missing ABI context in {message}");
        assert!(["too large", "overflow", "exceeds", "limit", "too big"]
            .iter().any(|term| text.contains(term)), "missing size reason in {message}");
    }

    fn emission_failure(entry: &str, imports: &[(&str, &str)]) -> String {
        let analysis = checked(entry.strip_prefix('\u{feff}').unwrap_or(entry), imports);
        let failure = generate_typed(&analysis).expect_err("unrepresentable ABI layout emitted");
        let reason = failure.root_cause().to_string();
        cause(&reason);
        reason
    }

    fn reported(message: &str, file: &str, text: &str, target: &str) {
        cause(message);
        location(message, file, text, target);
        stage(message);
    }

    fn cli_case(entry: &str, imports: &[(&str, &str)], file: &str, text: &str, target: &str, restricted: bool) {
        let reason = emission_failure(entry, imports);
        let dir = project(entry, imports);
        let message = cli_error(&dir, restricted);
        assert!(message.contains(&reason), "{message}");
        reported(&message, file, text, target);
    }

    #[test]
    fn diagnostic_points_to_failing_expression_after_valid_code() {
        let entry = source(FIRST_OVERFLOW, "uint earlier=callvalue();\n\n");
        cli_case(&entry, &[], "main.mul", &entry, &expression(FIRST_OVERFLOW), false);
    }

    #[test]
    fn same_line_preceding_decode_is_not_the_error_site() {
        let entry = source(FIRST_OVERFLOW, "uint small=(uint256).decode(bytes(callvalue())); ");
        cli_case(&entry, &[], "main.mul", &entry, &expression(FIRST_OVERFLOW), true);
    }

    #[test]
    fn unicode_bom_tabs_and_crlf_preserve_character_coordinates() {
        let entry = source(FIRST_OVERFLOW, "\u{feff}// 🦀\r\n\r\n\t/* λ 漢字 */ ");
        cli_case(&entry, &[], "main.mul", &entry, &expression(FIRST_OVERFLOW), false);
    }

    #[test]
    fn multiline_call_marks_start_of_abi_receiver() {
        let entry = "uint[134217728] items =\n    (uint256[134217728]).decode(\n        bytes(callvalue())\n    );\nhalt items[0];";
        cli_case(entry, &[], "main.mul", entry, "(uint256[134217728])", true);
    }

    #[test]
    fn nested_array_dimension_product_has_source_context() {
        let target = "(uint256[65536][2048]).decode(bytes(callvalue()))";
        let entry = format!("uint[65536][2048] rows={target};\nhalt rows[0][0];");
        cli_case(&entry, &[], "main.mul", &entry, target, false);
    }

    #[test]
    fn tuple_head_sum_overflow_points_to_decode() {
        let target = "(uint256[67108864],uint256[67108864]).decode(bytes(callvalue()))";
        let entry = format!("(uint[67108864] a,uint[67108864] b)={target};halt a[0]+b[0];");
        cli_case(&entry, &[], "main.mul", &entry, target, false);
    }

    fn module(count: u32, prefix: &str) -> String {
        format!("export fn unpack()->uint{{\n{prefix}uint[{count}] values={};\nreturn values[0];\n}}", expression(count))
    }

    #[test]
    fn imported_function_points_to_definition_instead_of_caller() {
        let entry = "import data from 'lib/data.mul';\nhalt data.unpack();";
        let text = module(FIRST_OVERFLOW, "    ");
        let file = "lib/data.mul";
        cli_case(entry, &[(file, &text)], file, &text, &expression(FIRST_OVERFLOW), false);
    }

    #[test]
    fn normalized_transitive_import_keeps_original_file_and_line() {
        let entry = "import outer from 'api/wrapper.mul';halt outer.run();";
        let wrapper = "import data from '../lib/data.mul'; export fn run()->uint{return data.unpack();}";
        let text = module(FIRST_OVERFLOW, "// helper\r\n    /* Δ */ ");
        let file = "lib/data.mul";
        cli_case(entry, &[("api/wrapper.mul", wrapper), (file, &text)], file, &text, &expression(FIRST_OVERFLOW), true);
    }

    #[test]
    fn repeated_basename_and_matching_local_offsets_do_not_confuse_modules() {
        let entry = "import a from 'left/read.mul';import b from 'right/read.mul';halt a.unpack()+b.unpack();";
        let good = "export fn unpack()->uint{\n    uint n=callvalue();\nreturn n;\n}";
        let bad = module(FIRST_OVERFLOW, "    ");
        let file = "right/read.mul";
        cli_case(entry, &[("left/read.mul", good), (file, &bad)], file, &bad, &expression(FIRST_OVERFLOW), true);
    }

    #[test]
    fn in_memory_compilation_includes_stage_line_caret_and_abi_cause() {
        let entry = source(FIRST_OVERFLOW, "// first line\n    ");
        let reason = emission_failure(&entry, &[]);
        let failure = mulc::compile(&entry).unwrap_err();
        assert_eq!(failure.root_cause().to_string(), reason);
        let message = format!("{failure:#}");
        assert_eq!(format!("{:#}", mulc::compile(&entry).unwrap_err()), message);
        reported(&message, "main.mul", &entry, &expression(FIRST_OVERFLOW));
    }

    #[test]
    fn file_api_preserves_destination_and_renders_dependency_context() {
        let entry = "import inner from 'code/helper.mul';halt inner.unpack();";
        let text = module(FIRST_OVERFLOW, "  ");
        let file = "code/helper.mul";
        let files = [(file, text.as_str())];
        let reason = emission_failure(entry, &files);
        let dir = project(entry, &files);
        let input = dir.0.join("main.mul");
        let output = dir.0.join("previous.bin");
        fs::write(&output, b"known good").unwrap();
        let err = mulc::compile_to_file(&input, &output).unwrap_err();
        assert_eq!(fs::read(output).unwrap(), b"known good");
        assert_eq!(err.root_cause().to_string(), reason);
        reported(&format!("{err:#}"), file, &text, &expression(FIRST_OVERFLOW));
    }

    #[test]
    fn direct_typed_emission_reports_origin_without_filesystem_access() {
        let entry = "import lib from 'virtual/items.mul';halt lib.unpack();";
        let text = module(FIRST_OVERFLOW, "   ");
        let analysis = checked(entry, &[("virtual/items.mul", &text)]);
        let first = format!("{:#}", generate_typed(&analysis).unwrap_err());
        let second = format!("{:#}", generate_typed(&analysis).unwrap_err());
        assert_eq!(first, second);
        reported(&first, "virtual/items.mul", &text, &expression(FIRST_OVERFLOW));
    }

    #[test]
    fn missing_entry_analysis_identifies_stage_without_inventing_source() {
        let error = generate_typed(&mulc::sema::Analysis::default()).unwrap_err();
        let message = format!("{error:#}");
        assert!(message.to_lowercase().contains("analy"), "{message}");
        assert!(!message.contains(".mul:") && !message.contains('^'), "{message}");
        stage(&message);
    }

    #[test]
    fn emission_failure_does_not_publish_or_leave_staging_files() {
        let entry = source(FIRST_OVERFLOW, "");
        emission_failure(&entry, &[]);
        let dir = project(&entry, &[]);
        let message = cli_error(&dir, true);
        cause(&message);
        let mut files: Vec<_> = fs::read_dir(&dir.0).unwrap()
            .map(|path| path.unwrap().file_name().into_string().unwrap()).collect();
        files.sort();
        assert_eq!(files, ["main.mul", "old.bin"]);
    }

    #[test]
    fn earlier_semantic_error_keeps_its_own_diagnostic() {
        let entry = source(FIRST_OVERFLOW, "uint x=missing;\n");
        let message = cli_error(&project(&entry, &[]), false);
        location(&message, "main.mul", &entry, "missing");
        assert!(message.contains("UnknownName") && !message.contains("ABI array"), "{message}");
    }

    #[test]
    fn small_layout_still_compiles_and_executes() {
        let entry = source(1, "/* λ */ ");
        expect(&entry, 42, Returned(word(42)));
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 16, max_shrink_iters: 12, failure_persistence: None, ..Default::default()
        })]

        #[test]
        fn generated_line_endings_and_indentation_keep_the_same_origin(
            count in FIRST_OVERFLOW..=FIRST_OVERFLOW+4096,
            blank in 0usize..6, spaces in 0usize..10, crlf in any::<bool>(),
            marker in prop::sample::select(vec!["ascii", "é", "λ🦀", "漢字"]),
            restricted in any::<bool>(),
        ) {
            let newline = if crlf { "\r\n" } else { "\n" };
            let prefix = format!("{}{}/* {marker} */ ", newline.repeat(blank), " ".repeat(spaces));
            let entry = source(count, &prefix);
            cli_case(&entry, &[], "main.mul", &entry, &expression(count), restricted);
        }

        #[test]
        fn generated_module_names_and_aliases_keep_definition_location(
            id in 0u16..1000, alias in 0u16..1000, count in FIRST_OVERFLOW..=FIRST_OVERFLOW+1024,
            lines in 0usize..5,
        ) {
            let file = format!("lib{alias}/items{id}.mul");
            let entry = format!("import m{alias} from '{file}';halt m{alias}.unpack();");
            let text = module(count, &"\n".repeat(lines));
            cli_case(&entry, &[(&file, &text)], &file, &text, &expression(count), true);
        }
    }
}

mod reference_examples {
    use super::*;
    use sha3::{Digest, Keccak256};

    fn framed(bytes: &[u8]) -> Vec<u8> {
        [(bytes.len() as u32).to_le_bytes().as_slice(), bytes].concat()
    }

    fn digest_case(data: &[u8], raw: bool, reject: bool) {
        let digest = Keccak256::digest(data).to_vec();
        let payload = if raw { digest } else { framed(&digest) };
        let outcome = if reject { Reverted(payload) } else { Returned(payload) };
        let exit = if reject { "revert" } else { "halt" };
        let expr = if raw { "uint(keccak(x))" } else { "keccak(x)" };
        let value = literal(data);
        let constant = format!("bytes x={value}; {exit} {expr};");
        assert_eq!(execute(&compile(&constant), 0), outcome);
        let dynamic = compile(&format!(
            "bytes pool={value}; bytes x=slice(pool,0,callvalue()); {exit} {expr};"
        ));
        assert_eq!(execute(&dynamic, data.len() as u128), outcome);
        assert_eq!(execute(&dynamic, data.len() as u128 + 1), Reverted(vec![]));
    }

    #[test]
    fn keccak_framing_is_independent_of_evaluation_time_and_exit_kind() {
        for (n, raw, reject) in [(0,false,false), (20,true,false), (32,false,true), (136,true,true)] {
            digest_case(&vec![0x42; n], raw, reject);
        }
    }

    #[test]
    fn casts_take_one_operand_and_do_not_convert_composites_or_narrow_integers_to_addresses() {
        for ty in ["uint", "sint", "bool", "address", "bytes"] {
            for args in ["", "1,2", "[1,2]", "uint[]()"] {
                let source = format!("halt {ty}({args});");
                assert!(mulc::compile(&source).is_err(), "{source}");
            }
        }
        for source in ["halt address(callvalue());", "halt uint256(true);", "halt uint[2]();",
                       "halt uint[][1]();", "halt uint[](1);", "halt uint[]([]);"] {
            assert!(mulc::compile(source).is_err(), "{source}");
        }
    }

    #[test]
    fn imported_records_support_dynamic_outer_arrays_and_fixed_inner_dimensions() {
        let imports = [("types.mul", "export struct Row {uint n;}")];
        let code = linked("import t from 'types.mul'; halt len(t.Row[3][]());", &imports);
        assert_eq!(execute(&code, 0), Returned(word(0)));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn literal_and_checked_runtime_hashes_share_one_payload_contract(
            data in prop::collection::vec(any::<u8>(), 0..280), raw in any::<bool>(), reject in any::<bool>(),
        ) {
            digest_case(&data, raw, reject);
        }

        #[test]
        fn scalar_casts_compose_with_calls_and_preserve_widths(
            n in any::<u128>(), address in any::<[u8; 20]>(),
        ) {
            expect("halt uint(sint(callvalue()));", n, Returned(word(n)));
            expect("halt bytes(bool(callvalue()));", n, Returned(framed(&[u8::from(n != 0)])));
            let source = format!("bytes x={}; halt bytes(address(x));", literal(&address));
            expect(&source, n, Returned(framed(&address)));
        }

        #[test]
        fn last_dimension_decides_empty_construction(
            base in prop::sample::select(vec!["uint","sint","bool","address","bytes","Row"]),
            inner in prop::collection::vec(0u8..5, 0..5), size in 1u8..9,
        ) {
            let mut ty = base.to_owned();
            for n in inner {
                ty.push_str(&if n == 0 { "[]".into() } else { format!("[{n}]") });
            }
            let source = |suffix: &str| format!(
                "struct Row {{ uint n; }} {ty}{suffix} xs={ty}{suffix}(); halt len(xs);"
            );
            expect(&source("[]"), 0, Returned(word(0)));
            prop_assert!(mulc::compile(&source(&format!("[{}]", size))).is_err(), "fixed outer dimension");
        }

        #[test]
        fn runtime_byte_casts_check_exact_operand_size(
            target in prop::sample::select(vec![("bool",1usize),("address",20),("uint",32),("sint",32)]),
            offset in -1i32..=1,
        ) {
            let (ty, width) = target;
            let size = (width as i32 + offset) as usize;
            let bytes = vec![1; 33];
            let source = format!("halt bytes({ty}(slice({},0,callvalue())));", literal(&bytes));
            let expected = if offset == 0 { Returned(framed(&bytes[..width])) } else { Reverted(vec![]) };
            expect(&source, size as u128, expected);
        }
    }
}

mod compiler_limits {
    use super::*;
    use mulc::{lexer::lex, parser::parse, sema::SemanticError};

    fn boundary(f: impl FnOnce() + Send + 'static) {
        std::thread::Builder::new().stack_size(32 << 20).spawn(f).unwrap().join().unwrap();
    }

    fn syntax(source: &str, valid: bool) {
        let tokens = lex(source).unwrap();
        match parse(&tokens, source.len()) {
            Ok(_) => assert!(valid, "accepted {source}"),
            Err(error) => {
                assert!(!valid, "{source}: {error}");
                assert!(error.expected.contains("nesting"), "{error}");
                assert!(error.span.start <= error.span.end && error.span.end <= source.len());
            }
        }
    }

    fn parser_depth(n: usize) {
        syntax(&format!("halt 1{};", "+1".repeat(n)), n <= 64);
        syntax(&format!("halt x{};", ".field".repeat(n)), n <= 64);
        syntax(&format!("fn f(uint{} x){{}}", "[]".repeat(n)), n <= 64);
        syntax(&format!("{}halt;{}", "{".repeat(n), "}".repeat(n)), n < 64);
        syntax(&format!("halt {}1{};", "(".repeat(n), ")".repeat(n)), n + 2 <= 64);
    }

    #[test]
    fn syntax_depth_counts_active_contexts_and_tree_height_separately() {
        boundary(|| {
            for n in 61..=65 { parser_depth(n); }
            syntax(&"halt 1;".repeat(256), true);
        });
    }

    fn diagnostic(error: SemanticError, kind: ErrorKind, file: &str, reason: &str) {
        assert_eq!(error.kind, kind, "{error}");
        assert_eq!(error.file, file, "{error}");
        assert!(error.message.contains(reason), "{error}");
        assert!(error.span.start < error.span.end, "{error}");
    }

    fn imports(n: usize, siblings: usize) {
        let mut files = vec![("end.json".to_string(), "[]".to_string())];
        let mut entry = String::new();
        for i in 0..siblings {
            entry.push_str(&format!("import s{i} from 's{i}.mul';"));
            files.push((format!("s{i}.mul"), String::new()));
        }
        for i in 0..n {
            let next = if i+1 == n { "end.json".into() } else { format!("m{}.mul", i+1) };
            files.push((format!("m{i}.mul"), format!("import dep from '{next}';")));
        }
        entry.push_str("import root from 'm0.mul'; halt;");
        let refs = files.iter().map(|(k,v)| (k.as_str(),v.as_str())).collect::<Vec<_>>();
        let result = resolve("main.mul", &entry, &refs);
        if n <= 64 {
            result.unwrap();
        } else {
            diagnostic(result.err().unwrap(), ErrorKind::InvalidImport, "m63.mul", "depth");
        }
    }

    #[test]
    fn import_depth_excludes_entry_completed_siblings_and_json() {
        boundary(|| {
            for depth in [63,64,65] { imports(depth, 70); }
        });
    }

    fn abi_depth(records: usize, arrays: usize) {
        let mut source = "struct T0 {uint x;}".to_string();
        for i in 1..records {
            source.push_str(&format!("struct T{i} {{T{} x;}}", i-1));
        }
        let ty = format!("T{}{}", records-1, "[]".repeat(arrays));
        source.push_str(&format!("fn check({ty} v){{({ty}).encode(v);}}"));
        let result = resolve("main.mul", &source, &[]);
        if records + arrays <= 64 {
            result.unwrap();
        } else {
            diagnostic(result.err().unwrap(), ErrorKind::InvalidAbiType, "main.mul", "expansion");
        }
    }

    #[test]
    fn record_and_array_paths_share_one_abi_depth_limit() {
        boundary(|| {
            for n in [63,64,65] {
                abi_depth(n, 0);
                abi_depth(1, n-1);
            }
        });
    }

    fn json_depth(arrays: usize, tuples: usize) {
        let mut param = serde_json::json!({"type":format!("uint256{}", "[]".repeat(arrays))});
        for _ in 0..tuples {
            param = serde_json::json!({"type":"tuple", "components":[param]});
        }
        let abi = serde_json::json!([{"type":"function","name":"read","stateMutability":"view",
                                     "inputs":[param],"outputs":[]}]);
        let result = resolve("main.mul", "import api from 'api.json'; halt;", &[("api.json",&abi.to_string())]);
        if arrays + tuples <= 64 {
            result.unwrap();
        } else {
            diagnostic(result.err().unwrap(), ErrorKind::InvalidAbi, "main.mul", "api.json");
        }
    }

    #[test]
    fn json_inputs_count_array_dimensions_and_tuple_edges() {
        for tuples in [0,1,8] {
            for n in [63,64,65] { json_depth(n-tuples, tuples); }
        }
    }

    fn tree() -> String {
        let mut source = "struct T0 {uint a;uint b;}".to_string();
        for i in 1..=12 {
            source.push_str(&format!("struct T{i} {{T{0} a;T{0} b;}}", i-1));
        }
        source
    }

    fn sites(count: usize, extra: usize) -> String {
        let mut source = tree();
        for i in 0..count {
            source.push_str(&format!("fn f{i}(T12 x){{(T12,uint256).encode(x,0);}}"));
        }
        if extra != 0 {
            source.push_str(&format!("fn tail(){{({}).encode({});}}",
                vec!["uint256";extra].join(","), vec!["0";extra].join(",")));
        }
        source
    }

    #[test]
    fn signature_counts_expanded_occurrences_including_cached_fields() {
        for (args, values, valid) in [("", "", true), (",uint256", ",0", true),
                                      (",uint256,uint256", ",0,0", false)] {
            let source = format!("{}fn pack(T12 x){{(T12{args}).encode(x{values});}}", tree());
            let result = resolve("main.mul", &source, &[]);
            if valid {
                result.unwrap();
            } else {
                diagnostic(result.err().unwrap(), ErrorKind::InvalidAbiType, "main.mul", "expansion");
            }
        }
    }

    fn total(first: usize, last: usize, extra: usize) {
        let module = sites(first, 0);
        let entry = format!("import m from 'm.mul';{}", sites(last, extra));
        let result = resolve("main.mul", &entry, &[("m.mul", &module)]);
        if (first+last)*16_384 + extra <= 524_288 {
            result.unwrap();
        } else {
            diagnostic(result.err().unwrap(), ErrorKind::InvalidAbiType, "main.mul", "compilation-wide");
        }
    }

    #[test]
    fn aggregate_expansion_includes_imports_and_resets_for_each_compilation() {
        total(16,16,0);
        total(16,16,1);
        total(0,32,0);
    }

    #[test]
    fn imported_json_and_source_signatures_share_the_compilation_budget() {
        let abi = r#"[{"type":"function","name":"read","stateMutability":"view",
            "inputs":[{"type":"uint256[]"}],"outputs":[{"type":"bool"}]}]"#;
        for extra in 0..=2 {
            let mut source = format!("import api from 'api.json';{}", sites(31,0));
            source.push_str(&format!("fn finish(T10 x){{(T10,T10,T10,T10{}).encode(x,x,x,x{});}}",
                ",uint256".repeat(extra), ",0".repeat(extra)));
            let result = resolve("main.mul", &source, &[("api.json",abi)]);
            if 4 * 4_095 + extra + 3 <= 16_384 {
                result.unwrap();
            } else {
                diagnostic(result.err().unwrap(), ErrorKind::InvalidAbiType, "main.mul", "compilation-wide");
            }
        }
    }

    #[test]
    fn generous_cli_input_budgets_do_not_override_syntax_limits() {
        let source = format!("halt 1{};", "+1".repeat(65));
        let dir = project(&source, &[]);
        let output = dir.run(&["--import-root", ".", "--max-source-files", "1000",
                               "--max-source-bytes", "1000000", "main.mul", "output.bin"]);
        let message = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success() && message.contains("nesting"), "{message}");
        assert!(!dir.0.join("output.bin").exists());
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(12))]

        #[test]
        fn signature_budget_counts_array_layers_independently_of_element_count(
            size in 1usize..32, dimensions in 0usize..4, fixed in any::<bool>(),
        ) {
            let suffix = if fixed { format!("[{size}]") } else { "[]".to_owned() };
            let ty = format!("T12{}", suffix.repeat(dimensions));
            let source = format!("{}fn pack({ty} x){{({ty}).encode(x);}}", tree());
            let result = resolve("main.mul", &source, &[]);
            if 16_383 + dimensions <= 16_384 {
                result.unwrap();
            } else {
                diagnostic(result.err().unwrap(), ErrorKind::InvalidAbiType, "main.mul", "expansion");
            }
        }

        #[test]
        fn syntax_limits_apply_at_generated_depths(n in 55usize..75) {
            boundary(move || parser_depth(n));
        }

        #[test]
        fn chain_height_is_independent_of_import_breadth(n in 58usize..70, siblings in 0usize..76) {
            boundary(move || imports(n, siblings));
        }

        #[test]
        fn mixed_abi_depth_is_additive(n in 60usize..70, arrays in 0usize..59, tuples in 0usize..12) {
            boundary(move || abi_depth(n-arrays, arrays));
            json_depth(n-tuples, tuples);
        }

        #[test]
        fn splitting_repeated_layouts_between_modules_preserves_cost(
            split in 1usize..31, count in 31usize..34, extra in 0usize..4,
        ) {
            total(split, count-split, extra);
        }
    }
}

