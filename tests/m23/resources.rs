use super::*;
use std::{fs, path::Path, process::Command, sync::Mutex};
use tempfile::tempdir;

const RUNNER: &str = r#"
import json, resource as r, subprocess, sys, time

def cap(kind, amount):
    soft, hard = r.getrlimit(kind)
    limit = min([amount] + [n for n in (soft, hard) if n != r.RLIM_INFINITY])
    if soft != limit:
        r.setrlimit(kind, (limit, limit))

cap(r.RLIMIT_CORE, 0)
cap(r.RLIMIT_NOFILE, 64)
cap(r.RLIMIT_CPU, 8)
if sys.platform == 'linux':
    cap(r.RLIMIT_STACK, 4 * 1024 * 1024)
    cap(r.RLIMIT_AS, 256 * 1024 * 1024)
else:
    stack, _ = r.getrlimit(r.RLIMIT_STACK)
    if stack == r.RLIM_INFINITY or stack > 8 * 1024 * 1024:
        raise RuntimeError("expected bounded macOS stack")

start = time.monotonic()
result = subprocess.run(sys.argv[1:], timeout=12, stdout=subprocess.PIPE)
usage = r.getrusage(r.RUSAGE_CHILDREN)
print(json.dumps(dict(status=result.returncode, stdout=len(result.stdout),
    peak=usage.ru_maxrss * (1 if sys.platform == 'darwin' else 1024),
    cpu_ms=round(1000 * (usage.ru_utime + usage.ru_stime)),
    wall_ms=round(1000 * (time.monotonic() - start)))))
"#;

static ISOLATION: Mutex<()> = Mutex::new(());

#[derive(Debug, PartialEq)]
enum Outcome {
    Compiled(Vec<u8>),
    Limited(String),
}

struct Measurement {
    result: Outcome,
    peak: u64,
    cpu: u64,
}

fn invoke(dir: &Path, restricted: bool, previous: bool) -> Measurement {
    let output = dir.join("out.bin");
    if previous { fs::write(&output, b"previous").unwrap(); }
    let mut cmd = Command::new("python3");
    cmd.current_dir(dir).args(["-I", "-c", RUNNER, env!("CARGO_BIN_EXE_mulc"), "main.mul", "out.bin"]);
    if restricted { cmd.args(["--import-root", "."]); }
    let child = cmd.output().expect("Python 3 required for isolated compiler measurements");
    let stderr = String::from_utf8(child.stderr).unwrap();
    let summary = stderr.chars().take(500).collect::<String>();
    assert!(child.status.success(), "resource harness failed: {summary}");
    let stats: serde_json::Value = serde_json::from_slice(&child.stdout).unwrap();
    assert_eq!(stats["stdout"], 0, "{summary}");
    let peak = stats["peak"].as_u64().unwrap();
    let cpu = stats["cpu_ms"].as_u64().unwrap();
    assert!(peak > 0 && peak <= 256 * 1024 * 1024, "peak RSS {peak}: {summary}");
    let result = match stats["status"].as_i64().unwrap() {
        0 => {
            assert!(stderr.is_empty(), "{summary}");
            Outcome::Compiled(fs::read(output).unwrap())
        }
        1 => {
            if previous {
                assert_eq!(fs::read(output).unwrap(), b"previous");
            } else {
                assert!(!output.exists(), "published partial output");
            }
            let first = stderr.lines().next().unwrap_or_default().to_lowercase();
            assert!(first.contains(".mul:") && first.contains("abi"), "{summary}");
            assert!(["limit", "budget", "too large", "too complex", "too many", "exceed"]
                .iter().any(|s| first.contains(s)), "{summary}");
            assert!(stderr.contains('^') && !stderr.contains("panicked"), "{summary}");
            Outcome::Limited(stderr)
        }
        code => panic!("unexpected compiler termination {code}: {stats} {summary}"),
    };
    Measurement { result, peak, cpu }
}

fn measure(dir: &Path, label: &str, source: &str, restricted: bool, must_compile: bool) -> Measurement {
    let _guard = ISOLATION.lock().unwrap_or_else(|err| err.into_inner());
    fs::write(dir.join("main.mul"), source).unwrap();
    let output = dir.join("out.bin");
    if output.exists() { fs::remove_file(&output).unwrap(); }
    let first = invoke(dir, restricted, false);
    let second = invoke(dir, restricted, true);
    assert_eq!(first.result, second.result, "{label}: result changed on identical compilation");
    let disposition = match &first.result {
        Outcome::Compiled(code) => {
            assert_eq!(execute(code, 7), Returned(word(7)), "{label}");
            "compiled"
        }
        Outcome::Limited(message) => {
            assert!(!must_compile, "{label}: normal workload rejected: {message}");
            "limited"
        }
    };
    eprintln!("M23 {label} {disposition} restricted={restricted} entry_bytes={} peak_bytes={}/{} cpu_ms={}/{}",
        source.len(), first.peak, second.peak, first.cpu, second.cpu);
    first
}

fn workload(depth: usize, count: usize, distinct: bool) -> String {
    format!("{}{}halt callvalue();", tree(depth), repeated(depth, count, distinct, ""))
}

fn compare(depth: usize, count: usize, restricted: bool) {
    let dir = tempdir().unwrap();
    let path = dir.path();
    let mut samples = Vec::new();
    for (kind, sites, distinct) in [("single",1,false), ("repeated",count,false), ("distinct",count,true)] {
        let label = format!("{kind} depth={depth} sites={sites}");
        let sample = measure(path, &label, &workload(depth, sites, distinct), restricted, sites == 1 || depth <= 5);
        samples.push(sample);
    }
    eprintln!("M23 depth={depth} count={count} RSS growth repeated={} distinct={} bytes",
        samples[1].peak as i64 - samples[0].peak as i64, samples[2].peak as i64 - samples[0].peak as i64);
}

