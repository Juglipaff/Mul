use mulc::{lexer::{self, Token}, sema::{self, SemanticType as Ty}};
use proptest::prelude::*;

#[allow(dead_code)]
#[path = "../src/abi/mod.rs"]
mod abi;
#[allow(dead_code)]
#[path = "../src/ir.rs"]
mod ir;
#[allow(dead_code)]
#[path = "../src/codegen/opcode.rs"]
mod opcode;
#[path = "../src/codegen/bytecode.rs"]
mod bytecode;

#[path = "common/runtime.rs"]
mod runtime;
#[allow(dead_code)]
#[path = "common/analysis.rs"]
mod support;

use runtime::{Outcome::{Returned, Reverted}, execute};
use support::{literal, word};

mod structure {
    use super::*;

    const JUMPI: u8 = 0x01;
    const RETURN: u8 = 0x02;
    const REVERT: u8 = 0x03;
    const CALL: u8 = 0x05;
    const CREATE: u8 = 0x06;
    const CREATE2: u8 = 0x07;
    const DUP: u8 = 0x08;
    const SWAP: u8 = 0x09;
    const POP: u8 = 0x0a;
    const CALLVALUE: u8 = 0x16;
    const EXTCODECOPY: u8 = 0x1b;
    const SHA3: u8 = 0x1d;
    const ADD: u8 = 0x1e;
    const EQ: u8 = 0x28;

    #[derive(Default)]
    struct Tape(Vec<u8>);

    impl Tape {
        fn op(&mut self, opcode: u8) {
            self.0.push(opcode);
        }

        fn push(&mut self, bytes: &[u8]) {
            self.op(0);
            self.0.extend((bytes.len() as u32).to_be_bytes());
            self.0.extend(bytes);
        }

        fn pair(&mut self, op: u8, offset: u32, size: u32) {
            self.push(&[offset.to_be_bytes(), size.to_be_bytes()].concat());
            self.op(op);
        }

        fn address(&mut self) -> usize {
            self.push(&[0; 4]);
            self.0.len() - 4
        }

        fn branch(&mut self) -> usize {
            let slot = self.address();
            self.op(JUMPI);
            slot
        }

        fn jump(&mut self) -> usize {
            self.push(&[1]);
            self.branch()
        }

        fn bind(&mut self, slot: usize) {
            let target = (self.0.len() as u32).to_be_bytes();
            self.0[slot..slot+4].copy_from_slice(&target);
        }

        fn when_zero(&mut self) -> usize {
            self.op(CALLVALUE);
            self.push(&[0; 32]);
            self.op(EQ);
            self.branch()
        }

        fn response(&mut self, target: [u8; 20], payload: &[u8]) {
            self.push(payload);
            self.push(&target);
            self.push(&[0; 32]);
            self.push(&(payload.len() as u32).to_be_bytes());
            self.op(CALL);
        }

        fn valid(&self) {
            bytecode::validate(&self.0).unwrap_or_else(|e| panic!("valid tape rejected: {e:#}"));
        }

        fn reject(&self, reasons: &str) {
            let check = || {
                let e = bytecode::validate(&self.0).expect_err("invalid tape accepted");
                format!("{e:#}").to_lowercase()
            };
            let first = check();
            assert!(reasons.split('|').any(|s| first.contains(s)), "{first}");
            assert_eq!(first, check());
        }

        fn invalid_stack(&self) {
            self.reject("stack|operand|underflow|bounds|width|region|overlap|size|length");
        }
    }

    fn diamond(left: &[u8], right: &[u8]) -> Tape {
        let mut t = Tape::default();
        let alternate = t.when_zero();
        t.push(left);
        let end = t.jump();
        t.bind(alternate);
        t.push(right);
        t.bind(end);
        t
    }

    #[test]
    fn one_short_predecessor_is_not_hidden_by_the_other_branch() {
        for (a,b) in [(64,63), (63,64), (63,63)] {
            let mut t = diamond(&vec![0;a], &vec![0;b]);
            t.op(ADD);
            t.pair(RETURN, 0, 32);
            t.invalid_stack();
        }
    }

