mod common;

use common::Workspace;
use std::fs;

#[test]
fn reads_utf8_source_and_creates_only_requested_output() {
    let dir = Workspace::new();
    let source = "// café 世界\r\nhalt 42;\n";
    fs::create_dir(dir.0.join("build dir")).unwrap();
    fs::write(dir.0.join("мой файл.mul"), source).unwrap();
    let output = dir.run(&["мой файл.mul", "build dir/мой файл.bin"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fs::read(dir.0.join("мой файл.mul")).unwrap(), source.as_bytes());
    assert!(dir.0.join("build dir/мой файл.bin").is_file());
    assert_eq!(fs::read_dir(dir.0.join("build dir")).unwrap().count(), 1);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
}

#[test]
fn replacing_a_longer_file_leaves_no_stale_bytes() {
    let dir = Workspace::new();
    fs::write(dir.0.join("in.mul"), "halt;").unwrap();
    fs::write(dir.0.join("out.bin"), [0xff; 4096]).unwrap();
    for name in ["fresh.bin", "out.bin"] {
        let output = dir.run(&["in.mul", name]);
        assert!(output.status.success(), "{output:?}");
    }
    let fresh = fs::read(dir.0.join("fresh.bin")).unwrap();
    assert!(fresh.len() < 4096);
    assert_eq!(fs::read(dir.0.join("out.bin")).unwrap(), fresh);
}

fn expect_io_error(dir: &Workspace, input: &str, output: &str, path: &str) {
    let result = dir.run(&[input, output]);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(result.stdout.is_empty());
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(error.contains(path), "missing path {path:?} in {error:?}");
}

#[test]
fn missing_input_does_not_create_output() {
    let dir = Workspace::new();
    expect_io_error(&dir, "missing.mul", "out.bin", "missing.mul");
    assert!(!dir.0.join("out.bin").exists());
}

#[test]
fn directory_as_input_preserves_previous_binary() {
    let dir = Workspace::new();
    fs::create_dir(dir.0.join("source.mul")).unwrap();
    fs::write(dir.0.join("out.bin"), b"previous").unwrap();
    expect_io_error(&dir, "source.mul", "out.bin", "source.mul");
    assert_eq!(fs::read(dir.0.join("out.bin")).unwrap(), b"previous");
}

#[test]
fn invalid_utf8_preserves_previous_binary() {
    let dir = Workspace::new();
    fs::write(dir.0.join("bad.mul"), b"// \xff\nhalt;").unwrap();
    fs::write(dir.0.join("out.bin"), b"previous").unwrap();
    expect_io_error(&dir, "bad.mul", "out.bin", "bad.mul");
    assert_eq!(fs::read(dir.0.join("out.bin")).unwrap(), b"previous");
}

#[test]
fn directory_as_output_reports_destination_and_preserves_source() {
    let dir = Workspace::new();
    fs::write(dir.0.join("in.mul"), "halt;").unwrap();
    fs::create_dir(dir.0.join("out.bin")).unwrap();
    expect_io_error(&dir, "in.mul", "out.bin", "out.bin");
    assert!(dir.0.join("out.bin").is_dir());
    assert_eq!(fs::read(dir.0.join("in.mul")).unwrap(), b"halt;");
}

#[test]
fn output_below_regular_file_reports_unwritable_path() {
    let dir = Workspace::new();
    fs::write(dir.0.join("in.mul"), "halt;").unwrap();
    fs::write(dir.0.join("blocked"), b"keep").unwrap();
    expect_io_error(&dir, "in.mul", "blocked/out.bin", "out.bin");
    assert_eq!(fs::read(dir.0.join("blocked")).unwrap(), b"keep");
}

fn accepts_source(source: &str) {
    let dir = Workspace::new();
    fs::write(dir.0.join("in.mul"), source).unwrap();
    let result = dir.run(&["in.mul", "out.bin"]);
    assert!(result.status.success(), "{result:?}");
    assert!(dir.0.join("out.bin").is_file());
    assert_eq!(fs::read(dir.0.join("in.mul")).unwrap(), source.as_bytes());
}

#[test]
fn empty_file_is_a_program() {
    accepts_source("");
}

#[test]
fn whitespace_only_file_is_a_program() {
    accepts_source(" \t\r\n\n");
}

#[test]
fn comment_only_file_is_a_program() {
    accepts_source("/* blank */\n// end");
}

#[test]
fn trailing_newline_is_optional() {
    accepts_source("halt;");
}

#[test]
fn large_source_crosses_read_buffer_boundaries() {
    accepts_source(&format!("{}halt;", "// 🦀\n".repeat(150_000)));
}

#[test]
fn missing_parent_reports_destination() {
    let dir = Workspace::new();
    fs::write(dir.0.join("in.mul"), "halt;").unwrap();
    expect_io_error(&dir, "in.mul", "missing/out.bin", "out.bin");
    assert!(!dir.0.join("missing").exists());
}

#[test]
fn missing_input_preserves_existing_output() {
    let dir = Workspace::new();
    fs::write(dir.0.join("out.bin"), b"old").unwrap();
    expect_io_error(&dir, "missing.mul", "out.bin", "missing.mul");
    assert_eq!(fs::read(dir.0.join("out.bin")).unwrap(), b"old");
}

#[cfg(unix)]
fn readonly(dir: &Workspace, name: &str, bytes: &[u8]) {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.0.join(name);
    fs::write(&path, bytes).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o444)).unwrap();
}

