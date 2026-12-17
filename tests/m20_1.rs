mod common;
#[allow(dead_code)]
#[path = "m12/chain.rs"]
mod chain;

mod runtime {
    include!("codegen/runtime.rs");
    include!("m16/observe.rs");
}

use common::Workspace;
use ethabi::{Token, encode};
use revm::primitives::hex;
use sha3::{Digest, Keccak256};
use std::{fs, path::{Path, PathBuf}, sync::OnceLock};

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples")
}

fn snapshots() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/m20_1/snapshots")
}

fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn library(root: &Path, name: &str) -> Vec<u8> {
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

macro_rules! catalog {
    ($($name:ident => [$($dep:literal),*]),+ $(,)?) => {
        const NAMES: &[&str] = &[$(stringify!($name)),+];

        $(
            fn $name() -> &'static [u8] {
                static CODE: OnceLock<Vec<u8>> = OnceLock::new();
                CODE.get_or_init(|| library(&examples(), stringify!($name)))
            }

            mod $name {
                #[test]
                fn portable_cli_and_library_output() {
                    super::portable(stringify!($name), &[$($dep),*], super::$name());
                }

                #[test]
                fn exact_v1_bytecode() {
                    let expected = super::golden(stringify!($name));
                    assert_eq!(super::$name(), expected.as_slice(), "{}", stringify!($name));
                }
            }
        )+
    };
}

catalog! {
    empty => [],
    answer => [],
    hello => [],
    rejected => [],
    value => [],
    sender => [],
    chain_id => [],
    affine => [],
    fibonacci => [],
    factorial => [],
    hash_suffix => [],
    checked_add => ["lib/math.mul"],
    orders => [],
    transfer => ["abi/ERC20.json"],
    atomic => [],
}

fn golden(name: &str) -> Vec<u8> {
    let file = snapshots().join(format!("{name}.hex"));
    let data = read(&file);
    let text = std::str::from_utf8(&data).expect("snapshot must contain ASCII hex").trim();
    assert!(!text.is_empty() && text.bytes().all(|b| b.is_ascii_hexdigit()), "{}", file.display());
    hex::decode(text).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

fn portable(name: &str, deps: &[&str], expected: &[u8]) {
    let dir = Workspace::new();
    let root = dir.0.join("Mul examples λ");
    fs::create_dir(&root).unwrap();
    let file = format!("{name}.mul");
    let source = String::from_utf8(read(&examples().join(&file))).unwrap();
    assert!(!source.trim().is_empty(), "{name} missing source");
    fs::write(root.join(&file), &source).unwrap();
    for dep in deps {
        let target = root.join(dep);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, read(&examples().join(dep))).unwrap();
    }
    if deps.is_empty() {
        assert_eq!(mulc::compile(&source).unwrap(), expected, "{name}");
    }
    assert_eq!(library(&root, name), expected, "{name}");
    let input = format!("Mul examples λ/{file}");
    for args in [
        vec![input.as_str(), "plain.bin"],
        vec!["--import-root", "Mul examples λ", input.as_str(), "restricted.bin"],
    ] {
        let result = dir.run(&args);
        assert!(result.status.success(), "{name}: {}", String::from_utf8_lossy(&result.stderr));
        assert_eq!(read(&dir.0.join(*args.last().unwrap())), expected, "{name}");
    }
}

fn inventory(root: &Path, extension: &str) -> Vec<String> {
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

#[test]
fn every_top_level_program_has_a_catalog_entry() {
    let mut names = NAMES.to_vec();
    names.sort();
    assert_eq!(inventory(&examples(), "mul"), names);
}

#[test]
fn every_catalog_entry_has_one_snapshot_and_no_orphans() {
    let mut names = NAMES.to_vec();
    names.sort();
    assert_eq!(inventory(&snapshots(), "hex"), names);
}

fn missing_dependency(name: &str, dep: &str) {
    let dir = Workspace::new();
    let file = format!("{name}.mul");
    fs::write(dir.0.join(&file), read(&examples().join(&file))).unwrap();
    fs::write(dir.0.join("out.bin"), b"previous").unwrap();
    let out = dir.run(&["--import-root", ".", &file, "out.bin"]);
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && error.contains(dep), "{name}: {error}");
    assert_eq!(read(&dir.0.join("out.bin")), b"previous");
}

#[test]
fn checked_add_requires_its_math_module() {
    missing_dependency("checked_add", "math.mul");
}

#[test]
fn transfer_requires_its_abi() {
    missing_dependency("transfer", "ERC20.json");
}

#[path = "m20_1/behavior.rs"]
mod behavior;
#[path = "m20_1/effects.rs"]
mod effects;
