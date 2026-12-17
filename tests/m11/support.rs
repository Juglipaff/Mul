use mulc::{lexer::lex, parser::parse, sema::{Analysis, SemanticError, analyze}};
use std::collections::BTreeMap;

pub fn resolve(entry: &str, source: &str, imports: &[(&str, &str)]) -> Result<Analysis, SemanticError> {
    let tokens = lex(source).unwrap_or_else(|e| panic!("lexer fixture {source:?}: {e}"));
    let ast = parse(&tokens, source.len()).unwrap_or_else(|e| panic!("parser fixture {source:?}: {e}"));
    let files: BTreeMap<_, _> = imports.iter()
        .map(|(name, text)| (name.to_string(), text.to_string())).collect();
    analyze(&ast, entry, &files)
}

pub fn checked(source: &str, imports: &[(&str, &str)]) -> Analysis {
    resolve("main.mul", source, imports)
        .unwrap_or_else(|e| panic!("expected valid program {source:?} with {imports:?}: {e}"))
}

pub fn word(n: u128) -> Vec<u8> {
    let mut out = vec![0; 16];
    out.extend(n.to_be_bytes());
    out
}

pub fn literal(data: &[u8]) -> String {
    format!("0x{}", revm::primitives::hex::encode(data))
}
