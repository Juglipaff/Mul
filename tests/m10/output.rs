use super::*;
use std::io::Read;
use std::ffi::OsString;

fn names(dir: &Workspace) -> Vec<OsString> {
    let mut files: Vec<_> = fs::read_dir(&dir.0).unwrap()
        .map(|e| e.unwrap().file_name()).collect();
    files.sort();
    files
}

pub(super) fn replace(previous: &[u8], payload: &[u8]) {
    let dir = Workspace::new();
    let input = dir.0.join("main.mul");
    let output = dir.0.join("out.bin");
    let source = format!("bytes x={}; halt x;", literal(payload));
    fs::write(&input, &source).unwrap();
    fs::write(&output, previous).unwrap();
    let mut reader = fs::File::open(&output).unwrap();
    let before = names(&dir);
    mulc::compile_to_file(&input, &output).unwrap();
    let published = fs::read(&output).unwrap();
    assert_eq!(execute(&published, 0), Returned(bytes(payload)));
    let mut snapshot = vec![];
    reader.read_to_end(&mut snapshot).unwrap();
    assert_eq!(snapshot, previous);
    assert_eq!(names(&dir), before);
    assert_eq!(fs::read(input).unwrap(), source.as_bytes());
}

#[test]
fn open_readers_keep_previous_complete_binary() {
    replace(b"previous", b"new");
}

#[test]
fn replacement_does_not_rewrite_another_directory_entry() {
    let dir = Workspace::new();
    fs::write(dir.0.join("main.mul"), "halt 7;").unwrap();
    let output = dir.0.join("out.bin");
    let archive = dir.0.join("archive.bin");
    fs::write(&output, b"saved").unwrap();
    fs::hard_link(&output, &archive).unwrap();
    let before = names(&dir);
    let result = dir.run(&["main.mul", "out.bin"]);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(fs::read(archive).unwrap(), b"saved");
    assert_eq!(execute(&fs::read(output).unwrap(), 0), Returned(word(7)));
    assert_eq!(names(&dir), before);
}

#[test]
fn destination_directory_survives_publication_failure() {
    let dir = Workspace::new();
    let output = dir.0.join("out.bin");
    fs::create_dir(&output).unwrap();
    fs::write(output.join("saved"), b"original").unwrap();
    fs::write(dir.0.join("main.mul"), "halt 42;").unwrap();
    let before = names(&dir);
    let result = dir.run(&["main.mul", "out.bin"]);
    assert_eq!(result.status.code(), Some(1));
    assert_eq!(names(&dir), before);
    assert_eq!(fs::read(output.join("saved")).unwrap(), b"original");
}

#[test]
fn transitive_input_alias_is_rejected_before_replacement() {
    let dir = Workspace::new();
    fs::write(dir.0.join("main.mul"), "import a from 'a.mul'; halt a.f();").unwrap();
    fs::write(dir.0.join("a.mul"), "import b from 'b.mul'; export fn f()->uint{return b.g();}").unwrap();
    let source = "export fn g()->uint{return 7;}";
    let dependency = dir.0.join("b.mul");
    let output = dir.0.join("out.bin");
    fs::write(&dependency, source).unwrap();
    fs::hard_link(&dependency, &output).unwrap();
    let before = names(&dir);
    let result = dir.run(&["main.mul", "out.bin"]);
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("b.mul"));
    assert!(same_file::is_same_file(&output, &dependency).unwrap());
    assert_eq!(fs::read(dependency).unwrap(), source.as_bytes());
    assert_eq!(names(&dir), before);
}

#[cfg(unix)]
fn interrupted_write(previous: Option<&[u8]>) {
    let dir = Workspace::new();
    let source = format!("halt '{}';", "abcdefgh".repeat(1024));
    assert!(compile(&source).unwrap().len() > 1024);
    fs::write(dir.0.join("main.mul"), &source).unwrap();
    let output = dir.0.join("out.bin");
    if let Some(old) = previous {
        fs::write(&output, old).unwrap();
    }
    let before = names(&dir);
    let mut command = Command::new("/bin/sh");
    command.arg("-c")
        .arg(r#"ulimit -c 0 && trap "" XFSZ && ulimit -f 1 || exit 90
                exec "$1" main.mul out.bin"#)
        .arg("m10").arg(env!("CARGO_BIN_EXE_mulc"));
    let result = isolated(&dir, command);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(error.contains("out.bin"), "{error}");
    assert!(result.stdout.is_empty());
    match previous {
        Some(old) => assert_eq!(fs::read(output).unwrap(), old),
        None => assert!(!output.try_exists().unwrap()),
    }
    assert_eq!(names(&dir), before);
    assert_eq!(fs::read(dir.0.join("main.mul")).unwrap(), source.as_bytes());
}

#[cfg(unix)]
#[test]
fn short_write_keeps_existing_binary_intact() {
    interrupted_write(Some(b"last good binary"));
}

#[cfg(unix)]
#[test]
fn short_write_never_publishes_incomplete_new_binary() {
    interrupted_write(None);
}
