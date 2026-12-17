use super::*;
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

const RUNNER: &str = r#"
import resource as r
import subprocess
import sys

def cap(kind, amount):
    soft, hard = r.getrlimit(kind)
    limit = min([amount] + [n for n in (soft, hard) if n != r.RLIM_INFINITY])
    if soft != limit:
        r.setrlimit(kind, (limit, limit))

cap(r.RLIMIT_CORE, 0)
if sys.platform == 'darwin':
    stack, _ = r.getrlimit(r.RLIMIT_STACK)
    if stack == r.RLIM_INFINITY or stack > 8 * 1024 * 1024:
        raise RuntimeError("expected a bounded macOS stack of at most 8 MiB")
else:
    cap(r.RLIMIT_STACK, 4 * 1024 * 1024)
cap(r.RLIMIT_NOFILE, 64)
cap(r.RLIMIT_CPU, 8)
if sys.platform == 'linux':
    cap(r.RLIMIT_AS, 256 * 1024 * 1024)
result = subprocess.run([sys.argv[1], 'main.mul', 'out.bin'], timeout=12)
peak = r.getrusage(r.RUSAGE_CHILDREN).ru_maxrss
print(peak if sys.platform == 'darwin' else peak * 1024)
sys.exit(result.returncode)
"#;

pub(super) enum Expected {
    Value(u128),
    ValueOrLimit(u128),
    Diagnostic(&'static str),
}

pub(super) fn compile(dir: &Path, source: &str, expected: Expected) -> u64 {
    let output = dir.join("out.bin");
    fs::write(dir.join("main.mul"), source).unwrap();
    fs::write(&output, b"previous").unwrap();
    let result = Command::new("python3")
        .args(["-I", "-c", RUNNER, env!("CARGO_BIN_EXE_mulc")])
        .current_dir(dir)
        .output()
        .expect("Python 3 required for isolated compiler resource tests");
    let err = String::from_utf8_lossy(&result.stderr);
    let summary: String = err.chars().take(400).collect();
    let binary = fs::read(output).unwrap();
    if result.status.success() {
        let value = match expected {
            Expected::Value(n) | Expected::ValueOrLimit(n) => n,
            Expected::Diagnostic(kind) => panic!("expected {kind}, compilation succeeded"),
        };
        assert_eq!(execute(&binary, 7), Returned(word(value)));
    } else {
        assert_eq!(binary, b"previous", "failed compile replaced output");
        assert_eq!(result.status.code(), Some(1), "{summary}");
        assert!(err.contains(".mul:") && !err.contains("panicked"), "{summary}");
        let diagnostic = err.lines().next().unwrap().to_lowercase();
        match expected {
            Expected::Value(_) => panic!("unexpected rejection: {summary}"),
            Expected::Diagnostic(kind) => assert!(diagnostic.contains(&kind.to_lowercase()), "{summary}"),
            Expected::ValueOrLimit(_) => {
                assert!(["limit", "nesting", "too deep", "depth", "too large", "budget",
                    "too complex", "too many modules", "too many imports", "overflow"]
                    .iter().any(|reason| diagnostic.contains(reason)), "{summary}");
            }
        }
    }
    String::from_utf8(result.stdout).unwrap().trim().parse().expect("child peak RSS")
}

mod f2 {
    use super::*;

    fn array(suffix: &str) -> String {
        format!("fn unused(uint{suffix} a){{halt (uint256{suffix}).encode(a);}}halt callvalue();")
    }

    fn shared(depth: usize) -> String {
        let mut source = String::from("struct S0 {uint n;}");
        for i in 1..=depth {
            let prev = i - 1;
            source.push_str(&format!("struct S{i} {{S{prev} a;S{prev} b;}}"));
        }
        source.push_str(&format!("fn unused(S{depth} x){{halt (S{depth}).encode(x);}}halt callvalue();"));
        source
    }

    fn bounded(small: &str, large: &str) {
        let dir = tempdir().unwrap();
        let baseline = compile(dir.path(), small, Expected::Value(7));
        let peak = compile(dir.path(), large, Expected::ValueOrLimit(7));
        assert!(peak <= baseline + 24 * 1024 * 1024,
            "unused ABI layout exceeded 24 MiB growth budget: baseline {baseline}, peak {peak} bytes");
    }

