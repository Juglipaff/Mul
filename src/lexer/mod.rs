use std::ops::Range;

use anyhow::{Result, anyhow};
use logos::{FilterResult, Logos};

pub type Span = Range<usize>;

#[derive(Debug, Clone, PartialEq)]
pub struct Spanned<T> {
    pub value: T,
    pub span: Span,
}

#[derive(Logos, Debug, Clone, PartialEq)]
#[logos(skip r"[ \t\r\n]+")]
#[logos(skip(r"//[^\n]*", allow_greedy = true))]
pub enum Token {
    // Keywords
    #[token("address")]
    Address,
    #[token("bool")]
    Bool,
    #[token("break")]
    Break,
    #[token("bytes")]
    Bytes,
    #[token("continue")]
    Continue,
    #[token("else")]
    Else,
    #[token("export")]
    Export,
    #[token("false")]
    False,
    #[token("fn")]
    Fn,
    #[token("from")]
    From,
    #[token("halt")]
    Halt,
    #[token("if")]
    If,
    #[token("import")]
    Import,
    #[token("return")]
    Return,
    #[token("revert")]
    Revert,
    #[token("sint")]
    Sint,
    #[token("struct")]
    Struct,
    #[token("true")]
    True,
    #[token("uint")]
    Uint,
    #[token("while")]
    While,

    // Identifiers
    #[regex(r"[A-Za-z_][A-Za-z0-9_]*", parse_unquoted_string)]
    Ident(String),

    // Literals
    // Decimal literal (uint / sint magnitude). Stored as raw digits.
    #[regex(r"[0-9][A-Za-z0-9_]*", parse_decimal)]
    UintLit(String),
    // Hex literal: 0x + even number of hex digits (may be empty: 0x).
    // Covers both `address` (exactly 40 hex) and `bytes` hex literal — disambiguated in later phases.
    #[regex(r"0x[A-Za-z0-9_]*", parse_hex, priority = 5)]
    HexLit(Vec<u8>),
    // Text bytes literal, delimiter-escaped (no backslash escapes).
    #[regex(r#""[^"]*""#, parse_quoted_string)]
    #[regex(r"'[^']*'", parse_quoted_string)]
    TextLit(String),

    // Punctuation
    #[token(".")]
    Dot,
    #[token(",")]
    Comma,
    #[token(";")]
    Semi,
    #[token("(")]
    LParen,
    #[token(")")]
    RParen,
    #[token("{")]
    LBrace,
    #[token("}")]
    RBrace,
    #[token("[")]
    LBracket,
    #[token("]")]
    RBracket,
    #[token("=")]
    Eq,
    #[token("+")]
    Plus,
    #[token("-")]
    Minus,
    #[token("*")]
    Star,
    #[token("/*", skip_block_comment)]
    #[token("/")]
    Slash,
    #[token("%")]
    Percent,
    #[token("**")]
    Power,
    #[token("==")]
    EqEq,
    #[token("!=")]
    NotEq,
    #[token("<")]
    Lt,
    #[token("<=")]
    Le,
    #[token(">")]
    Gt,
    #[token(">=")]
    Ge,
    #[token("<<")]
    Shl,
    #[token(">>")]
    Shr,
    #[token("&")]
    BitAnd,
    #[token("|")]
    BitOr,
    #[token("^")]
    BitXor,
    #[token("~")]
    BitNot,
    #[token("&&")]
    And,
    #[token("||")]
    Or,
    #[token("!")]
    Not,
    #[token("->")]
    Arrow,
}

fn parse_unquoted_string(lex: &mut logos::Lexer<Token>) -> String {
    lex.slice().to_string()
}

fn parse_quoted_string(lex: &mut logos::Lexer<Token>) -> String {
    let s = lex.slice();
    s[1..s.len() - 1].to_string()
}

fn skip_block_comment(lex: &mut logos::Lexer<Token>) -> FilterResult<(), ()> {
    if let Some(end) = lex.remainder().find("*/") {
        lex.bump(end + 2);
        FilterResult::Skip
    } else {
        lex.bump(lex.remainder().len());
        FilterResult::Error(())
    }
}

fn parse_decimal(lex: &mut logos::Lexer<Token>) -> Option<String> {
    let digits = lex.slice();
    digits.bytes().all(|b| b.is_ascii_digit()).then(|| digits.to_owned())
}

//TODO: validate logic below
fn parse_hex(lex: &mut logos::Lexer<Token>) -> Option<Vec<u8>> {
    let digits = &lex.slice().as_bytes()[2..];
    if !digits.len().is_multiple_of(2) {
        return None;
    }
    digits.chunks_exact(2).map(|pair| {
        let high = (pair[0] as char).to_digit(16)?;
        let low = (pair[1] as char).to_digit(16)?;
        Some(((high << 4) | low) as u8)
    }).collect()
}

pub(crate) fn lex_spanned(source: &str) -> std::result::Result<Vec<Spanned<Token>>, Span> {
    Token::lexer(source).spanned().map(|(token, span)| match token {
        Ok(value) => Ok(Spanned { value, span }),
        Err(_) => Err(span),
    }).collect()
}

pub fn lex(source: &str) -> Result<Vec<Spanned<Token>>> {
    lex_spanned(source).map_err(|span| anyhow!(
        "unexpected character(s) `{}` at byte offset {}..{}",
        &source[span.clone()],
        span.start,
        span.end
    ))
}
