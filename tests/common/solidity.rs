use serde_json::Value;
use std::{path::Path, process::Command};

pub fn compile(script: &str, extra: &[&str]) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(script);
    let out = Command::new("node").arg(&path).output()
        .unwrap_or_else(|e| panic!("Solidity fixture {script} requires Node.js: {e}"));
    assert!(out.status.success(), "Solidity fixture {script} failed ({}): {}",
        out.status, String::from_utf8_lossy(&out.stderr));
    let artifacts: Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("Solidity fixture {script} returned invalid JSON: {e}"));
    for name in ["Multicall4V1", "Asset", "Router", "Book"].into_iter().chain(extra.iter().copied()) {
        bytecode(&artifacts, name);
        if matches!(name, "Asset" | "Router" | "Book") {
            assert!(artifacts[name]["abi"].is_array(), "Solidity fixture {script}: contract {name} missing ABI");
        }
    }
    artifacts
}

pub fn bytecode<'a>(artifacts: &'a Value, name: &str) -> &'a str {
    let code = artifacts[name]["evm"]["bytecode"]["object"].as_str()
        .unwrap_or_else(|| panic!("Solidity fixture missing contract {name} or evm.bytecode.object"));
    let code = code.strip_prefix("0x").unwrap_or(code);
    assert!(!code.is_empty(), "Solidity fixture contract {name} has empty bytecode");
    assert!(code.len() % 2 == 0 && code.bytes().all(|b| b.is_ascii_hexdigit()),
        "Solidity fixture contract {name} has invalid hex bytecode");
    code
}