    #[test]
    fn unused_local_array_does_not_require_64_mib_of_encoded_storage() {
        bounded(&array("[2]"), &array("[2097152]"));
    }

    #[test]
    fn nested_dimensions_do_not_require_their_product_in_memory() {
        bounded(&array("[2][2]"), &array("[2048][1024]"));
    }

    #[test]
    fn shared_struct_fields_have_bounded_expansion() {
        bounded(&shared(4), &shared(18));
    }

    #[test]
    fn live_nonconstant_array_encodes_every_element() {
        let source = "fn pack(uint[2] a)->bytes{return (uint256[2]).encode(a);}
            uint[2] data=[callvalue(),9];halt pack(data);";
        expect(source, &[(7, returned_bytes(&[word(7), word(9)].concat()))]);
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 8, failure_persistence: None, ..Default::default() })]

        #[test]
        fn equivalent_fixed_shapes_stay_bounded(power in 1usize..=19) {
            let rows = 1usize << power;
            let cols = 1usize << (20 - power);
            bounded(&array("[1][1]"), &array(&format!("[{rows}][{cols}]")));
        }
    }
}

mod f3 {
    use super::*;

    fn chain(depth: usize) -> String {
        format!("halt callvalue(){};", "+1".repeat(depth))
    }

    fn postfix(depth: usize) -> String {
        format!("struct Node {{Node[] children;uint n;}}
            fn unused(Node x)->uint{{return x{}.n;}}halt callvalue();",
            ".children[0]".repeat(depth))
    }

    fn suffix(depth: usize) -> String {
        format!("fn unused(uint{} x){{halt len(x);}}halt callvalue();", "[]".repeat(depth))
    }

    fn stress(shape: fn(usize) -> String, value: impl Fn(usize) -> u128) {
        let dir = tempdir().unwrap();
        compile(dir.path(), &shape(8), Expected::Value(value(8)));
        compile(dir.path(), &shape(8192), Expected::ValueOrLimit(value(8192)));
    }

    #[test]
    fn long_left_associative_arithmetic() {
        stress(chain, |n| n as u128 + 7);
    }

    #[test]
    fn alternating_field_and_index_access() {
        stress(postfix, |_| 7);
    }

    #[test]
    fn nested_dynamic_array_types() {
        stress(suffix, |_| 7);
    }

    fn modules(count: usize, cycle: bool, expected: Expected) {
        let dir = tempdir().unwrap();
        for i in 0..count {
            let text = if i + 1 < count || cycle {
                format!("import dep from 'm{}.mul';", (i + 1) % count)
            } else {
                String::from("export fn leaf()->uint{return 7;}")
            };
            fs::write(dir.path().join(format!("m{i}.mul")), text).unwrap();
        }
        compile(dir.path(), "import root from 'm0.mul';halt callvalue();", expected);
    }

    #[test]
    fn deep_import_chain_avoids_descriptor_exhaustion() {
        modules(8, false, Expected::Value(7));
        modules(256, false, Expected::ValueOrLimit(7));
    }

    #[test]
    fn cycle_reports_import_error_and_preserves_output() {
        modules(16, true, Expected::Diagnostic("ImportCycle"));
    }

    #[test]
    fn many_paths_to_shared_leaf_preserve_nominal_identity() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("leaf.mul"), "export struct Box {uint n;}").unwrap();
        let mut source = String::from("import leaf from 'leaf.mul';");
        for i in 0..24 {
            fs::write(dir.path().join(format!("m{i}.mul")),
                "import t from './leaf.mul';export fn read(t.Box b)->uint{return b.n;}").unwrap();
            source.push_str(&format!("import m{i} from 'm{i}.mul';"));
        }
        source.push_str("leaf.Box b=leaf.Box(callvalue());halt m0.read(b)+m23.read(b);");
        compile(dir.path(), &source, Expected::Value(14));
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 12, failure_persistence: None, ..Default::default() })]

        #[test]
        fn generated_depths_preserve_results_or_report_limits(
            n in 32usize..2049, shape in 0u8..3
        ) {
            let (source, value) = match shape {
                0 => (chain(n), 7 + n as u128),
                1 => (postfix(n), 7),
                _ => (suffix(n), 7),
            };
            let dir = tempdir().unwrap();
            compile(dir.path(), &source, Expected::ValueOrLimit(value));
        }
    }
}