    #[test]
    fn both_paths_can_supply_a_common_prefix_with_different_heights() {
        let mut t = diamond(b"abc", b"xyzmore");
        t.pair(RETURN, 0, 3);
        t.valid();
        assert_eq!(execute(&t.0, 0), Returned(b"xyz".to_vec()));
        assert_eq!(execute(&t.0, 1), Returned(b"abc".to_vec()));
    }

    #[test]
    fn branch_that_terminates_does_not_participate_in_join() {
        for exit in [RETURN, REVERT] {
            let mut t = Tape::default();
            let other = t.when_zero();
            t.pair(exit, 0, 0);
            t.bind(other);
            t.push(b"ok");
            t.pair(RETURN, 0, 2);
            t.valid();
            assert_eq!(execute(&t.0, 0), Returned(b"ok".to_vec()));
            assert_eq!(execute(&t.0, 1), if exit == RETURN { Returned(vec![]) } else { Reverted(vec![]) });
        }
    }

    #[test]
    fn impossible_edges_do_not_cause_stack_errors() {
        for condition in [0, 1, 255] {
            let mut t = Tape::default();
            t.push(&[condition]);
            let taken = t.branch();
            if condition != 0 { t.op(ADD); }
            t.pair(RETURN, 0, 0);
            t.bind(taken);
            if condition == 0 { t.op(ADD); }
            t.pair(RETURN, 0, 0);
            t.valid();
            assert_eq!(execute(&t.0, 0), Returned(vec![]));
        }
    }

    #[test]
    fn unreachable_instructions_have_no_runtime_operand_requirements() {
        for exit in [RETURN, REVERT] {
            let mut t = Tape::default();
            t.pair(exit, 0, 0);
            t.op(ADD);
            t.pair(DUP, 30, 2);
            t.valid();
        }
    }

    #[test]
    fn unreachable_bytes_still_require_valid_structure() {
        for (suffix, reasons) in [
            (vec![0xff], "opcode|instruction"),
            (vec![0,0,0,0], "push|truncat|header"),
            (vec![0,0,0,0,2,1], "push|truncat|payload"),
        ] {
            let mut t = Tape::default();
            t.pair(RETURN, 0, 0);
            t.0.extend(suffix);
            t.reject(reasons);
        }
        let mut t = Tape::default();
        t.pair(REVERT, 0, 0);
        t.push(&[1,0,0,0,2]);
        t.op(JUMPI);
        t.reject("jump|boundary|target");
    }

    #[test]
    fn backedge_revisits_header_with_one_fewer_byte() {
        let mut t = Tape::default();
        t.push(&[1]);
        let header = t.0.len() as u32;
        t.push(&header.to_be_bytes());
        t.op(JUMPI);
        t.pair(RETURN, 0, 0);
        t.invalid_stack();
    }

    #[test]
    fn backward_target_after_early_jump_receives_its_actual_height() {
        let mut t = Tape::default();
        let entry = t.jump();
        let header = t.0.len() as u32;
        t.op(ADD);
        t.pair(RETURN, 0, 32);
        t.bind(entry);
        t.push(&[0; 63]);
        t.push(&[1]);
        t.push(&header.to_be_bytes());
        t.op(JUMPI);
        t.invalid_stack();
    }

    #[test]
    fn stable_and_growing_backedges_keep_a_valid_exit() {
        for growth in [0, 1, 32] {
            let mut t = Tape::default();
            t.push(b"head");
            let header = t.0.len() as u32;
            t.push(&vec![42;growth]);
            t.op(CALLVALUE);
            t.push(&[0;32]);
            t.op(EQ);
            t.push(&header.to_be_bytes());
            t.op(JUMPI);
            t.pair(RETURN, 0, 4);
            t.valid();
            assert_eq!(execute(&t.0, 1), Returned(b"head".to_vec()));
        }
    }

    fn continuation(data: &[u8], requested: u32) -> Tape {
        let mut t = Tape::default();
        t.push(data);
        t.push(&[1]);
        let resume = t.address();
        let callee = t.jump();
        t.bind(resume);
        t.pair(RETURN, 0, requested);
        t.bind(callee);
        t.op(JUMPI);
        t
    }

