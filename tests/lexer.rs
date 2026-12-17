use mulc::lexer::{Token, Token::*, lex};

fn tokens(source: &str) -> Vec<Token> {
    lex(source)
        .unwrap_or_else(|error| panic!("{source:?}: {error}"))
        .into_iter()
        .map(|token| token.value)
        .collect()
}

fn ident(name: &str) -> Token {
    Ident(name.into())
}

fn text(value: &str) -> Token {
    TextLit(value.into())
}

#[test]
fn empty_sources_and_trivia_emit_no_tokens() {
    for source in ["", " \t\r\n", "// end", "/**/", "/****/", "/*\n*/ // @\n"] {
        assert!(tokens(source).is_empty(), "{source:?}");
    }
}

#[test]
fn line_comment_ends_at_lf_even_after_quotes_and_comment_markers() {
    assert_eq!(tokens("halt;// ' /* @\r\nrevert;// tail"), [Halt, Semi, Revert, Semi]);
}

#[test]
fn block_comments_separate_identifiers_and_resume_after_first_close() {
    assert_eq!(tokens("a/* outer /* inner */b/**/c"), [ident("a"), ident("b"), ident("c")]);
}

#[test]
fn block_comments_allow_stars_newlines_and_line_comment_markers() {
    assert_eq!(tokens("/* // \n ** x * / ' @ ***/halt;"), [Halt, Semi]);
}

