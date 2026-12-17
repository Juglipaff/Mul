mod common;

use common::Workspace;
use std::fs;

#[test]
fn help_describes_both_positional_paths_without_requiring_files() {
    let dir = Workspace::new();
    for flag in ["--help", "-h"] {
        let output = dir.run(&[flag]);
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        let help = String::from_utf8_lossy(&output.stdout).to_lowercase();
        assert!(help.contains("mulc") && help.contains("input") && help.contains("output"), "{help}");
    }
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
}

fn reject_args(args: &[&str]) {
    let dir = Workspace::new();
    fs::write(dir.0.join("in.mul"), "halt;").unwrap();
    let output = dir.run(args);
    assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let error = String::from_utf8_lossy(&output.stderr).to_lowercase();
    assert!(!error.is_empty(), "{args:?}: missing diagnostic");
    if let Some(index) = args.iter().position(|arg| arg.is_empty()) {
        let missing = ["input", "output"][index];
        assert!(error.contains(missing), "{args:?}: {error}");
    }
    assert_eq!(fs::read(dir.0.join("in.mul")).unwrap(), b"halt;");
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}

#[test]
fn requires_paths() {
    reject_args(&[]);
}

#[test]
fn requires_output_path() {
    reject_args(&["in.mul"]);
}

#[test]
fn rejects_extra_positional_argument_before_writing() {
    reject_args(&["in.mul", "out.bin", "extra"]);
}

#[test]
fn rejects_unknown_option_before_writing() {
    reject_args(&["in.mul", "out.bin", "--unknown"]);
}

#[test]
fn accepts_dash_prefixed_paths_after_option_terminator() {
    let dir = Workspace::new();
    fs::write(dir.0.join("-source.mul"), "halt;").unwrap();
    let output = dir.run(&["--", "-source.mul", "-out.bin"]);
    assert!(output.status.success(), "{output:?}");
    assert!(dir.0.join("-out.bin").is_file());
}

#[test]
fn accepts_absolute_input_and_output_paths() {
    let dir = Workspace::new();
    let input = dir.0.join("in.mul");
    let binary = dir.0.join("out.bin");
    fs::write(&input, "halt;").unwrap();
    let output = dir.run(&[input.to_str().unwrap(), binary.to_str().unwrap()]);
    assert!(output.status.success(), "{output:?}");
    assert!(binary.is_file());
}

#[test]
fn empty_input_path_is_usage_error() {
    reject_args(&["", "out.bin"]);
}

#[test]
fn empty_output_path_is_usage_error() {
    reject_args(&["in.mul", ""]);
}

fn help_only(args: &[&str]) {
    let dir = Workspace::new();
    let output = dir.run(args);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty());
    assert!(String::from_utf8_lossy(&output.stdout).to_lowercase().contains("usage"));
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
}

#[test]
fn repeated_help_is_harmless() {
    help_only(&["--help", "--help"]);
}

#[test]
fn help_after_paths_does_not_read_or_write() {
    help_only(&["missing.mul", "out.bin", "-h"]);
}

#[test]
fn help_before_paths_does_not_read_or_write() {
    help_only(&["--help", "missing.mul", "out.bin"]);
}

fn compile_paths(input: &str, binary: &str) {
    let dir = Workspace::new();
    fs::create_dir(dir.0.join("sub")).unwrap();
    fs::write(dir.0.join(input), "halt;").unwrap();
    let output = dir.run(&[input, binary]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty() && output.stdout.is_empty(), "{output:?}");
    assert!(dir.0.join(binary).is_file());
    assert_eq!(fs::read(dir.0.join(input)).unwrap(), b"halt;");
}

#[test]
fn relative_paths_resolve_from_working_directory() {
    compile_paths("./sub/../in.mul", "sub/.././out.bin");
}

#[test]
fn special_characters_are_literal_path_components() {
    compile_paths("sub/λ $var & (1).mul", "out [42] #!.bin");
}

#[test]
fn option_terminator_makes_help_a_filename() {
    let dir = Workspace::new();
    fs::write(dir.0.join("--help"), "halt;").unwrap();
    let result = dir.run(&["--", "--help", "out.bin"]);
    assert!(result.status.success(), "{result:?}");
    assert!(dir.0.join("out.bin").is_file());
}
