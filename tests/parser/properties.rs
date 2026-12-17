use super::*;
use proptest::prelude::*;

type Case = (String, String);

const BINARY: &[(&str, &str, u8)] = &[
    ("||", "Or", 1), ("&&", "And", 2),
    ("==", "EqEq", 3), ("!=", "NotEq", 3),
    ("<", "Lt", 4), ("<=", "Le", 4), (">", "Gt", 4), (">=", "Ge", 4),
    ("|", "BitOr", 5), ("^", "BitXor", 6), ("&", "BitAnd", 7),
    ("<<", "Shl", 8), (">>", "Shr", 8),
    ("+", "Plus", 9), ("-", "Minus", 9),
    ("*", "Star", 10), ("/", "Slash", 10), ("%", "Percent", 10),
    ("**", "Power", 11),
];

fn name() -> impl Strategy<Value = String> {
    "_[a-zA-Z0-9_]{1,12}"
}

fn tree() -> impl Strategy<Value = Case> {
    let leaf = prop_oneof![
        name(),
        any::<u64>().prop_map(|value| value.to_string()),
        any::<bool>().prop_map(|value| value.to_string()),
    ].prop_map(|s| (s.clone(), s));

    leaf.prop_recursive(5, 64, 3, |inner| {
        prop_oneof![
            (prop::sample::select(BINARY), inner.clone(), inner.clone())
                .prop_map(|((symbol, op, _), (a, x), (b, y))| {
                    (format!("({a} {symbol} {b})"), format!("({op} {x} {y})"))
                }),
            (prop::sample::select(vec![("!", "Not"), ("~", "BitNot"), ("-", "Minus")]), inner.clone())
                .prop_map(|((symbol, op), (a, x))| {
                    (format!("({symbol}({a}))"), format!("({op} {x})"))
                }),
            (name(), inner.clone(), inner.clone()).prop_map(|(f, (a, x), (b, y))| {
                (format!("{f}({a},{b})"), format!("(call {f} {x} {y})"))
            }),
            (inner.clone(), inner.clone()).prop_map(|((a, x), (b, y))| {
                (format!("[{a},{b}]"), format!("(array {x} {y})"))
            }),
            (name(), inner, name()).prop_map(|(base, (a, x), field)| {
                (format!("{base}[{a}].{field}"), format!("(. ([] {base} {x}) {field})"))
            }),
        ]
    })
}

fn type_name() -> impl Strategy<Value = String> {
    (
        prop::sample::select(vec!["uint", "sint", "address", "bytes", "bool", "lib.Order", "Node"]),
        prop::collection::vec(prop::sample::select(vec!["[]", "[0]", "[1]", "[32]"]), 0..5),
    ).prop_map(|(base, suffixes)| format!("{base}{}", suffixes.concat()))
}

