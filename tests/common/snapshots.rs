use super::common::Workspace;
use revm::primitives::hex;
use std::{fs, path::{Path, PathBuf}};

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bytecode")
}

pub fn snapshots() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots")
}

pub fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

pub fn library(root: &Path, name: &str) -> Vec<u8> {
    let dir = Workspace::new();
    let entry = root.join(format!("{name}.mul"));
    let out = dir.0.join("output.bin");
    mulc::SourcePolicy {
        import_root: Some(root.to_owned()),
        ..Default::default()
    }.compile_to_file(&entry, &out).unwrap_or_else(|e| panic!("{}: {e:#}", entry.display()));
    let code = read(&out);
    assert!(!code.is_empty(), "{name} emitted empty bytecode");
    code
}

pub fn inventory(root: &Path, extension: &str) -> Vec<String> {
    let mut names = Vec::new();
    for entry in fs::read_dir(root).unwrap_or_else(|e| panic!("{}: {e}", root.display())) {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == extension) {
            names.push(path.file_stem().unwrap().to_str().unwrap().to_owned());
        }
    }
    names.sort();
    names
}

fn golden(name: &str) -> Vec<u8> {
    let file = snapshots().join(format!("{name}.hex"));
    let data = read(&file);
    let text = std::str::from_utf8(&data).expect("snapshot must contain ASCII hex").trim();
    assert!(!text.is_empty() && text.bytes().all(|b| b.is_ascii_hexdigit()), "{}", file.display());
    hex::decode(text).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

pub fn assert_code(name: &str, actual: &[u8]) {
    let expected = golden(name);
    if expected == actual {
        return;
    }
    let offset = expected.iter().zip(actual).take_while(|(a,b)| a == b).count();
    let start = offset.saturating_sub(8);
    let context = |code: &[u8]| hex::encode(&code[start..code.len().min(offset + 16)]);
    panic!(
        "{name}: first byte difference at {offset:#x}\n--- expected ({} bytes)\n+++ actual ({} bytes)\n@@ {start:#x} @@\n-{}\n+{}",
        expected.len(), actual.len(), context(&expected), context(actual)
    );
}
