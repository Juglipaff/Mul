mod common;
#[path = "m11/support.rs"]
mod support;

mod runtime {
    include!("codegen/runtime.rs");
    include!("m16/observe.rs");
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

#[path = "m21/inference.rs"]
mod f9;
#[path = "m21/statements.rs"]
mod f10;
#[path = "m21/diagnostics.rs"]
mod f11;
