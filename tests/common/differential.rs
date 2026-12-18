use super::*;
use proptest::test_runner::{RngSeed, TestCaseError, TestError, TestRunner};
use revm::primitives::hex;
use sha3::{Digest, Keccak256};
use std::{collections::BTreeMap, env, fs, path::Path, process::Command};

const CORPUS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/regressions");

pub fn word(n: u128) -> Vec<u8> {
    [vec![0; 16], n.to_be_bytes().to_vec()].concat()
}

pub fn framed(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(), data.to_vec()].concat()
}

pub fn literal(data: &[u8]) -> String {
    format!("0x{}", hex::encode(data))
}

pub fn example(source: impl AsRef<str>, value: u64, revert: bool, payload: Vec<u8>) -> Json {
    json!({"source":source.as_ref(),"value":value,"revert":revert,
        "payload":hex::encode(payload),"imports":{},"calls":[]})
}

fn differential(case: &Json) {
    let source = case["source"].as_str().unwrap();
    let files: BTreeMap<String, String> = serde_json::from_value(case["imports"].clone()).unwrap();
    let ast = parser::parse(&lexer::lex(source).unwrap(), source.len()).unwrap();
    let typed = mulc::sema::analyze(&ast, "main.mul", &files).expect("generated well-typed source");
    let optimized = mulc::codegen::generate_typed(&typed).expect("optimized emission");
    let raw = sema::analyze(&ast, "main.mul", &files).expect("reference analysis");
    let reference = codegen::before_passes(raw).expect("pre-pass emission");
    let value = case["value"].as_u64().unwrap();
    let expected = runtime::model(case);
    let (actual, gas) = runtime::observe(&optimized, value);
    let (baseline, reference_gas) = runtime::observe(&reference, value);
    eprintln!("optimized gas={gas}, pre-pass gas={reference_gas}");
    assert_eq!(actual, baseline, "optimized and pre-pass behavior differ");
    assert_eq!(actual, expected, "both emitters disagree with independent model");
}

#[test]
fn worker() {
    if let Some(path) = env::var_os("MUL_FUZZ_INPUT") {
        let case = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        differential(&case);
    } else {
        differential(&example("uint x=callvalue();uint unused=x+1;halt x;", 7, false, word(7)));
    }
}

fn limited(binary: &Path) -> Command {
    let mut cmd = Command::new("python3");
    cmd.args(["-I", "-c", include_str!("limits.py")]).arg(binary);
    cmd
}

fn worker_slot() -> std::io::Result<fs::File> {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let binary = env::current_exe()?;
    let open = |index| {
        fs::File::options().read(true).write(true).create(true).truncate(false)
            .open(binary.with_file_name(format!(".mul-fuzz-{index}.lock")))
    };
    let index = NEXT.fetch_add(1, Ordering::Relaxed) % 2;
    let first = open(index)?;
    match first.try_lock() {
        Ok(()) => return Ok(first),
        Err(fs::TryLockError::WouldBlock) => (),
        Err(fs::TryLockError::Error(error)) => return Err(error),
    }
    let other = open(1 - index)?;
    other.lock()?;
    Ok(other)
}

