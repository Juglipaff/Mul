mod common;
#[path = "codegen/runtime.rs"]
mod runtime;

use common::Workspace;
use mulc::{codegen, compile, lexer, parser, sema};
use runtime::{execute, Outcome, Outcome::{Returned, Reverted}};
use std::collections::BTreeMap;
use std::fs;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn word(n: u128) -> Vec<u8> {
    let mut bytes = vec![0; 16];
    bytes.extend(n.to_be_bytes());
    bytes
}

fn signed(n: i128) -> Vec<u8> {
    let mut bytes = vec![if n < 0 { 255 } else { 0 }; 16];
    bytes.extend(n.to_be_bytes());
    bytes
}

fn prefix(n: usize, data: &[u8]) -> Vec<u8> {
    let mut result = u32::try_from(n).unwrap().to_le_bytes().to_vec();
    result.extend(data);
    result
}

fn bytes(data: &[u8]) -> Vec<u8> {
    prefix(data.len(), data)
}

fn literal(data: &[u8]) -> String {
    format!("0x{}", revm::primitives::hex::encode(data))
}

fn program(source: &str) -> mulc::ast::Program {
    let tokens = lexer::lex(source).unwrap_or_else(|e| panic!("invalid lexer fixture {source:?}: {e}"));
    parser::parse(&tokens, source.len()).unwrap_or_else(|e| panic!("invalid parser fixture {source:?}: {e}"))
}

fn emit(source: &str, imports: &[(&str, &str)]) -> Vec<u8> {
    let files: BTreeMap<_, _> = imports.iter()
        .map(|(file, text)| (file.to_string(), text.to_string())).collect();
    let ast = program(source);
    let analysis = sema::analyze(&ast, "main.mul", &files)
        .unwrap_or_else(|e| panic!("expected semantic acceptance of {source:?}: {e}"));
    let code = codegen::generate_typed(&analysis)
        .unwrap_or_else(|e| panic!("accepted program failed generation {source:?}: {e:#}"));
    assert!(!code.is_empty(), "empty bytecode for {source:?}");
    code
}

fn expect(source: &str, value: u128, expected: Outcome) {
    let code = compile(source).unwrap_or_else(|e| panic!("rejected {source:?}: {e:#}"));
    assert_eq!(execute(&code, value), expected, "{source} with callvalue={value}");
}

fn rejected(source: &str, kind: sema::ErrorKind) {
    let ast = program(source);
    let err = sema::analyze(&ast, "main.mul", &BTreeMap::new()).unwrap_err();
    assert_eq!(err.kind, kind, "{source}: {err}");
    assert!(source.get(err.span).is_some());
    assert!(compile(source).is_err(), "CLI pipeline accepted {source}");
}

fn isolated(dir: &Workspace, mut command: Command) -> Output {
    let mut child = command.current_dir(&dir.0)
        .stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("compiler exceeded 15 seconds");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.code().is_some(), "abnormal exit: {output:?}");
    assert!(!String::from_utf8_lossy(&output.stderr).contains("panicked at"), "{output:?}");
    output
}

fn child_compile(source: &str) -> Vec<u8> {
    let dir = Workspace::new();
    fs::write(dir.0.join("main.mul"), source).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_mulc"));
    command.args(["main.mul", "out.bin"]);
    let output = isolated(&dir, command);
    assert!(output.status.success(), "{source}: {output:?}");
    let code = fs::read(dir.0.join("out.bin")).unwrap();
    assert!(!code.is_empty());
    code
}

macro_rules! cases {
    ($($name:ident: $source:expr, $input:expr => $expected:expr);+ $(;)?) => {
        $(
            #[test]
            fn $name() {
                expect($source, $input, $expected);
            }
        )+
    };
}

#[path = "m10/effects.rs"]
mod effects;
#[path = "m10/composites.rs"]
mod composites;
#[path = "m10/pipeline.rs"]
mod pipeline;
#[path = "m10/arithmetic.rs"]
mod arithmetic;
#[path = "m10/abi.rs"]
mod abi;
#[path = "m10/output.rs"]
mod output;
#[path = "m10/properties.rs"]
mod properties;
