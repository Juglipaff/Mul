use std::collections::BTreeMap;

use mulc::lexer::lex;
use mulc::parser::parse;
use mulc::sema::{Analysis, ErrorKind, SemanticError, analyze};
use ErrorKind::*;

fn check_files(source: &str, imports: &[(&str, &str)]) -> Result<Analysis, SemanticError> {
    let tokens = lex(source).unwrap_or_else(|e| panic!("invalid lexer fixture {source:?}: {e}"));
    let program = parse(&tokens, source.len())
        .unwrap_or_else(|e| panic!("invalid parser fixture {source:?}: {e}"));
    let files: BTreeMap<String, String> = imports.iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect();
    analyze(&program, "main.mul", &files)
}

fn valid(source: &str) -> Analysis {
    check_files(source, &[]).unwrap_or_else(|e| panic!("rejected {source:?}: {e}"))
}

fn invalid_files(source: &str, imports: &[(&str, &str)], kind: ErrorKind) -> SemanticError {
    let Err(error) = check_files(source, imports) else {
        panic!("accepted {source:?}, expected {kind:?}");
    };
    assert_eq!(error.kind, kind, "{source:?}: {error}");
    let text = if error.file == "main.mul" {
        source
    } else {
        imports.iter().find(|(path, _)| *path == error.file)
            .unwrap_or_else(|| panic!("unknown diagnostic file: {}", error.file)).1
    };
    assert!(text.get(error.span.clone()).is_some(), "invalid span for {source:?}: {error}");
    assert!(!error.to_string().trim().is_empty());
    error
}

fn invalid(source: &str, kind: ErrorKind) -> SemanticError {
    invalid_files(source, &[], kind)
}

fn constant(expr: &str, expected: &[u8]) {
    let source = format!("halt {expr};");
    let analysis = valid(&source);
    assert_eq!(analysis.constant_bytes(5..5 + expr.len()), Some(expected), "{expr}");
}

fn word(n: u128) -> [u8; 32] {
    let mut bytes = [0; 32];
    bytes[16..].copy_from_slice(&n.to_be_bytes());
    bytes
}

macro_rules! accepts {
    ($($name:ident: $source:literal),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                valid($source);
            }
        )+
    };
}

macro_rules! rejects {
    ($($name:ident: $kind:ident => $source:literal),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                invalid($source, $kind);
            }
        )+
    };
}

#[path = "sema/bindings.rs"]
mod bindings;
#[path = "sema/types.rs"]
mod types;
#[path = "sema/builtins.rs"]
mod builtins;
#[path = "sema/constants.rs"]
mod constants;
#[path = "sema/modules.rs"]
mod modules;
#[path = "sema/abi.rs"]
mod abi;
#[path = "sema/properties.rs"]
mod properties;
