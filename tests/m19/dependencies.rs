use serde_json::Value;
use std::{env, fs, path::{Path, PathBuf}, process::{Command, Output}, sync::OnceLock};
use tempfile::tempdir;

const M12: &str = "tests/m12/compile.cjs";
const M13: &str = "benches/m13/compile.cjs";
const ROOT: &str = "MUL_MULTICALL4_ROOT";
const SOLJSON: &str = "soljson-v0.8.36+commit.8a079791.js";

fn compiler(script: &str) -> Command {
    let mut cmd = Command::new("node");
    cmd.arg(Path::new(env!("CARGO_MANIFEST_DIR")).join(script));
    cmd
}

pub(super) fn artifacts(script: &str) -> &'static Value {
    static CHAIN: OnceLock<Value> = OnceLock::new();
    static BENCH: OnceLock<Value> = OnceLock::new();
    let cell = match script { M12 => &CHAIN, M13 => &BENCH, _ => panic!("unknown fixture {script}") };
    cell.get_or_init(|| {
        let cwd = tempdir().unwrap();
        let result = compiler(script).current_dir(cwd.path()).output().expect("Node.js required");
        assert!(result.status.success(), "{script}: {}",String::from_utf8_lossy(&result.stderr));
        serde_json::from_slice(&result.stdout).expect("fixture must emit one JSON object")
    })
}

#[test]
fn independent_compilers_agree_on_fixture_interfaces_and_solidity_version() {
    let chain = artifacts(M12);
    let bench = artifacts(M13);
    for name in ["Multicall4V1", "Asset", "Router", "Book", "Runner"] {
        let contracts = if name == "Runner" { vec![bench] } else { vec![chain,bench] };
        for contracts in contracts {
            let object = contracts[name]["evm"]["bytecode"]["object"].as_str().expect(name);
            let code = revm::primitives::hex::decode(object).unwrap();
            let end = code.len();
            let size = u16::from_be_bytes(code[end-2..].try_into().unwrap()) as usize;
            let metadata = &code[end-2-size..end-2];
            assert!(metadata.windows(9).any(|w| w == b"\x64solc\x43\x00\x08\x24"),
                "{name}: expected Solidity 0.8.36 metadata");
        }
        if matches!(name, "Asset" | "Router" | "Book") {
            assert!(!bench[name]["abi"].as_array().unwrap().is_empty());
            assert_eq!(chain[name]["abi"],bench[name]["abi"],"{name}");
        }
    }
}

#[test]
fn isolated_probe() {
    match env::var("MUL_M19_PROBE").as_deref() {
        Ok("benchmark") => crate::m19_benchmark::run(),
        Ok("chain") => crate::chain::scenario(|c| {
            assert_eq!(c.simulate(&c.compile("halt;"), 0), Ok(vec![]));
        }),
        Ok("runtime") | Err(_) => {
            let bytes = mulc::compile("halt 1;").unwrap();
            assert_eq!(crate::runtime::execute(&bytes,0),crate::runtime::Outcome::Returned(crate::chain::word(1)));
        }
        Ok(other) => panic!("unknown M19 probe {other}"),
    }
}

fn probe(kind: &str) -> Command {
    let mut command = Command::new(env::current_exe().unwrap());
    command.args(["--exact","m19_dependencies::isolated_probe","--nocapture","--test-threads=1"])
        .env("MUL_M19_PROBE",kind).env("M13_FILTER","identity").env("RUST_BACKTRACE","0");
    command
}

fn failure(out: Output, required: &[&str]) {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let summary: String = stderr.chars().take(1600).collect();
    assert!(out.status.code().is_some() && !out.status.success(), "expected explicit failure: {summary}");
    let diagnostic = stderr.to_lowercase();
    for term in required {
        assert!(diagnostic.contains(&term.to_lowercase()), "missing {term:?}: {summary}");
    }
}

pub(super) fn report(filter: &str) -> Value {
    let dir = tempdir().unwrap();
    let result = probe("benchmark").env("M13_FILTER",filter).current_dir(dir.path()).output().unwrap();
    assert!(result.status.success(),"{}",String::from_utf8_lossy(&result.stderr));
    let stdout = String::from_utf8(result.stdout).unwrap();
    let start = stdout.find('{').expect("missing M13 JSON report");
    let mut stream = serde_json::Deserializer::from_str(&stdout[start..]).into_iter::<Value>();
    let report = stream.next().unwrap().unwrap();
    assert!(!stdout[start+stream.byte_offset()..].contains('{'),"multiple reports");
    report
}

#[test]
fn empty_selection_is_not_a_successful_benchmark() {
    failure(probe("benchmark").env("M13_FILTER","M19-no-such-case").output().unwrap(),
        &["no workloads","M19-no-such-case"]);
}

#[test]
fn missing_node_names_prerequisite_for_both_consumers() {
    let empty = tempdir().unwrap();
    for kind in ["chain","benchmark"] {
        failure(probe(kind).env("PATH",empty.path()).output().unwrap(),&["node"]);
    }
}

#[cfg(unix)]
fn with_node_only() -> tempfile::TempDir {
    let dir = tempdir().unwrap();
    let node = env::split_paths(&env::var_os("PATH").unwrap()).map(|dir| dir.join("node"))
        .find(|p| p.is_file()).expect("Node.js required");
    std::os::unix::fs::symlink(node.canonicalize().unwrap(),dir.path().join("node")).unwrap();
    dir
}