#[test]
fn import_and_abi_call_preserve_token_order_and_payloads() {
    assert_eq!(
        tokens(r#"import token from "erc20.json";halt token.transfer.encode(to,42);"#),
        [
            Import, ident("token"), From, text("erc20.json"), Semi,
            Halt, ident("token"), Dot, ident("transfer"), Dot, ident("encode"),
            LParen, ident("to"), Comma, UintLit("42".into()), RParen, Semi,
        ]
    );
}

#[test]
fn punctuation_needs_no_surrounding_whitespace() {
    assert_eq!(
        tokens("{a[0]=f(x,y.z);revert;}"),
        [
            LBrace, ident("a"), LBracket, UintLit("0".into()), RBracket, Eq,
            ident("f"), LParen, ident("x"), Comma, ident("y"), Dot, ident("z"),
            RParen, Semi, Revert, Semi, RBrace,
        ]
    );
}

#[test]
fn identifiers_are_case_sensitive_and_keywords_require_whole_words() {
    let names = ["_", "_0", "A9_b", "HALT", "Halt", "halt2", "from_", "reverted", "_import"];
    assert_eq!(tokens(&names.join(" ")), names.map(ident));
}

#[test]
fn decimal_literals_keep_all_digits_through_uint256_max() {
    let max = "115792089237316195423570985008687907853269984665640564039457584007913129639935";
    assert_eq!(
        tokens(&format!("0 00017 {max}")),
        [UintLit("0".into()), UintLit("00017".into()), UintLit(max.into())]
    );
}

#[test]
fn signed_literal_keeps_its_sign_and_magnitude() {
    let source = "-123";
    let parsed = lex(source).unwrap();
    let spans: Vec<_> = parsed.iter().map(|token| &source[token.span.clone()]).collect();
    assert!(spans == ["-123"] || spans == ["-", "123"], "{parsed:?}");
}

#[test]
fn empty_hex_and_mixed_case_hex_preserve_leading_zeros_and_byte_order() {
    assert_eq!(
        tokens("0x 0x00 0x0001aBcD90Ff"),
        [HexLit(vec![]), HexLit(vec![0]), HexLit(vec![0, 1, 0xab, 0xcd, 0x90, 0xff])]
    );
}

#[test]
fn every_hex_byte_round_trips_in_both_cases() {
    let expected: Vec<u8> = (0..=255).collect();
    let digits: String = expected.iter().map(|byte| format!("{byte:02x}")).collect();
    for spelling in [digits.to_uppercase(), digits] {
        assert_eq!(tokens(&format!("0x{spelling}")), [HexLit(expected.clone())]);
    }
}

#[test]
fn address_sized_hex_accepts_mixed_case_without_checksum_validation() {
    assert_eq!(
        tokens("0x00112233445566778899aAbBcCdDeEfF01234567"),
        [HexLit(vec![
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99,
            0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x01, 0x23, 0x45, 0x67,
        ])]
    );
}

#[test]
fn hex_literals_can_end_before_punctuation_or_comments() {
    assert_eq!(
        tokens("(0x,0xff/*ok*/);"),
        [LParen, HexLit(vec![]), Comma, HexLit(vec![255]), RParen, Semi]
    );
}

#[test]
fn both_text_delimiters_support_empty_strings_and_opposite_quotes() {
    assert_eq!(
        tokens(r#""" '' "don't" 'say "hi"'"#),
        [text(""), text(""), text("don't"), text("say \"hi\"")]
    );
}

#[test]
fn backslashes_are_literal_even_before_a_closing_quote() {
    assert_eq!(tokens(r#""\n\t\x41\";"#), [text("\\n\\t\\x41\\"), Semi]);
}

#[test]
fn text_preserves_unicode_newlines_and_comment_markers() {
    assert_eq!(tokens("'世界 🦀\n// /*halt*/'"), [text("世界 🦀\n// /*halt*/")]);
}

#[test]
fn spans_are_half_open_utf8_byte_ranges_in_original_source() {
    let source = "/*é*/\r\nhalt '🦀';";
    let parsed = lex(source).unwrap();
    let actual: Vec<_> = parsed.into_iter().map(|t| (t.value, t.span)).collect();
    assert_eq!(actual, [(Halt, 8..12), (text("🦀"), 13..19), (Semi, 19..20)]);
}

#[test]
fn lexical_error_locates_first_bad_byte_after_unicode() {
    let error = lex("'é' @ #").unwrap_err().to_string();
    assert!(error.contains('@') && error.contains("5..6"), "{error}");
}

macro_rules! rejects {
    ($($name:ident: $source:literal),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                assert!(lex($source).is_err(), "accepted malformed input {:?}", $source);
            }
        )+
    };
}

rejects! {
    rejects_unclosed_single_quote: "'unfinished",
    rejects_unclosed_double_quote: "\"unfinished",
    rejects_unclosed_block_comment: "halt; /* unfinished",
    rejects_unclosed_comment_after_closed_one: "/**/ /*",
    rejects_non_ascii_identifier: "café",
    rejects_non_ascii_whitespace: "a\u{00a0}b",
    rejects_nul_outside_text: "halt;\0",
    rejects_unknown_punctuation: "halt @;",
    rejects_single_hex_nibble: "0xf",
    rejects_odd_hex_after_complete_bytes: "0x001ab;",
    rejects_invalid_hex_digit: "0xGG",
    rejects_invalid_hex_suffix: "0xabZ1",
    rejects_uppercase_hex_prefix: "0Xff",
    rejects_decimal_digit_separators: "1_000",
}

macro_rules! keywords {
    ($($name:ident: $word:literal $(=> $expected:expr)?),+ $(,)?) => {
        const WORDS: &[&str] = &[$($word),+];
        $(
            #[test]
            fn $name() {
                let parsed = lex($word).unwrap();
                assert_eq!(parsed.len(), 1);
                assert_eq!(parsed[0].span, 0..$word.len());
                let value = &parsed[0].value;
                assert!(!matches!(value, Ident(_)), "reserved word {} became a name", $word);
                $(assert_eq!(value, &$expected);)?
                for &other in WORDS {
                    if other != $word {
                        assert_ne!(tokens(other), parsed.iter().map(|t| t.value.clone()).collect::<Vec<_>>(), "{other}");
                    }
                }
            }
        )+
    };
}

keywords! {
    keyword_address: "address",
    keyword_bool: "bool",
    keyword_break: "break",
    keyword_bytes: "bytes",
    keyword_continue: "continue",
    keyword_else: "else",
    keyword_export: "export",
    keyword_false: "false",
    keyword_fn: "fn",
    keyword_from: "from" => From,
    keyword_halt: "halt" => Halt,
    keyword_if: "if",
    keyword_import: "import" => Import,
    keyword_return: "return",
    keyword_revert: "revert" => Revert,
    keyword_sint: "sint",
    keyword_struct: "struct",
    keyword_true: "true",
    keyword_uint: "uint",
    keyword_while: "while",
}

#[test]
fn every_non_lowercase_keyword_permutation_is_an_identifier() {
    for &word in WORDS {
        for mask in 1..(1 << word.len()) {
            let mut name = word.to_string();
            for i in 0..word.len() {
                if mask & (1 << i) != 0 {
                    name[i..i + 1].make_ascii_uppercase();
                }
            }
            assert_eq!(tokens(&name), [ident(&name)]);
        }
    }
}

#[test]
fn keywords_inside_names_do_not_split_identifiers() {
    for &word in WORDS {
        for name in [format!("_{word}"), format!("{word}0"), format!("{word}_x"), format!("x{word}")] {
            assert_eq!(tokens(&name), [ident(&name)]);
        }
    }
}

macro_rules! operators {
    ($($name:ident: $op:literal),+ $(,)?) => {
        const OPS: &[&str] = &[$($op),+];
        $(
            #[test]
            fn $name() {
                let source = concat!("a", $op, "b");
                let parsed = lex(source).unwrap();
                assert_eq!(parsed.len(), 3, "{source}");
                assert_eq!(parsed[0].value, ident("a"));
                assert_eq!(parsed[2].value, ident("b"));
                assert_eq!(parsed[1].span, 1..1 + $op.len());
                let middle = &parsed[1].value;
                assert!(!matches!(middle, Ident(_) | UintLit(_) | HexLit(_) | TextLit(_)));
                if $op == "=" {
                    assert_eq!(middle, &Eq);
                }
                for &other in OPS {
                    if other != $op && let Ok(candidate) = lex(other) && candidate.len() == 1 {
                        assert_ne!(middle, &candidate[0].value, "{} aliases {}", $op, other);
                    }
                }
            }
        )+
    };
}

operators! {
    assignment: "=", addition: "+", subtraction: "-", multiplication: "*",
    division: "/", remainder: "%", exponentiation: "**", equals: "==",
    not_equals: "!=", less_than: "<", less_or_equal: "<=", greater_than: ">",
    greater_or_equal: ">=", shift_left: "<<", shift_right: ">>", bit_and: "&",
    bit_or: "|", bit_xor: "^", bit_not: "~", logical_and: "&&", logical_or: "||",
    logical_not: "!", return_arrow: "->",
}

fn spellings(source: &str, expected: &[&str]) {
    let spans: Vec<_> = lex(source).unwrap().into_iter().map(|t| &source[t.span]).collect();
    assert_eq!(spans, expected);
}

#[test]
fn adjacent_operators_take_longest_match() {
    spellings("a***b!==c<<=d&&&x", &["a", "**", "*", "b", "!=", "=", "c", "<<", "=", "d", "&&", "&", "x"]);
}

#[test]
fn subtraction_between_decimal_operands_is_binary() {
    spellings("1-2", &["1", "-", "2"]);
}

#[test]
fn division_next_to_comments_keeps_only_real_operators() {
    spellings("a/*x*//b// tail\n/c", &["a", "/", "b", "/", "c"]);
}

fn isolated_stress_case(name: &str, body: impl FnOnce()) {
    if std::env::var("MULC_STRESS_CASE").as_deref() == Ok(name) {
        body();
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env("MULC_STRESS_CASE", name)
        .output()
        .unwrap();
    assert!(output.status.success(), "{name}: {} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
}

#[test]
fn long_identifier_is_one_token() {
    isolated_stress_case("long_identifier_is_one_token", || {
        let name = "_A09__".repeat(16_384);
        assert_eq!(tokens(&name), [ident(&name)]);
    });
}

#[test]
fn consecutive_underscores_and_digits_remain_in_names() {
    assert_eq!(tokens("___ __12_3 a1__2"), [ident("___"), ident("__12_3"), ident("a1__2")]);
}

#[test]
fn decimal_zeros_preserve_source_digits() {
    assert_eq!(tokens("0 00 000"), [UintLit("0".into()), UintLit("00".into()), UintLit("000".into())]);
}

#[test]
fn unsigned_overflow_is_left_to_semantic_analysis() {
    let above_max = "115792089237316195423570985008687907853269984665640564039457584007913129639936";
    assert_eq!(tokens(above_max), [UintLit(above_max.into())]);
}

#[test]
fn decimal_followed_by_member_access_keeps_dot() {
    spellings("42.name", &["42", ".", "name"]);
}

rejects! {
    rejects_identifier_starting_with_digits: "123abc",
    rejects_decimal_exponent: "1e9",
    rejects_trailing_separator: "12_",
    rejects_binary_prefix: "0b101",
    rejects_repeated_hex_prefix: "0x0x11",
    rejects_hex_separator: "0x12_34",
}

#[test]
fn rejects_39_hex_digits() {
    assert!(lex(&format!("0x{}", "a".repeat(39))).is_err());
}

#[test]
fn rejects_41_hex_digits() {
    assert!(lex(&format!("0x{}", "b".repeat(41))).is_err());
}

#[test]
fn even_lengths_on_both_sides_of_address_width_are_bytes() {
    for n in [19, 21] {
        assert_eq!(tokens(&format!("0x{}", "cc".repeat(n))), [HexLit(vec![0xcc; n])]);
    }
}

#[test]
fn long_hex_literal_is_not_truncated() {
    isolated_stress_case("long_hex_literal_is_not_truncated", || {
        assert_eq!(tokens(&format!("0x{}", "eF".repeat(65536))), [HexLit(vec![0xef; 65536])]);
    });
}

#[test]
fn adjacent_empty_literals_are_separate() {
    assert_eq!(tokens("''''\"\"\"\""), [text(""), text(""), text(""), text("")]);
}

#[test]
fn nul_inside_text_is_data() {
    assert_eq!(tokens("\"a\0b\""), [text("a\0b")]);
}

#[test]
fn text_is_not_unicode_normalized() {
    assert_eq!(tokens("'é' 'e\u{301}' '👩‍💻'"), [text("é"), text("e\u{301}"), text("👩‍💻")]);
}

#[test]
fn multiline_double_quoted_text_preserves_lf() {
    assert_eq!(tokens("\"a\n\nb\""), [text("a\n\nb")]);
}

#[test]
fn adjacent_comments_do_not_swallow_following_tokens() {
    assert_eq!(tokens("a/**//**/// x\n/*y*/b"), [ident("a"), ident("b")]);
}

#[test]
fn long_star_run_closes_at_first_slash() {
    isolated_stress_case("long_star_run_closes_at_first_slash", || {
        assert_eq!(tokens(&format!("/*{}/halt;", "*".repeat(65536))), [Halt, Semi]);
    });
}

#[test]
fn opening_star_cannot_also_close_comment() {
    assert!(lex("/*/").is_err());
}

#[test]
fn spans_cover_all_literal_kinds_and_punctuation_after_multiline_trivia() {
    let source = "/*\nλ*/\n foo(12,0xAf,'β')=[{}];.";
    let spans: Vec<_> = lex(source).unwrap().into_iter().map(|t| t.span).collect();
    assert_eq!(spans, [
        9..12, 12..13, 13..15, 15..16, 16..20, 20..21, 21..25, 25..26,
        26..27, 27..28, 28..29, 29..30, 30..31, 31..32, 32..33,
    ]);
}

macro_rules! diagnostic {
    ($($name:ident: $source:literal => $range:literal),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                let error = lex($source).unwrap_err().to_string();
                assert!(error.split_whitespace().any(|part| part == $range), "{error}");
            }
        )+
    };
}

diagnostic! {
    first_error_precedes_later_invalid_character: "x @ #" => "2..3",
    multibyte_error_covers_entire_character: "x 🦀" => "2..6",
    malformed_hex_reports_whole_literal: "halt 0x1z;" => "5..9",
    malformed_decimal_reports_whole_literal: "halt 1_2;" => "5..8",
    unfinished_text_reports_opening_quote_through_eof: "a 'β" => "2..5",
    unfinished_comment_reports_opener_through_eof: "x /*\nabc" => "2..8",
}