    #[test]
    fn known_return_address_reaches_continuation_with_link_consumed() {
        let ok = continuation(b"link", 4);
        ok.valid();
        assert_eq!(execute(&ok.0, 0), Returned(b"link".to_vec()));
        continuation(b"link", 5).invalid_stack();
    }

    #[test]
    fn runtime_selected_destination_is_not_assumed_to_be_immediate() {
        let mut t = Tape::default();
        t.push(&[1]);
        t.op(CALLVALUE);
        t.pair(POP, 1, 28);
        t.op(JUMPI);
        let resume = t.0.len();
        t.push(b"ok");
        t.pair(RETURN, 0, 2);
        t.valid();
        assert_eq!(execute(&t.0, resume as u128), Returned(b"ok".to_vec()));
    }

    #[test]
    fn all_known_ranges_checked_after_join() {
        for op in [RETURN, REVERT, SHA3, DUP, SWAP, POP] {
            let mut t = diamond(&[0;16], &[0;16]);
            t.pair(op, 15, 2);
            t.invalid_stack();
        }
    }

    #[test]
    fn swap_must_be_disjoint_even_when_both_slices_fit() {
        let mut t = Tape::default();
        t.push(b"12345678");
        t.pair(SWAP, 1, 4);
        t.invalid_stack();
    }

    #[test]
    fn pop_removes_payload_and_its_header_before_next_instruction() {
        let mut t = Tape::default();
        t.push(&[0; 64]);
        t.pair(POP, 0, 1);
        t.op(ADD);
        t.invalid_stack();
    }

    #[test]
    fn split_pushes_preserve_size_and_target_information() {
        let mut t = Tape::default();
        t.push(b"abc");
        t.push(&2u32.to_be_bytes());
        t.push(&2u32.to_be_bytes());
        t.op(DUP);
        t.invalid_stack();
    }

    #[test]
    fn dynamic_responses_do_not_mask_invalid_known_destinations() {
        let mut t = Tape::default();
        t.response(runtime::ECHO, b"x");
        t.push(&[1,0,0]);
        t.push(&[0,1]);
        t.op(JUMPI);
        t.reject("jump|boundary|target");
    }

    #[test]
    fn variable_response_does_not_poison_independent_bad_branch() {
        let mut t = Tape::default();
        let other = t.when_zero();
        t.response(runtime::ECHO, b"reply");
        let join = t.jump();
        t.bind(other);
        t.push(&[0; 31]);
        t.bind(join);
        t.pair(RETURN, 0, 32);
        t.invalid_stack();
    }

    #[test]
    fn unknown_response_size_does_not_imply_a_short_stack() {
        for (target, success) in [(runtime::ECHO, 1), (runtime::FAIL, 0)] {
            let mut t = Tape::default();
            t.response(target, b"reply");
            t.pair(RETURN, 0, 10);
            t.valid();
            assert_eq!(execute(&t.0, 0), Returned([b"reply".as_slice(), &[0,0,0,5,success]].concat()));
        }
    }

    #[test]
    fn length_prefixed_operations_require_their_input_payload() {
        for (op, header) in [(CALL,56), (CREATE,36), (CREATE2,68)] {
            let mut t = Tape::default();
            t.push(&vec![0;header-4]);
            t.push(&1u32.to_be_bytes());
            t.op(op);
            t.invalid_stack();
        }
    }

    #[test]
    fn creation_results_leave_exactly_address_and_status() {
        for (op, header) in [(CREATE,36), (CREATE2,68)] {
            for size in [21,22] {
                let mut t = Tape::default();
                t.push(&vec![0;header]);
                t.op(op);
                t.pair(RETURN, 0, size);
                if size == 21 { t.valid(); } else { t.invalid_stack(); }
            }
        }
    }