#[cfg(unix)]
#[test]
fn missing_anvil_is_explicit_for_chain_but_not_required_by_revm() {
    let dir = with_node_only();
    failure(probe("chain").env("PATH",dir.path()).output().unwrap(),&["anvil"]);
    for kind in ["runtime","benchmark"] {
        let result = probe(kind).env("PATH",dir.path()).output().unwrap();
        assert!(result.status.success(),"{kind}: {}",String::from_utf8_lossy(&result.stderr));
        assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
    }
}

#[cfg(unix)]
fn fake_node(script: &str) -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempdir().unwrap();
    let node = dir.path().join("node");
    fs::write(&node,format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(node,fs::Permissions::from_mode(0o700)).unwrap();
    dir
}

#[cfg(unix)]
#[test]
fn failing_compiler_keeps_original_stderr_even_with_json_on_stdout() {
    let dir = fake_node("echo '{}'; echo 'M19 compiler failure' >&2; exit 17");
    for kind in ["chain","benchmark"] {
        failure(probe(kind).env("PATH",dir.path()).output().unwrap(), &["M19 compiler failure"]);
    }
}

#[cfg(unix)]
#[test]
fn malformed_compiler_output_identifies_fixture_stage_and_format() {
    let dir = fake_node("echo 'not json'");
    for kind in ["benchmark","chain"] {
        failure(probe(kind).env("PATH",dir.path()).output().unwrap(),&["fixture","json"]);
    }
}

#[cfg(unix)]
#[test]
fn missing_contract_is_reported_by_name_before_deployment() {
    let dir = fake_node("echo '{}'");
    for kind in ["benchmark","chain"] {
        let out = probe(kind).env("PATH",dir.path()).output().unwrap();
        let diagnostic = String::from_utf8_lossy(&out.stderr);
        assert!(["Asset","Router","Book","Multicall4V1","Runner"].iter()
            .any(|name| diagnostic.contains(*name)), "missing contract name: {diagnostic}");
        failure(out, &["contract"]);
    }
}

#[test]
fn missing_soljson_in_explicit_checkout_never_falls_back_to_sibling() {
    let dir = tempdir().unwrap();
    for script in [M12,M13] {
        failure(compiler(script).env(ROOT,dir.path()).output().unwrap(),
            &[SOLJSON,dir.path().file_name().unwrap().to_str().unwrap()]);
    }
}

#[test]
fn explicit_checkout_is_used_even_if_its_runtime_is_missing() {
    let dir = tempdir().unwrap();
    failure(probe("runtime").env(ROOT,dir.path()).output().unwrap(),
        &["Multicall4V1.json",dir.path().file_name().unwrap().to_str().unwrap()]);
}

fn fixture_path(dir: &Path) -> PathBuf {
    dir.join("out/Multicall4V1.sol/Multicall4V1.json")
}

#[test]
fn invalid_runtime_artifacts_name_path_and_reason() {
    let dir = tempdir().unwrap();
    let path = fixture_path(dir.path());
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    for (data,reason) in [
        ("{","json"),
        ("{}","deployedBytecode"),
        (r#"{"deployedBytecode":{"object":"0x"}}"#,"empty"),
        (r#"{"deployedBytecode":{"object":"0xgg"}}"#,"hex"),
    ] {
        fs::write(&path,data).unwrap();
        failure(probe("runtime").env(ROOT,dir.path()).output().unwrap(),&["Multicall4V1.json",reason]);
    }
}

fn checkout() -> PathBuf {
    env::var_os(ROOT).map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../multicall4"))
}

#[cfg(unix)]
#[test]
fn checkout_missing_contract_sources_names_the_missing_source() {
    let dir = tempdir().unwrap();
    std::os::unix::fs::symlink(checkout().join(SOLJSON).canonicalize().unwrap(),
        dir.path().join(SOLJSON)).unwrap();
    for script in [M12,M13] {
        failure(compiler(script).env(ROOT,dir.path()).output().unwrap(), &["Multicall4V1.sol"]);
    }
}

#[cfg(unix)]
#[test]
fn missing_openzeppelin_submodule_is_identifiable_for_both_compilers() {
    let dir = tempdir().unwrap();
    for name in [SOLJSON,"src"] {
        std::os::unix::fs::symlink(checkout().join(name).canonicalize().unwrap(),
            dir.path().join(name)).unwrap();
    }
    for script in [M12,M13] {
        failure(compiler(script).env(ROOT,dir.path()).output().unwrap(), &["openzeppelin"]);
    }
}

#[test]
fn relocated_runtime_needs_neither_anvil_nor_solidity_sources() {
    let root = checkout();
    let dir = tempfile::Builder::new().prefix("M19 checkout with spaces ").tempdir().unwrap();
    let target = fixture_path(dir.path());
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::copy(fixture_path(&root),target).unwrap();
    let result = probe("runtime").env(ROOT,dir.path()).env("PATH",dir.path())
        .current_dir(dir.path()).output().unwrap();
    assert!(result.status.success(),"{result:?}");
    assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
}
