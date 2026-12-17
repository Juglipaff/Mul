use mulc::lexer::{Token, lex};
use proptest::prelude::*;

fn utf8() -> impl Strategy<Value = String> {
    prop::collection::vec(any::<char>(), 0..256)
        .prop_map(|chars| chars.into_iter().collect())
}

fn words() -> impl Strategy<Value = Vec<String>> {
    let atom = prop_oneof![
        "_[A-Za-z0-9_]{0,32}",
        "[0-9]{1,78}",
        "0x([a-fA-F0-9]{2}){0,24}",
        utf8().prop_map(|s| format!("'{}'", s.replace('\'', ""))),
        prop::sample::select(vec![
            "halt", "import", "from", "revert", "(", ")", "[", "]", "{", "}", ".", ",", ";", "=",
        ]).prop_map(str::to_owned),
    ];
    prop::collection::vec(atom, 2..20)
}

fn values(source: &str) -> Vec<Token> {
    lex(source).unwrap().into_iter().map(|t| t.value).collect()
}

fn separate(words: &[String]) -> Vec<Token> {
    words.iter().flat_map(|s| values(s)).collect()
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn arbitrary_utf8_never_panics(source in utf8()) {
        let _ = lex(&source);
    }

    #[test]
    fn repeated_lexing_has_identical_tokens_spans_or_errors(
        source in prop_oneof![utf8(), words().prop_map(|items| items.join(" "))]
    ) {
        let run = || lex(&source).map_err(|error| error.to_string());
        prop_assert_eq!(run(), run());
    }

    #[test]
    fn spans_are_nonempty_and_in_bounds(items in words()) {
        let source = items.join("\r\n");
        let parsed = lex(&source).unwrap();
        prop_assert_eq!(parsed.len(), items.len());
        for token in parsed {
            prop_assert!(token.span.start < token.span.end);
            prop_assert!(token.span.end <= source.len());
        }
    }

    #[test]
    fn spans_are_ordered_without_overlap(items in words()) {
        let source = items.join(" /*λ*/ ");
        let parsed = lex(&source).unwrap();
        prop_assert_eq!(parsed.len(), items.len());
        for pair in parsed.windows(2) {
            prop_assert!(pair[0].span.end <= pair[1].span.start);
        }
    }

    #[test]
    fn spans_slice_original_utf8_exactly(items in words()) {
        let source = items.join("// 🦀\n");
        let parsed = lex(&source).unwrap();
        prop_assert_eq!(parsed.len(), items.len());
        for (token, expected) in parsed.into_iter().zip(&items) {
            prop_assert_eq!(source.get(token.span), Some(expected.as_str()));
        }
    }

    #[test]
    fn whitespace_preserves_token_values(items in words(), gap in "[ \t\r\n]{1,16}") {
        prop_assert_eq!(values(&items.join(&gap)), separate(&items));
    }

    #[test]
    fn block_comments_preserve_token_values(items in words(), body in "[a-zA-Z0-9 \n]{0,40}") {
        let gap = format!("/*{body}*/");
        prop_assert_eq!(values(&items.join(&gap)), separate(&items));
    }

    #[test]
    fn line_comments_preserve_token_values(items in words(), body in "[^\r\n]{0,32}") {
        let gap = format!("//{body}\n");
        prop_assert_eq!(values(&items.join(&gap)), separate(&items));
    }

    #[test]
    fn arbitrary_bytes_round_trip_as_mixed_case_hex(bytes in prop::collection::vec(any::<u8>(), 0..1024)) {
        let digits: String = bytes.iter().enumerate().map(|(i, byte)| {
            if i % 2 == 0 { format!("{byte:02x}") } else { format!("{byte:02X}") }
        }).collect();
        prop_assert_eq!(values(&format!("0x{digits}")), vec![Token::HexLit(bytes)]);
    }

    #[test]
    fn identifier_is_one_unchanged_token(name in "[A-Za-z_][A-Za-z0-9_]{0,127}") {
        let reserved = "address bool break bytes continue else export false fn from halt if import return revert sint struct true uint while";
        prop_assume!(!reserved.split_whitespace().any(|word| word == name));
        prop_assert_eq!(values(&name), vec![Token::Ident(name)]);
    }
}