#[cfg(unix)]
#[test]
fn readonly_input_can_be_compiled() {
    let dir = Workspace::new();
    readonly(&dir, "in.mul", b"halt;");
    let result = dir.run(&["in.mul", "out.bin"]);
    assert!(result.status.success(), "{result:?}");
    assert!(dir.0.join("out.bin").is_file());
}

#[cfg(unix)]
#[test]
fn readonly_output_is_preserved() {
    let dir = Workspace::new();
    fs::write(dir.0.join("in.mul"), "halt;").unwrap();
    readonly(&dir, "out.bin", b"old");
    expect_io_error(&dir, "in.mul", "out.bin", "out.bin");
    assert_eq!(fs::read(dir.0.join("out.bin")).unwrap(), b"old");
}

fn reject_alias(dir: &Workspace, input: &str, output: &str) {
    let result = dir.run(&[input, output]);
    assert_eq!(fs::read(dir.0.join("in.mul")).unwrap(), b"halt;", "source was overwritten");
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(!result.stderr.is_empty() && result.stdout.is_empty());
}

#[test]
fn same_path_cannot_overwrite_source() {
    let dir = Workspace::new();
    fs::write(dir.0.join("in.mul"), "halt;").unwrap();
    reject_alias(&dir, "in.mul", "in.mul");
}

#[test]
fn normalized_output_cannot_overwrite_source() {
    let dir = Workspace::new();
    fs::write(dir.0.join("in.mul"), "halt;").unwrap();
    reject_alias(&dir, "in.mul", "./in.mul");
}

#[cfg(unix)]
#[test]
fn output_symlink_cannot_overwrite_source() {
    let dir = Workspace::new();
    fs::write(dir.0.join("in.mul"), "halt;").unwrap();
    std::os::unix::fs::symlink("in.mul", dir.0.join("out.bin")).unwrap();
    reject_alias(&dir, "in.mul", "out.bin");
}

#[cfg(unix)]
#[test]
fn input_symlink_cannot_hide_same_destination() {
    let dir = Workspace::new();
    fs::write(dir.0.join("in.mul"), "halt;").unwrap();
    std::os::unix::fs::symlink("in.mul", dir.0.join("source.mul")).unwrap();
    reject_alias(&dir, "source.mul", "in.mul");
}

#[test]
fn hard_link_cannot_overwrite_source() {
    let dir = Workspace::new();
    fs::write(dir.0.join("in.mul"), "halt;").unwrap();
    fs::hard_link(dir.0.join("in.mul"), dir.0.join("out.bin")).unwrap();
    reject_alias(&dir, "in.mul", "out.bin");
}