    #[test]
    fn fixed_copy_length_survives_until_a_later_operation() {
        for length in [0u32, 31, 32, 33] {
            let mut t = Tape::default();
            t.push(&[0; 24]);
            t.push(&length.to_be_bytes());
            t.op(EXTCODECOPY);
            t.push(&[0;32]);
            t.op(ADD);
            t.pair(RETURN, 0, 32);
            if length < 32 { t.invalid_stack(); } else { t.valid(); }
        }
    }

    #[test]
    fn large_operand_ends_cannot_wrap_to_an_in_bounds_range() {
        for op in [RETURN, REVERT, SHA3, DUP, SWAP, POP] {
            let mut t = diamond(&[0; 32], &[0; 64]);
            t.pair(op, u32::MAX, 2);
            t.invalid_stack();
        }
    }

    #[test]
    fn independently_safe_and_short_branch_operands_cannot_be_merged_by_height_alone() {
        let mut t = Tape::default();
        t.push(b"1234");
        let right = t.when_zero();
        t.push(&[0,0,0,0,0,0,0,4]);
        let join = t.jump();
        t.bind(right);
        t.push(&[0,0,0,1,0,0,0,4]);
        t.bind(join);
        t.op(RETURN);
        t.invalid_stack();
    }

    #[test]
    fn correlated_operand_ranges_are_valid_on_their_own_paths() {
        let mut t = Tape::default();
        t.push(b"1234");
        let right = t.when_zero();
        t.push(&[0,0,0,0,0,0,0,4]);
        let join = t.jump();
        t.bind(right);
        t.push(&[0,0,0,3,0,0,0,1]);
        t.bind(join);
        t.op(RETURN);
        t.valid();
        assert_eq!(execute(&t.0, 0), Returned(b"4".to_vec()));
        assert_eq!(execute(&t.0, 1), Returned(b"1234".to_vec()));
    }

    #[test]
    fn shared_callee_preserves_each_callers_own_return_address() {
        for short in [false, true] {
            let mut t = Tape::default();
            let alt = t.when_zero();
            t.push(b"x");
            t.push(&[1]);
            let first = t.address();
            let call_a = t.jump();
            t.bind(first);
            t.pair(RETURN, 0, if short { 2 } else { 1 });
            t.bind(alt);
            t.push(b"long");
            t.push(&[1]);
            let second = t.address();
            let call_b = t.jump();
            t.bind(second);
            t.pair(RETURN, 0, 4);
            t.bind(call_a);
            t.bind(call_b);
            t.op(JUMPI);
            if short {
                t.invalid_stack();
            } else {
                t.valid();
                assert_eq!(execute(&t.0, 1), Returned(b"x".to_vec()));
                assert_eq!(execute(&t.0, 0), Returned(b"long".to_vec()));
            }
        }
    }