pub fn check(case: &Json) {
    let dir = tempfile::tempdir().unwrap();
    let cli = case.get("cli").is_some();
    let mut cmd = if cli {
        let main = hex::decode(case["cli"].as_str().unwrap()).unwrap();
        fs::write(dir.path().join("main.mul"), main).unwrap();
        for (name, text) in case["files"].as_object().unwrap() {
            assert!(name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.'));
            assert!(name.ends_with(".mul") || name.ends_with(".json"));
            fs::write(dir.path().join(name), text.as_str().unwrap()).unwrap();
        }
        fs::write(dir.path().join("out.bin"), b"previous").unwrap();
        let mut cmd = limited(Path::new(env!("CARGO_BIN_EXE_mulc")));
        cmd.current_dir(dir.path()).args(["--import-root", ".", "main.mul", "out.bin"]);
        cmd
    } else {
        let input = dir.path().join("case.json");
        fs::write(&input, serde_json::to_vec(case).unwrap()).unwrap();
        let mut cmd = limited(&env::current_exe().unwrap());
        cmd.args(["--exact", "harness::worker", "--nocapture"])
            .env("MUL_FUZZ_INPUT", input).env("RUST_MIN_STACK", "4194304");
        cmd
    };
    let run = {
        let _slot = worker_slot().expect("reserve a differential worker slot");
        cmd.env("RUST_BACKTRACE", "0").output().expect("launch fuzzing child with Python 3")
    };
    let err = String::from_utf8_lossy(&run.stderr);
    let (diagnostic, timing) = err.rsplit_once("\nworker: ")
        .unwrap_or_else(|| panic!("missing worker status ({:?}): {err}", run.status));
    let summary = format!("{}\nworker: {timing}", diagnostic.chars().take(2000).collect::<String>());
    if !cli {
        assert!(run.status.success(), "worker {:?}: {summary}", run.status);
        assert!(err.contains("pre-pass gas="), "worker did not execute: {summary}");
        return;
    }
    let output = fs::read(dir.path().join("out.bin")).unwrap();
    let policy = case["expect"].as_str().unwrap();
    match run.status.code() {
        Some(0) => {
            assert_ne!(policy, "reject", "invalid input accepted: {summary}");
            assert!(!output.is_empty() && output != b"previous", "{summary}");
            if let Some(n) = case["answer"].as_u64() {
                assert_eq!(runtime::execute(&output, 7), runtime::Outcome::Returned(word(n.into())), "{summary}");
            }
        }
        Some(1) => {
            assert_ne!(policy, "accept", "valid input rejected: {summary}");
            assert_eq!(output, b"previous", "failed compile published output: {summary}");
            assert!(err.contains("main.mul") || err.contains(".mul:"), "{summary}");
            assert!(!err.contains("panicked at") && !err.contains("Traceback"), "{summary}");
            if policy == "limit" {
                let line = err.lines().next().unwrap_or_default().to_lowercase();
                assert!(["limit", "nesting", "too deep", "depth", "too large", "budget"]
                    .iter().any(|s| line.contains(s)), "{summary}");
            }
        }
        other => panic!("compiler exited abnormally: {other:?}: {summary}"),
    }
}

pub fn campaign(name: &str, strategy: impl Strategy<Value = Json>) {
    let seed = env::var("MUL_FUZZ_SEED").map(|s| s.parse::<u64>().expect("numeric seed"))
        .unwrap_or(0x16_2026_1217);
    let cases = env::var("MUL_FUZZ_CASES").map(|s| s.parse::<u32>().expect("numeric case count"))
        .unwrap_or(20);
    assert!((1..=4096).contains(&cases));
    let mut runner = TestRunner::new(ProptestConfig {
        cases, rng_seed: RngSeed::Fixed(seed), max_shrink_iters: 48,
        failure_persistence: None, ..Default::default()
    });
    let result = runner.run(&strategy, |case| {
        std::panic::catch_unwind(|| check(&case)).map_err(|failure| {
            let message = failure.downcast_ref::<String>().map(String::as_str)
                .or_else(|| failure.downcast_ref::<&str>().copied()).unwrap_or("differential failure");
            TestCaseError::fail(message.to_owned())
        })
    });
    match result {
        Ok(()) => (),
        Err(TestError::Abort(reason)) => panic!("{name} seed={seed}: {reason}"),
        Err(TestError::Fail(reason, case)) => {
            let hash = hex::encode(Keccak256::digest(serde_json::to_vec(&case).unwrap()));
            let path = Path::new(CORPUS).join(format!("{name}-{}.json", &hash[..16]));
            fs::create_dir_all(CORPUS).unwrap();
            let record = json!({"campaign":name, "seed":seed, "case":case});
            fs::write(&path, serde_json::to_vec_pretty(&record).unwrap()).unwrap();
            panic!("{name} seed={seed}, minimized case {}: {reason}", path.display());
        }
    }
}

#[test]
fn replay_regressions() {
    check(&example("halt callvalue()+1;", 5, false, word(6)));
    if !Path::new(CORPUS).exists() { return; }
    for entry in fs::read_dir(CORPUS).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "json") {
            eprintln!("replay {}", path.display());
            let record: Json = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
            check(&record["case"]);
        }
    }
}