fn token_stream() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop::sample::select(vec![
            "fn", "struct", "export", "import", "from", "uint", "bool", "x", "a", "0",
            "true", "'λ'", "0xff", "if", "else", "while", "return", "break", "continue",
            "halt", "revert", "{", "}", "(", ")", "[", "]", ";", ",", ".", "=", "->",
            "&&", "**", "+", "-", "!", "<", "==", "encode", "decode", "selector",
        ]),
        0..80,
    ).prop_map(|parts| parts.join(" "))
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn generated_expression_preserves_tree((source, expected) in tree()) {
        prop_assert_eq!(expression(&source), expected);
    }

    #[test]
    fn extra_parentheses_preserve_structure((source, expected) in tree(), depth in 1usize..12) {
        let wrapped = format!("{}{}{}", "(".repeat(depth), source, ")".repeat(depth));
        prop_assert_eq!(expression(&wrapped), expected);
    }

    #[test]
    fn trivia_between_tokens_preserves_tree(
        (source, expected) in tree(),
        gap in prop::sample::select(vec![" \t", "\r\n", " /* λ */ ", " // */\n "])
    ) {
        let parts: Vec<_> = lex(&source).unwrap().into_iter().map(|token| &source[token.span]).collect();
        prop_assert_eq!(expression(&parts.join(gap)), expected);
    }

    #[test]
    fn arbitrary_binary_pairs_respect_binding_power(
        (first, op1, p) in prop::sample::select(BINARY),
        (second, op2, q) in prop::sample::select(BINARY)
    ) {
        let source = format!("a {first} b {second} c");
        if p == q && matches!(p, 3 | 4) {
            rejected(&format!("halt {source};"));
        } else {
            let expected = if p > q || (p == q && p != 11) {
                format!("({op2} ({op1} a b) c)")
            } else {
                format!("({op1} a ({op2} b c))")
            };
            prop_assert_eq!(expression(&source), expected);
        }
    }

    #[test]
    fn generated_argument_order_is_preserved(args in prop::collection::vec(tree(), 1..6)) {
        let (inputs, expected): (Vec<_>, Vec<_>) = args.into_iter().unzip();
        let source = format!("f({})", inputs.join(","));
        prop_assert_eq!(expression(&source), format!("(call f {})", expected.join(" ")));
    }

    #[test]
    fn generated_types_work_in_fields_parameters_and_returns(ty in type_name()) {
        let source = format!("struct S {{ {ty} field; }} fn id({ty} x) -> {ty} {{ return x; }}");
        prop_assert_eq!(accepted(&source).items.len(), 2);
    }

    #[test]
    fn statement_spans_recover_original_order(items in prop::collection::vec(tree(), 1..8)) {
        let statements: Vec<_> = items.iter().map(|(s, _)| format!("halt {s};")).collect();
        let source = statements.join("\n/* 🦀 */ ");
        let program = accepted(&source);
        prop_assert_eq!(program.items.len(), statements.len());
        let mut end = 0;
        for (item, expected) in program.items.iter().zip(&statements) {
            prop_assert!(item.span.start >= end);
            prop_assert_eq!(source.get(item.span.clone()), Some(expected.as_str()));
            end = item.span.end;
        }
    }

    #[test]
    fn generated_expressions_parse_deterministically((source, _) in tree()) {
        prop_assert_eq!(expression(&source), expression(&source));
    }

    #[test]
    fn deleting_required_semicolon_reports_eof((source, _) in tree()) {
        let incomplete = format!("halt {source} // λ");
        error_at(&incomplete, incomplete.len()..incomplete.len());
    }

    #[test]
    fn wrong_closer_is_located((source, _) in tree()) {
        let prefix = format!("halt f({source}");
        error_at(&format!("{prefix}];"), prefix.len()..prefix.len() + 1);
    }

    #[test]
    fn trailing_invalid_token_is_never_ignored((source, _) in tree()) {
        let prefix = format!("halt {source}; /* λ */ ");
        error_at(&format!("{prefix}}}"), prefix.len()..prefix.len() + 1);
    }

    #[test]
    fn missing_operand_is_rejected((symbol, _, _) in prop::sample::select(BINARY), n in name()) {
        let prefix = format!("halt {n} {symbol} ");
        error_at(&format!("{prefix};"), prefix.len()..prefix.len() + 1);
    }

    #[test]
    fn missing_nested_block_close_is_rejected(depth in 1usize..48) {
        let source = format!("{}halt;{}", "{".repeat(depth), "}".repeat(depth - 1));
        error_at(&source, source.len()..source.len());
    }

    #[test]
    fn arbitrary_token_streams_do_not_panic_and_errors_have_valid_spans(source in token_stream()) {
        if let Err(error) = parse_source(&source) {
            prop_assert!(source.get(error.span.clone()).is_some());
            if error.span.is_empty() {
                prop_assert_eq!(error.span.start, source.len());
            } else {
                let tokens = lex(&source).unwrap();
                prop_assert!(tokens.iter().any(|token| token.span == error.span));
            }
        }
    }
}