    #[test]
    fn repeated_diamonds_do_not_require_enumerating_all_paths() {
        let mut t = Tape::default();
        for _ in 0..48 {
            let right = t.when_zero();
            t.push(&[0]);
            let join = t.jump();
            t.bind(right);
            t.push(&[1]);
            t.bind(join);
        }
        t.pair(RETURN, 0, 48);
        t.valid();
        for value in [0, 1] {
            assert_eq!(execute(&t.0, value), Returned(vec![u8::from(value == 0); 48]));
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 40, failure_persistence: None, ..Default::default() })]

        #[test]
        fn branch_join_checks_both_concrete_heights(
            a in 0usize..97, b in 0usize..97, offset in 0u32..49, size in 0u32..49,
        ) {
            let mut t = diamond(&vec![11;a], &vec![22;b]);
            t.pair(RETURN, offset, size);
            if (offset + size) as usize <= a.min(b) {
                t.valid();
                prop_assert_eq!(execute(&t.0, 0), Returned(vec![22;size as usize]));
                prop_assert_eq!(execute(&t.0, 1), Returned(vec![11;size as usize]));
            } else {
                t.invalid_stack();
            }
        }

        #[test]
        fn post_join_fixed_width_operators_obey_v1_operand_widths(
            (op, width) in prop::sample::select(vec![
                (0x0bu8,32usize), (0x19,20), (0x1a,20), (0x1c,20), (ADD,64),
                (0x26,96), (0x27,96), (EQ,64), (0x2d,32), (0x33,64)
            ]), missing in 0usize..=4, extra in 0usize..16,
        ) {
            let mut t = diamond(&vec![0;width+extra], &vec![0;width-missing]);
            t.op(op);
            t.pair(RETURN, 0, 0);
            if missing == 0 { t.valid(); } else { t.invalid_stack(); }
        }

        #[test]
        fn removed_middle_region_changes_later_slice_bounds(
            data in prop::collection::vec(any::<u8>(), 1..96),
            start in 0usize..96, width in 0usize..96, extra in any::<bool>(),
        ) {
            let i = start % data.len();
            let n = width % (data.len() - i + 1);
            let mut expected = data.clone();
            expected.drain(i..i+n);
            let mut t = Tape::default();
            t.push(&data);
            t.pair(POP, i as u32, n as u32);
            t.pair(RETURN, 0, expected.len() as u32 + u32::from(extra));
            if extra {
                t.invalid_stack();
            } else {
                t.valid();
                prop_assert_eq!(execute(&t.0, 0), Returned(expected));
            }
        }

        #[test]
        fn swap_regions_are_disjoint_or_rejected(n in 1usize..33, gap in 0usize..33, overlap in any::<bool>()) {
            let mut t = Tape::default();
            let mut data = vec![1;gap+n];
            data.extend(vec![2;n]);
            t.push(&data);
            t.pair(SWAP, gap as u32 + u32::from(overlap), n as u32);
            t.pair(RETURN, gap as u32, n as u32);
            if overlap {
                t.invalid_stack();
            } else {
                t.valid();
                prop_assert_eq!(execute(&t.0, 0), Returned(vec![2;n]));
            }
        }

        #[test]
        fn finite_backedges_consume_one_condition_per_visit(n in 1usize..17, extra in any::<bool>()) {
            let mut t = Tape::default();
            t.push(b"x");
            t.push(&[0]);
            t.push(&vec![1;n]);
            let header = t.0.len() as u32;
            t.push(&header.to_be_bytes());
            t.op(JUMPI);
            t.pair(RETURN, 0, if extra { 2 } else { 1 });
            if extra {
                t.invalid_stack();
            } else {
                t.valid();
                prop_assert_eq!(execute(&t.0, 0), Returned(b"x".to_vec()));
            }
        }

        #[test]
        fn dynamic_response_length_is_neither_zero_nor_an_exact_static_bound(
            data in prop::collection::vec(any::<u8>(), 0..129), success in any::<bool>(),
        ) {
            let mut t = Tape::default();
            t.response(if success {runtime::ECHO} else {runtime::FAIL}, &data);
            let yes = t.branch();
            t.pair(REVERT, 0, data.len() as u32);
            t.bind(yes);
            t.pair(RETURN, 0, data.len() as u32);
            t.valid();
            prop_assert_eq!(execute(&t.0, 0), if success { Returned(data) } else { Reverted(data) });
        }

        #[test]
        fn emitted_recursive_continuations_loops_and_dynamic_values(
            n in 0u128..7, bump in 1u128..8, data in prop::collection::vec(any::<u8>(), 0..48),
        ) {
            let source = format!("fn sum(uint n)->uint{{
            if(n==0){{return 0;}}uint sub=sum(n-1);return sub+n+{bump};}}
            uint i=0;uint total=sum(callvalue());
            while{{if(i==callvalue()){{break;}}i=i+1;if(i%2==0){{continue;}}total=total+i;}}
            bytes input={};(bool ok,bytes raw)=call({},0,input);
            if(!ok || raw!=input){{revert;}}halt total+len(raw);", literal(&data), literal(&runtime::ECHO));
            let expected = n*(n+1)/2 + n*bump + (1..=n).filter(|i| i%2==1).sum::<u128>() + data.len() as u128;
            let code = mulc::compile(&source).unwrap_or_else(|e| panic!("{source}: {e:#}"));
            bytecode::validate(&code).unwrap();
            prop_assert_eq!(execute(&code, n), Returned(word(expected)));
        }
    }
}