#[test]
fn normal_repeated_and_distinct_signatures_remain_usable() {
    compare(5, 96, true);
}

#[test]
fn repeated_and_distinct_shared_tree_growth_is_measured() {
    compare(10, 64, false);
}

#[test]
fn restricted_compilation_measures_aggregate_expansion() {
    compare(11, 96, true);
}

#[test]
fn single_signature_boundary_has_deterministic_disposition() {
    let dir = tempdir().unwrap();
    for (extra, label) in [("", "16383"), (",uint256", "16384"), (",uint256,uint256", "16385")] {
        let params = ",1".repeat(extra.matches(',').count());
        let source = format!("{}fn pack(S12 v){{(S12{extra}).encode(v{params});}}halt callvalue();", tree(12));
        measure(dir.path(), label, &source, true, extra != ",uint256,uint256");
    }
}

#[test]
fn deep_shared_tree_cannot_abort_or_publish_on_failure() {
    let dir = tempdir().unwrap();
    let source = workload(18, 1, false);
    for restricted in [false, true] {
        measure(dir.path(), "individual expansion", &source, restricted, false);
        measure(dir.path(), "recovery", &workload(3, 4, false), restricted, true);
    }
}

fn modules(depth: usize, count: usize, per_module: usize, distinct: bool, shared: bool) {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("lib")).unwrap();
    if shared { fs::write(root.join("types.mul"), tree(depth)).unwrap(); }
    let mut source = String::new();
    for i in 0..count {
        let mut body = if shared {
            String::from("import t from '../types.mul';\n")
        } else {
            tree(depth)
        };
        body.push_str(&repeated(depth, per_module, distinct, if shared { "t." } else { "" }));
        body.push_str("export fn read()->uint{return callvalue();}");
        fs::write(root.join(format!("lib/m{i}.mul")), body).unwrap();
        source.push_str(&format!("import dep{i} from 'lib/m{i}.mul';\n"));
    }
    source.push_str(&format!("halt dep{}.read();", count-1));
    let label = format!("modules={count} sites={per_module} depth={depth} shared={shared} distinct={distinct}");
    measure(root, &label, &source, true, depth <= 5);
}

#[test]
fn normalized_shared_imports_across_modules() {
    modules(4, 12, 10, false, true);
    modules(10, 12, 12, false, true);
}

#[test]
fn independent_modules_with_matching_names_and_distinct_signatures() {
    modules(4, 12, 10, true, false);
    modules(10, 12, 12, true, false);
}

#[test]
fn repeated_decodes_with_concrete_destinations() {
    let dir = tempdir().unwrap();
    for count in [1, 64] {
        let mut source = tree(10);
        for i in 0..count {
            source.push_str(&format!("fn unpack{i}(bytes raw){{S10 x=(S10).decode(raw);}}\n"));
        }
        source.push_str("halt callvalue();");
        measure(dir.path(), &format!("decode sites={count}"), &source, true, count == 1);
    }
}

#[test]
fn large_real_interfaces_are_not_treated_as_pathological_expansions() {
    let dir = tempdir().unwrap();
    let mut source = String::new();
    for name in ["Pool","USDC","USDT","Router02","SwapRouter","BAYC","WETH","ENS"] {
        let file = format!("{name}.json");
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus/abis").join(&file);
        fs::copy(path, dir.path().join(&file)).unwrap();
        source.push_str(&format!("import t{name} from '{file}';\n"));
    }
    for i in 0..32 {
        source.push_str(&format!("fn batch{i}(address a,uint n,bytes[] xs){{
            tPool.supply(address,uint256,address,uint16).encode(a,n,a,0);
            tUSDC.transfer(address,uint256).encode(a,n);
            tUSDT.approve(address,uint256).encode(a,n);
            tRouter02.getAmountsOut(uint256,address[]).encode(n,[a,a]);
            tSwapRouter.multicall(bytes[]).encode(xs);
            tBAYC.safeTransferFrom(address,address,uint256).encode(a,a,n);
            tWETH.withdraw(uint256).encode(n);
            tENS.owner(bytes32).encode(bytes(n));
        }}\n"));
    }
    source.push_str("bytes data=tPool.withdraw(address,uint256,address).encode(caller(),callvalue(),caller());
        if(len(data)!=100){revert;}halt tWETH.balanceOf(address).decode(bytes(callvalue()));");
    for restricted in [false, true] {
        measure(dir.path(), "M22 corpus", &source, restricted, true);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 8, max_shrink_iters: 6, failure_persistence: None, ..Default::default() })]

    #[test]
    fn generated_aggregate_shapes_are_bounded_and_repeatable(
        depth in 5usize..12, count in 2usize..49, distinct in any::<bool>(), restricted in any::<bool>(),
    ) {
        let dir = tempdir().unwrap();
        let source = workload(depth, count, distinct);
        let label = format!("generated depth={depth} count={count} distinct={distinct}");
        measure(dir.path(), &label, &source, restricted, depth <= 5);
    }

    #[test]
    fn generated_module_graphs_have_compilation_scoped_limits(
        depth in 3usize..10, count in 2usize..9, sites in 2usize..10, distinct in any::<bool>(), shared in any::<bool>(),
    ) {
        modules(depth, count, sites, distinct, shared);
    }
}
