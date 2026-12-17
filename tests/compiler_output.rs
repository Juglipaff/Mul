mod common;

use common::Workspace;
use std::fs;

fn binary(source: &str) -> Vec<u8> {
    let dir = Workspace::new();
    fs::write(dir.0.join("in.mul"), source).unwrap();
    let output = dir.run(&["in.mul", "out.bin"]);
    assert!(output.status.success(), "{output:?}");
    fs::read(dir.0.join("out.bin")).unwrap()
}

#[test]
fn changing_the_return_value_changes_the_binary() {
    assert_ne!(binary("halt 1;"), binary("halt 2;"));
}

const EMPTY_RETURN: &[u8] = &[0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 2];
const EMPTY_REVERT: &[u8] = &[0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 3];
const RETURN_42: &[u8] = &[
    0, 0, 0, 0, 32,
    0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 42,
    0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 32, 2,
];

#[test]
fn explicit_halt_emits_v1_empty_return() {
    assert_eq!(binary("halt;"), EMPTY_RETURN);
}

#[test]
fn explicit_revert_emits_v1_empty_revert() {
    assert_eq!(binary("revert;"), EMPTY_REVERT);
}

#[test]
fn utf8_source_emits_v1_return_of_big_endian_uint256() {
    assert_eq!(binary("// café 世界\r\nhalt 42;\n"), RETURN_42);
}

#[test]
fn repeat_compilation_is_deterministic_across_processes() {
    let first = binary("halt 42;");
    assert_eq!(first, binary("halt 42;"));
    assert!(!first.is_empty());
}

#[test]
fn crlf_and_lf_produce_identical_programs() {
    let lf = binary("// input\nhalt 42;\n");
    assert_eq!(lf, binary("// input\r\nhalt 42;\r\n"));
    assert!(!lf.is_empty());
}

#[test]
fn leading_utf8_bom_does_not_change_program() {
    let plain = binary("halt 42;");
    assert_eq!(plain, binary("\u{feff}halt 42;"));
    assert!(!plain.is_empty());
}

macro_rules! rejects_source {
    ($($name:ident: $source:expr),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                let dir = Workspace::new();
                fs::write(dir.0.join("bad.mul"), $source).unwrap();
                fs::write(dir.0.join("old.bin"), b"previous").unwrap();
                let fresh = dir.run(&["bad.mul", "new.bin"]);
                let existing = dir.run(&["bad.mul", "old.bin"]);
                let preserved = fs::read(dir.0.join("old.bin")).unwrap();
                assert_eq!(
                    (dir.0.join("new.bin").exists(), preserved.as_slice()),
                    (false, b"previous".as_slice())
                );
                for output in [fresh, existing] {
                    assert_eq!(output.status.code(), Some(1), "{output:?}");
                    assert!(!output.stderr.is_empty() && output.stdout.is_empty());
                }
            }
        )+
    };
}

rejects_source! {
    lexical_error_after_valid_statement_preserves_output: "halt; @",
    unclosed_comment_preserves_output: "/* unfinished",
    syntax_error_preserves_output: "halt (42;",
    type_error_preserves_output: "bool flag = 42;",
    unresolved_name_preserves_output: "halt unknownVariable;",
    missing_import_preserves_output: "import token from \"missing.json\";",
    invalid_utf8_preserves_output: b"\xff",
    large_file_error_at_eof_preserves_output: format!("{}@", "// abc\n".repeat(150_000)),
}

#[path = "codegen/runtime.rs"]
mod runtime;
#[path = "compiler_output/programs.rs"]
mod programs;
#[path = "compiler_output/imports.rs"]
mod imports;
#[path = "compiler_output/diagnostics.rs"]
mod diagnostics;
#[path = "compiler_output/properties.rs"]
mod properties;

use runtime::{execute, Outcome, Outcome::{Returned, Reverted}};

fn word(n: u128) -> Vec<u8> {
    let mut output = vec![0; 16];
    output.extend(n.to_be_bytes());
    output
}

fn bytes(payload: &[u8]) -> Vec<u8> {
    let mut output = u32::try_from(payload.len()).unwrap().to_le_bytes().to_vec();
    output.extend(payload);
    output
}

fn library(source: &str) -> Vec<u8> {
    let code = mulc::compile(source).unwrap_or_else(|e| panic!("rejected {source:?}: {e:#}"));
    assert!(!code.is_empty(), "missing program for {source:?}");
    code
}

fn write(dir: &Workspace, path: &str, data: impl AsRef<[u8]>) {
    let path = dir.0.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn compile_file(dir: &Workspace, input: &str, output: &str) -> Vec<u8> {
    let before = fs::read(dir.0.join(input)).unwrap();
    let result = dir.run(&[input, output]);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert!(result.stdout.is_empty() && result.stderr.is_empty(), "{result:?}");
    assert_eq!(fs::read(dir.0.join(input)).unwrap(), before);
    let code = fs::read(dir.0.join(output)).unwrap();
    assert!(!code.is_empty(), "missing output for {input}");
    code
}

fn failure(dir: &Workspace, input: &str, output: &str) -> String {
    let result = dir.run(&[input, output]);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(result.stdout.is_empty(), "{result:?}");
    let message = String::from_utf8(result.stderr).unwrap();
    assert!(!message.trim().is_empty(), "missing compilation diagnostic");
    message
}

fn rejects_file(dir: &Workspace, input: &str) -> String {
    let before = fs::read(dir.0.join(input)).unwrap();
    let previous = b"\0\xfe\xfflast successful build\n";
    write(dir, "previous.bin", previous);
    let message = failure(dir, input, "fresh.bin");
    assert!(!dir.0.join("fresh.bin").try_exists().unwrap());
    failure(dir, input, "previous.bin");
    assert_eq!(fs::read(dir.0.join("previous.bin")).unwrap(), previous);
    assert_eq!(fs::read(dir.0.join(input)).unwrap(), before);
    message
}

fn check_program(source: &str, value: u128, expected: Outcome) {
    let code = library(source);
    let cli = binary(source);
    assert_eq!(cli, code, "CLI and library differ for {source:?}");
    assert_eq!(execute(&code, value), expected, "{source:?}");
}