mod abi_expansion {
    use super::*;
    use ethabi::{Token as AbiToken, encode};
    use mulc::sema::ErrorKind;
    use support::resolve;

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    mod resources {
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
            eprintln!("resources {label} {disposition} restricted={restricted} entry_bytes={} peak_bytes={}/{} cpu_ms={}/{}",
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
            eprintln!("ABI expansion depth={depth} count={count} RSS growth repeated={} distinct={} bytes",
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
                measure(dir.path(), "ABI corpus", &source, restricted, true);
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
    }


    fn tree(depth: usize) -> String {
        let mut source = String::from("export struct S0 {uint a; uint b;}\n");
        for i in 1..=depth {
            let prev = i-1;
            source.push_str(&format!("export struct S{i} {{S{prev} a; S{prev} b;}}\n"));
        }
        source
    }

    fn repeated(depth: usize, count: usize, distinct: bool, qualifier: &str) -> String {
        let mut text = String::new();
        for i in 0..count {
            let n = if distinct { i+1 } else { 1 };
            let ty = format!("{qualifier}S{depth}");
            text.push_str(&format!("fn pack{i}({ty} v,uint[{n}] xs){{({ty},uint256[{n}]).encode(v,xs);}}\n"));
        }
        text
    }

    fn framed(data: &[u8]) -> Vec<u8> {
        [(data.len() as u32).to_le_bytes().to_vec(), data.to_vec()].concat()
    }

    fn compile(source: &str, imports: &[(&str, &str)]) -> Vec<u8> {
        let analysis = resolve("main.mul", source, imports).unwrap_or_else(|e| panic!("{source}: {e}"));
        mulc::codegen::generate_typed(&analysis).unwrap_or_else(|e| panic!("{source}: {e:#}"))
    }

    #[test]
    fn repeated_expansions_preserve_each_use_site_type_check() {
        let prefix = format!("{}{}", tree(3), repeated(3, 24, false, ""));
        let source = format!("{prefix}fn bad(S3 v,bool[1] wrong){{(S3,uint256[1]).encode(v,wrong);}}");
        let error = resolve("main.mul", &source, &[]).unwrap_err();
        assert_eq!(error.kind, ErrorKind::TypeMismatch);
        assert_eq!(&source[error.span], "wrong");
    }

    #[test]
    fn prior_shared_type_use_does_not_hide_recursive_abi_error() {
        let good = "export struct Node {uint x;}export fn pack(Node n)->bytes{return (Node).encode(n);}";
        let bad = "export struct Node {Node[] children;}export fn pack(Node n)->bytes{return (Node).encode(n);}";
        let source = "import a from 'a.mul';import b from 'b.mul';halt a.pack(a.Node(1));";
        let error = resolve("main.mul", source, &[("a.mul",good),("b.mul",bad)]).unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidAbiType);
        assert_eq!(error.file, "b.mul");
        assert!(bad[error.span].contains("Node"));
    }

    #[test]
    fn two_modules_with_same_struct_name_retain_different_field_orders() {
        let left = "export struct Pair {uint n;bool flag;}
        export fn pack(uint n)->bytes{return (Pair).encode(Pair(n,true));}";
        let right = "export struct Pair {bool flag;uint n;}
        export fn pack(uint n)->bytes{return (Pair).encode(Pair(false,n));}";
        for order in ["import a from 'a.mul';import b from 'b.mul';", "import b from 'b.mul';import a from 'a.mul';"] {
            let source = format!("{order}halt concat(a.pack(callvalue()),b.pack(callvalue()));");
            let code = compile(&source, &[("a.mul", left), ("b.mul", right)]);
            let raw = [word(7),word(1),word(0),word(7)].concat();
            assert_eq!(execute(&code, 7), Returned(framed(&raw)));
        }
    }

    #[test]
    fn identical_structural_outputs_keep_the_requested_nominal_type() {
        let source = "struct A {uint n;}struct B {uint x;}
        bytes raw=bytes(callvalue());A a=((uint256)).decode(raw);
        B b=((uint256)).decode(raw);halt a.n+b.x;";
        let code = compile(source, &[]);
        assert_eq!(execute(&code, 9), Returned(word(18)));
    }

    #[test]
    fn repeated_layouts_do_not_share_values_or_skip_runtime_checks() {
        let source = "struct Pair {uint a;uint b;}
        Pair x=Pair(3,4);bytes first=(Pair).encode(x);
        x.a=callvalue();bytes second=(Pair).encode(x);
        Pair y=(Pair).decode(first);Pair z=(Pair).decode(second);
        (uint8).encode(y.a);(uint8).encode(z.a);halt y.a+z.a;";
        let code = compile(source, &[]);
        assert_eq!(execute(&code, 255), Returned(word(258)));
        assert_eq!(execute(&code, 256), Reverted(vec![]));
    }

    #[test]
    fn shared_abi_inputs_keep_namespace_outputs_and_selectors_separate() {
        let files = [
            ("usdc.json", include_str!("corpus/abis/USDC.json")),
            ("usdt.json", include_str!("corpus/abis/USDT.json")),
        ];
        let source = "import a from 'usdc.json';import b from 'usdt.json';
        b.transfer(address,uint256).decode(0x);
        bool ok=a.transfer(address,uint256).decode(bytes(callvalue()));
        if(!ok){revert;}halt concat(a.transfer(address,uint256).selector,b.approve(address,uint256).selector);";
        let code = compile(source, &files);
        assert_eq!(execute(&code, 1), Returned(framed(&[0xa9,0x05,0x9c,0xbb,0x09,0x5e,0xa7,0xb3])));
        assert_eq!(execute(&code, 2), Reverted(vec![]));
    }

    #[test]
    fn repeated_in_process_compilations_have_independent_allowances() {
        let source = format!("{}{}halt callvalue();", tree(6), repeated(6, 12, false, ""));
        let baseline = compile(&source, &[]);
        for _ in 0..8 {
            assert!(resolve("main.mul", "halt (uint257).encode(1);", &[]).is_err());
            assert_eq!(compile(&source, &[]), baseline);
        }
        assert_eq!(execute(&baseline, 19), Returned(word(19)));
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 24, failure_persistence: None, ..Default::default() })]

        #[test]
        fn live_shared_subtrees_match_independent_flattening(depth in 0usize..5, n in any::<u128>(), k in any::<u64>()) {
            let mut source = tree(depth);
            source.push_str(&format!("S0 v0=S0(callvalue(),{k});"));
            for i in 1..=depth {
                let prev = i-1;
                source.push_str(&format!("S{i} v{i}=S{i}(v{prev},v{prev});"));
            }
            source.push_str(&format!("bytes wire=(S{depth}).encode(v{depth});S{depth} r=(S{depth}).decode(wire);
            if(r{}.a!=callvalue()){{revert;}}halt wire;", ".b".repeat(depth)));
            let leaf = encode(&[AbiToken::Uint(n.into()), AbiToken::Uint(k.into())]);
            let expected = framed(&leaf.repeat(1usize << depth));
            prop_assert_eq!(execute(&compile(&source, &[]), n), Returned(expected));
        }

        #[test]
        fn identical_shapes_still_consume_each_runtime_input_in_order(
            fields in prop::collection::vec(any::<u16>(), 1..10), n in any::<u64>(),
        ) {
            let mut source = String::from("struct Item {uint x;bytes tag;}bytes data=0x;");
            let mut expected = Vec::new();
            for (i, value) in fields.iter().enumerate() {
                let tag = value.to_be_bytes();
                source.push_str(&format!("data=concat(data,(Item).encode(Item(callvalue()+{i},{})));", literal(&tag)));
                expected.extend(encode(&[AbiToken::Tuple(vec![
                    AbiToken::Uint((u128::from(n)+i as u128).into()), AbiToken::Bytes(tag.to_vec())
                ])]));
            }
            source.push_str("halt data;");
            prop_assert_eq!(execute(&compile(&source, &[]), n.into()), Returned(framed(&expected)));
        }
    }
}

