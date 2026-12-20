#[path = "common/runtime.rs"]
mod runtime;
#[path = "common/analysis.rs"]
mod support;
mod overloads {
    use super::*;
    use mulc::sema::ErrorKind::{self, AmbiguousOverload, NoMatchingOverload};

    fn reject(source: &str, kind: ErrorKind, call: &str) {
        let err = resolve("main.mul", source, &[]).err().expect("expected rejection");
        assert_eq!(err.kind, kind, "{source}: {err}");
        assert_eq!(&source[err.span], call, "{source}");
    }

    fn orders(a: &str, b: &str, body: &str) -> [String; 2] {
        [format!("{a}{b}{body}"), format!("{b}{a}{body}")]
    }

    #[test]
    fn nested_result_selects_outer_overload_in_either_order() {
        for inner in orders(
            "fn inner(uint n)->bool{return n>0;}",
            "fn inner(bool b)->uint{return uint(b);}",
            "",
        ) {
            for outer in orders(
                "fn outer(bool b)->uint{return 10+uint(b);}",
                "fn outer(uint n)->uint{return 20+n;}",
                "halt outer(inner(callvalue()))*100+outer(inner(true));",
            ) {
                expect(&format!("{inner}{outer}"), &[
                    (0, Returned(word(1021))), (7, Returned(word(1121))),
                ]);
            }
        }
    }

    #[test]
    fn contextual_hex_literal_keeps_selected_representation() {
        for source in orders(
            "fn pick(address a,bool b)->uint{return balance(a);}",
            "fn pick(bytes data,uint n)->uint{return len(data)+n;}",
            "halt pick($echo,true)*100+pick($echo,callvalue());",
        ) {
            expect(&source, &[(3, Returned(word(12323)))]);
        }
    }

    #[test]
    fn same_array_literal_can_have_distinct_shapes_at_neighboring_calls() {
        for source in orders(
            "fn pick(uint[2] xs,bool b)->uint{return xs[0];}",
            "fn pick(uint[] xs,bytes tag)->uint{return xs[1];}",
            "halt pick([callvalue(),9],true)*10+pick([callvalue(),9],0x);",
        ) {
            expect(&source, &[(4, Returned(word(49)))]);
        }
    }

    #[test]
    fn failed_candidate_does_not_poison_nested_decode() {
        for source in orders(
            "fn pick(bool b,uint x)->uint{return 99;}",
            "fn pick(uint n,bool b)->uint{return n+1;}",
            "halt pick((uint256).decode(bytes(callvalue())),true);",
        ) {
            expect(&source, &[(2, Returned(word(3)))]);
        }
    }

    #[test]
    fn argument_effects_execute_once_in_source_order() {
        let source = "fn tick()->uint{
            (bool ok,bytes r)=call($counter,0,0x);
            if(!ok){revert;}return uint(r);
        }
        fn pair(uint a,uint b,bytes c)->uint{return 99;}
        fn pair(uint a,uint b,bool c)->uint{return a*10+b;}
        halt pair(pair(tick(),tick(),true),tick(),true)*10+tick();";
        expect(source, &[(0, Returned(word(1234)))]);
    }

    #[test]
    fn identical_names_and_offsets_in_imports_keep_separate_bindings() {
        let a = "export fn pick(uint x)->uint{return x+1;}export fn pick(bool b)->uint{return 0;}
        export fn run(uint n)->uint{return pick(pick(n));}";
        let b = a.replace("x+1", "x+2");
        let source = "import a from 'a.mul';import b from 'b.mul';
        halt a.run(callvalue())*100+b.run(callvalue());";
        let analysis = support::checked(source, &[("a.mul", a), ("b.mul", &b)]);
        let code = mulc::codegen::generate_typed(&analysis).expect("emit imported overloads");
        assert_eq!(execute(&code, 3), Returned(word(507)));
    }

    #[test]
    fn outer_parameter_does_not_disambiguate_inner_call() {
        for source in orders(
            "fn pick(uint n)->bool{return true;}",
            "fn pick(sint n)->uint{return 1;}",
            "fn take(bool b)->bool{return b;}halt take(pick(1));",
        ) {
            reject(&source, AmbiguousOverload, "pick(1)");
        }
    }

    #[test]
    fn inner_no_match_points_to_inner_call() {
        let source = "fn pick(uint n)->uint{return n;}fn pick(bool b)->uint{return 0;}
        halt pick(pick('bad'));";
        reject(source, NoMatchingOverload, "pick('bad')");
    }

    #[test]
    fn valid_inner_call_does_not_hide_outer_mismatch() {
        let source = "fn pick(uint n)->bytes{return 0x;}fn pick(bool b)->bytes{return 0x;}
        halt pick(pick(true));";
        reject(source, NoMatchingOverload, "pick(pick(true))");
    }

    #[test]
    fn only_in_range_candidate_can_win() {
        let max_uint = "115792089237316195423570985008687907853269984665640564039457584007913129639935";
        for source in orders(
            "fn pick(sint n)->uint{return 1;}",
            "fn pick(uint n)->uint{return 2;}",
            &format!("halt pick({max_uint});"),
        ) {
            expect(&source, &[(0, Returned(word(2)))]);
        }
    }

    fn nested(steps: &[bool]) -> (String, u128) {
        let mut expr = String::from("callvalue()");
        let mut delta = 0;
        for &flag in steps {
            let tag = if flag { "true" } else { "0x" };
            expr = format!("step({expr},{tag})");
            delta += if flag { 1 } else { 3 };
        }
        (expr, delta)
    }

    const BOOL_STEP: &str = "fn step(uint n,bool b)->uint{return n+1;}";
    const BYTES_STEP: &str = "fn step(uint n,bytes b)->uint{return n+3;}";

    proptest! {
        #![proptest_config(ProptestConfig { cases: 32, failure_persistence: None, ..Default::default() })]

        #[test]
        fn nested_dispatch_matches_model_across_orders(
            steps in prop::collection::vec(any::<bool>(), 1..=5),
            seed in any::<u32>(),
        ) {
            let (expr, delta) = nested(&steps);
            for source in orders(BOOL_STEP, BYTES_STEP, &format!("halt {expr};")) {
                expect(&source, &[(seed as u128, Returned(word(seed as u128 + delta)))]);
            }
        }

        #[test]
        fn neighboring_literal_contexts_are_independent(
            n in any::<u16>(), m in any::<u16>(), reverse in any::<bool>(),
        ) {
            let body = format!("halt pick({n},true)*100000+pick({m},0x);");
            let programs = orders(
                "fn pick(uint x,bool b)->uint{return x+1;}",
                "fn pick(sint x,bytes b)->uint{return uint(x)+2;}",
                &body,
            );
            let expected = (n as u128 + 1) * 100000 + m as u128 + 2;
            expect(&programs[usize::from(reverse)], &[(0, Returned(word(expected)))]);
        }

        #[test]
        fn invalid_outer_tag_always_reports_no_match(
            steps in prop::collection::vec(any::<bool>(), 1..=4), tag in any::<u16>(),
        ) {
            let (expr, _) = nested(&steps);
            let call = format!("step({expr},{tag})");
            for source in orders(BOOL_STEP, BYTES_STEP, &format!("halt {call};")) {
                reject(&source, NoMatchingOverload, &call);
            }
        }
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    mod performance {
        use super::*;
        use crate::resources::{compile, Expected};
        use tempfile::tempdir;

        #[test]
        fn increasing_depth_with_two_candidates_stays_within_budget() {
            let dir = tempdir().unwrap();
            for depth in [3, 10, 22] {
                let steps: Vec<_> = (0..depth).map(|i| i % 2 == 0).collect();
                let (expr, delta) = nested(&steps);
                let source = format!("{BOOL_STEP}{BYTES_STEP}halt {expr};");
                compile(dir.path(), &source, Expected::Value(7 + delta));
            }
        }

        #[test]
        fn more_candidates_with_shared_prefix_stay_within_budget() {
            let dir = tempdir().unwrap();
            let (expr, delta) = nested(&[true; 9]);
            for count in [2, 8, 24] {
                let mut source = String::new();
                for n in 1..count {
                    source.push_str(&format!("fn step(uint x,uint[{n}] ys)->uint{{return 99;}}"));
                }
                source.push_str(&format!("{BOOL_STEP}halt {expr};"));
                compile(dir.path(), &source, Expected::Value(7 + delta));
            }
        }

        #[test]
        fn late_mismatch_reports_diagnostic_within_budget() {
            let dir = tempdir().unwrap();
            let (expr, _) = nested(&[false; 18]);
            let source = format!("{BOOL_STEP}{BYTES_STEP}halt step({expr},7);");
            compile(dir.path(), &source, Expected::Diagnostic("NoMatchingOverload"));
        }
    }
}

mod zero_width_arrays {
    use super::*;
    use runtime::execute_measured;

    const SAFETY_LIMIT: u64 = 4_000_000;
    const COUNT: &str = "uint[0][] rows=(uint256[0][]).decode(raw);halt len(rows);";
    const ROUND_TRIP: &str = "uint[0][] rows=(uint256[0][]).decode(raw);halt (uint256[0][]).encode(rows);";
    const RUNTIME: &str = "bytes raw=concat(bytes(uint(32)),bytes(callvalue()));";
    const FIRST_OVERSIZED_COUNT: u128 = (u32::MAX as u128) / 32;
    const PAIR: &str = "struct Pair {uint[0] a;bool[0] b;}";
    const API: &str = r#"[{"type":"function","name":"read","inputs":[],"stateMutability":"view",
    "outputs":[{"type":"uint256[0][]"}]}]"#;

    fn words(values: &[u128]) -> Vec<u8> {
        values.iter().flat_map(|&n| word(n)).collect()
    }

    fn frame(count: u128) -> Vec<u8> {
        words(&[32, count])
    }

    fn nested_frame(counts: &[u8]) -> Vec<u8> {
        let mut raw = frame(counts.len() as u128);
        for i in 0..counts.len() {
            raw.extend(word(32 * (counts.len() + i) as u128));
        }
        for &count in counts {
            raw.extend(word(count.into()));
        }
        raw
    }

    fn program(source: &str) -> Vec<u8> {
        mulc::compile(source).unwrap_or_else(|e| panic!("rejected {source}: {e:#}"))
    }


    fn sources(raw: &[u8], body: &str) -> [String; 2] {
        let data = literal(raw);
        let echo = literal(&runtime::ECHO);
        [
            format!("bytes raw={data};{body}"),
            format!("(bool ok,bytes raw)=call({echo},0,{data});if(!ok){{revert 'echo';}}{body}"),
        ]
    }

    const RAGGED: &str = "uint[0][][] rows=(uint256[0][][]).decode(raw);
    halt (uint256[0][][]).encode(rows);";

    #[test]
    fn calibration() {
        let measure = |label: &str, source: &str, value, expected| {
            let (actual, gas) = execute_measured(&program(source), value, 20_000_000);
            assert_eq!(actual, expected, "{label}");
            eprintln!("{label}: {gas} gas");
        };
        for n in [0, 1, 3, 12] {
            measure(&format!("count {n}"), &format!("{RUNTIME}{COUNT}"), n, Returned(word(n)));
            for (path, source) in ["literal", "echo"].into_iter().zip(sources(&frame(n), ROUND_TRIP)) {
                measure(&format!("round trip {path} {n}"), &source, 0, returned_bytes(&frame(n)));
            }
        }
        let raw = nested_frame(&[3; 4]);
        for (path, source) in ["literal", "echo"].into_iter().zip(sources(&raw, RAGGED)) {
            measure(&format!("ragged {path}"), &source, 0, returned_bytes(&raw));
        }
        measure("pair count", &format!("{PAIR} {RUNTIME} Pair[] rows=(Pair[]).decode(raw);halt len(rows);"),
            3, Returned(word(3)));
        let raw = nested_frame(&[1, 1]);
        let source = sources(&raw, "uint[0][][] rows=(uint256[0][][]).decode(raw);halt len(rows[0]);");
        measure("nested count", &source[1], 0, Returned(word(1)));
    }

    mod correctness {
        use super::*;

        fn check(code: &[u8], value: u128, expected: &Outcome) {
            assert_eq!(&execute(code, value), expected, "callvalue={value}");
        }

        fn both(raw: &[u8], body: &str, expected: Outcome) {
            for source in sources(raw, body) {
                assert_eq!(execute(&program(&source), 0), expected, "{source}");
            }
        }

        fn reject(raw: &[u8], body: &str) {
            both(raw, body, Reverted(vec![]));
        }

        #[test]
        fn standalone_fixed_zero_has_no_abi_head_or_stack_payload() {
            both(&[], "uint[0] a=(uint256[0]).decode(raw);halt a;", Returned(vec![]));
            both(&[], "uint[0] a=(uint256[0]).decode(raw);halt (uint256[0]).encode(a);",
                returned_bytes(&[]));
        }

        #[test]
        fn fixed_zero_cannot_consume_a_spurious_word() {
            reject(&word(0), "uint[0] a=(uint256[0]).decode(raw);halt len(a);");
        }

        #[test]
        fn zero_width_fields_do_not_shift_neighboring_words() {
            let raw = words(&[11, 29]);
            both(&raw, "(uint a,uint[0] gap,uint b)=(uint256,uint256[0],uint256).decode(raw);
            halt a*100+b+len(gap);", Returned(word(1129)));
        }

        #[test]
        fn fixed_outer_dimension_preserves_logical_cardinality() {
            both(&[], "uint[0][3] a=(uint256[0][3]).decode(raw);halt len(a)*10+len(a[2]);",
                Returned(word(30)));
        }

        #[test]
        fn zero_length_dynamic_element_type_still_has_an_offset() {
            let body = "bytes[0] a=(bytes[0]).decode(raw);halt (bytes[0]).encode(a);";
            both(&word(32), body, returned_bytes(&word(32)));
            reject(&[], body);
            reject(&words(&[32, 0]), body);
        }

        #[test]
        fn equal_tail_offsets_are_canonical_after_an_empty_fixed_tail() {
            let body = "(bytes[0] a,bytes b)=(bytes[0],bytes).decode(raw);halt b;";
            let mut raw = words(&[64, 64, 1]);
            raw.push(0xab);
            raw.resize(128, 0);
            both(&raw, body, returned_bytes(&[0xab]));
            reject(&words(&[64, 96, 0, 0]), body);
        }

        #[test]
        fn dynamic_count_is_preserved_even_without_element_bytes() {
            for n in [0u32, 1, 2, 7] {
                both(&frame(n.into()), "uint[0][] rows=(uint256[0][]).decode(raw);halt rows;",
                    Returned(n.to_le_bytes().to_vec()));
            }
        }

        #[test]
        fn normal_array_of_words_still_requires_element_data() {
            reject(&frame(1), "uint[] rows=(uint256[]).decode(raw);halt len(rows);");
            both(&words(&[32, 1, 17]), "uint[] rows=(uint256[]).decode(raw);halt rows[0];",
                Returned(word(17)));
        }

        #[test]
        fn outer_and_inner_index_bounds_remain_distinct() {
            let body = "uint[0][] rows=(uint256[0][]).decode(raw);halt len(rows[1]);";
            both(&frame(2), body, Returned(word(0)));
            reject(&frame(1), body);
            reject(&frame(1), "uint[0][] rows=(uint256[0][]).decode(raw);halt rows[0][0];");
        }

        #[test]
        fn shrinking_copy_keeps_original_count_and_empty_element() {
            both(&frame(3), "uint[0][] rows=(uint256[0][]).decode(raw);
            uint[0][] copy=rows;pop(copy);halt len(rows)*100+len(copy)*10+len(rows[2]);",
                Returned(word(320)));
        }

        #[test]
        fn distinct_dynamic_arrays_each_require_their_own_count_word() {
            let body = "(uint[0][] a,uint[0][] b)=(uint256[0][],uint256[0][]).decode(raw);
            halt len(a)*10+len(b);";
            both(&words(&[64, 96, 2, 3]), body, Returned(word(23)));
            reject(&words(&[64, 64, 2]), body);
            reject(&words(&[64, 96, 2]), body);
        }

        #[test]
        fn zero_width_struct_array_round_trips() {
            let source = format!("{PAIR} {RUNTIME} Pair[] a=(Pair[]).decode(raw);
            if(len(a)!=callvalue()){{revert 'count';}}halt (Pair[]).encode(a);");
            let code = program(&source);
            for n in [0, 1, 4] {
                check(&code, n, &returned_bytes(&frame(n)));
            }
        }

        #[test]
        fn element_with_nonzero_field_requires_real_payload() {
            let body = "struct Row {uint[0] gap;uint n;} Row[] rows=(Row[]).decode(raw);halt rows[1].n;";
            both(&words(&[32, 2, 7, 19]), body, Returned(word(19)));
            reject(&words(&[32, 2, 7]), body);
        }

        #[test]
        fn every_incomplete_header_reverts() {
            let source = format!("bytes raw=slice({},0,callvalue());{COUNT}", literal(&frame(2)));
            let code = program(&source);
            for length in 0..64 {
                check(&code, length, &Reverted(vec![]));
            }
            check(&code, 64, &Returned(word(2)));
        }

        #[test]
        fn noncanonical_offsets_and_gaps_revert() {
            for offset in [0, 1, 31, 33, 64, 1 << 32, u128::MAX] {
                reject(&words(&[offset, 0]), COUNT);
            }
            reject(&words(&[64, 0, 1]), COUNT);
        }

        #[test]
        fn nested_offsets_are_relative_to_first_element_head() {
            let body = "uint[0][][] rows=(uint256[0][][]).decode(raw);
            halt len(rows[0])*10+len(rows[1]);";
            both(&nested_frame(&[2, 3]), body, Returned(word(23)));
            for (first, second) in [(32, 64), (64, 64), (96, 64), (64, 97)] {
                reject(&words(&[32, 2, first, second, 2, 3]), body);
            }
        }

        #[test]
        fn upper_count_bits_cannot_be_truncated_to_a_small_count() {
            for n in [1u128 << 32, (1u128 << 64) + 1, u128::MAX] {
                reject(&frame(n), COUNT);
            }
            reject(&[word(32), vec![255; 32]].concat(), COUNT);
        }

        proptest! {
            #![proptest_config(ProptestConfig { cases: 24, failure_persistence: None, ..Default::default() })]

            #[test]
            fn small_counts_round_trip_without_phantom_words(n in 0u128..=12) {
                let raw = frame(n);
                both(&raw, ROUND_TRIP, returned_bytes(&raw));
                check(&program(&format!("{RUNTIME}{ROUND_TRIP}")), n, &returned_bytes(&raw));
            }

            #[test]
            fn ragged_rows_preserve_each_count(counts in prop::collection::vec(0u8..=3, 0..=4)) {
                let raw = nested_frame(&counts);
                both(&raw, RAGGED, returned_bytes(&raw));
            }

            #[test]
            fn appended_data_never_becomes_an_element(n in 0u128..=5, extra in prop::collection::vec(any::<u8>(), 1..=64)) {
                reject(&[frame(n), extra].concat(), COUNT);
            }

            #[test]
            fn dirty_high_bits_revert_even_when_low_count_is_valid(
                byte in 0usize..28, bit in 0u8..8, n in 0u128..=4
            ) {
                let mut raw = frame(n);
                raw[32 + byte] |= 1u8 << bit;
                reject(&raw, COUNT);
            }

            #[test]
            fn slicing_preserves_logical_bounds(n in 0u128..=7, start in 0u128..=9, size in 0u128..=9) {
                let source = format!("{RUNTIME}uint[0][] rows=(uint256[0][]).decode(raw);
                halt len(slice(rows,{start},{size}));");
                let expected = if start + size <= n { Returned(word(size)) } else { Reverted(vec![]) };
                check(&program(&source), n, &expected);
            }
        }
    }

    mod safety {
        use super::*;

        fn bounded(code: &[u8], value: u128, expected: &Outcome) {
            let (actual, gas) = execute_measured(code, value, SAFETY_LIMIT);
            assert_eq!(&actual, expected, "callvalue={value}, gas={gas}");
        }

        fn reject(raw: &[u8], body: &str) {
            for source in sources(raw, body) {
                bounded(&program(&source), 0, &Reverted(vec![]));
            }
        }

        #[test]
        fn count_plus_storage_header_must_fit_before_iteration() {
            let code = program(&format!("{RUNTIME}{COUNT}"));
            for n in [FIRST_OVERSIZED_COUNT, 1 << 27, (1 << 27) + 1, u32::MAX as u128] {
                bounded(&code, n, &Reverted(vec![]));
            }
        }

        #[test]
        fn extreme_literal_and_external_responses_fail_within_budget() {
            reject(&frame(u32::MAX.into()), ROUND_TRIP);
        }

        #[test]
        fn unused_result_still_checks_resource_limits() {
            let code = program(&format!("{RUNTIME}uint[0][] rows=(uint256[0][]).decode(raw);halt 42;"));
            bounded(&code, 1, &Returned(word(42)));
            bounded(&code, 1 << 27, &Reverted(vec![]));
        }

        #[test]
        fn large_malformed_input_cannot_defer_trailing_data_check_until_gas_exhaustion() {
            reject(&words(&[32, 1 << 20, 0]), COUNT);
        }

        #[test]
        fn nested_zero_width_fixed_arrays_cannot_amplify_a_small_outer_count() {
            let body = "uint[0][4096][] rows=(uint256[0][4096][]).decode(raw);halt len(rows);";
            reject(&frame(1 << 16), body);
        }

        #[test]
        fn nested_dynamic_array_checks_later_inner_count() {
            reject(&words(&[32, 2, 64, 96, 1, 1 << 27]),
                "uint[0][][] rows=(uint256[0][][]).decode(raw);halt len(rows[0]);");
        }

        #[test]
        fn struct_expansion_cannot_bypass_count_checks() {
            let source = format!("{PAIR} {RUNTIME} Pair[] rows=(Pair[]).decode(raw);halt len(rows);");
            bounded(&program(&source), u32::MAX.into(), &Reverted(vec![]));
        }

        #[test]
        fn imported_function_output_obeys_the_same_budget() {
            let source = format!("import api from 'api.json';{RUNTIME}
            uint[0][] rows=api.read().decode(raw);halt len(rows);");
            let analysis = support::checked(&source, &[("api.json", API)]);
            let code = mulc::codegen::generate_typed(&analysis).expect("emit ABI result decoder");
            bounded(&code, 3, &Returned(word(3)));
            bounded(&code, 1 << 27, &Reverted(vec![]));
        }

        proptest! {
            #![proptest_config(ProptestConfig { cases: 24, failure_persistence: None, ..Default::default() })]

            #[test]
            fn unrepresentable_storage_fails_before_gas_exhaustion(n in FIRST_OVERSIZED_COUNT..=u32::MAX as u128) {
                bounded(&program(&format!("{RUNTIME}{COUNT}")), n, &Reverted(vec![]));
            }
        }
    }
}

mod imports {
    use super::*;
    use std::fs;
    use std::process::{Command, Output};
    use tempfile::{TempDir, tempdir};

    const ENTRY: &str = "project/src/main.mul";
    const OUT: &str = "out.bin";
    const ROOT: &[&str] = &["--import-root", "project"];
    const LIB: &str = "export fn answer()->uint{return 37;}";
    const PRIVATE: &str = "SYNTHETIC_OUTSIDE_CONTENT";
    const BOUNDARY: &[&str] = &["outside", "root", "denied", "restricted", "escape"];
    const LIMIT: &[&str] = &["limit", "budget", "too large", "too many"];

    struct Project(TempDir);

    impl Project {
        fn new(source: &str) -> Self {
            let dir = Self(tempdir().unwrap());
            dir.write(ENTRY, source);
            dir
        }

        fn write(&self, path: &str, data: impl AsRef<[u8]>) {
            let target = self.0.path().join(path);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, data).unwrap();
        }

        fn read(&self, path: &str) -> Option<Vec<u8>> {
            match fs::read(self.0.path().join(path)) {
                Ok(data) => Some(data),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => panic!("reading {path}: {e}"),
            }
        }

        #[cfg(unix)]
        fn link(&self, target: &str, name: &str) {
            std::os::unix::fs::symlink(target, self.0.path().join(name)).unwrap();
        }

        fn run(&self, flags: &[&str]) -> Output {
            let result = Command::new(env!("CARGO_BIN_EXE_mulc"))
                .current_dir(self.0.path())
                .args(flags)
                .args([ENTRY, OUT])
                .output()
                .expect("launch compiler");
            let err = String::from_utf8_lossy(&result.stderr);
            assert!(result.stdout.is_empty(), "unexpected stdout");
            assert!(!err.contains(PRIVATE), "outside file contents in diagnostic");
            assert!(!err.contains("panicked at"), "{err}");
            assert!(matches!(result.status.code(), Some(0 | 1)), "{flags:?}: {result:?}");
            result
        }

        fn accepts(&self, flags: &[&str], answer: u128) {
            let result = self.run(flags);
            assert!(result.status.success(), "{result:?}");
            let binary = self.read(OUT).expect("missing compiler output");
            assert_eq!(execute(&binary, 0), Returned(word(answer)));
        }

        fn rejects(&self, flags: &[&str], reasons: &[&str]) {
            let before = self.read(OUT);
            let entry = self.read(ENTRY);
            let result = self.run(flags);
            assert_eq!(result.status.code(), Some(1), "{flags:?}: {result:?}");
            let diagnostic = String::from_utf8_lossy(&result.stderr).to_lowercase();
            let first = diagnostic.lines().next().unwrap_or_default();
            assert!(reasons.iter().any(|reason| first.contains(reason)), "{diagnostic}");
            assert_eq!(self.read(OUT), before, "failed compile changed output");
            assert_eq!(self.read(ENTRY), entry, "entry changed");
        }

        fn budget(&self, bytes: usize, files: usize, answer: u128) {
            let bytes = bytes.to_string();
            let files = files.to_string();
            self.accepts(&["--import-root", "project", "--max-source-bytes", &bytes,
                "--max-source-files", &files], answer);
        }

        fn over(&self, flag: &str, limit: usize) {
            self.rejects(&["--import-root", "project", flag, &limit.to_string()], LIMIT);
        }
    }

    fn importing(path: &str) -> String {
        format!("import dep from '{path}';halt dep.answer();")
    }

    mod trusted {
        use super::*;

        #[test]
        fn shared_module_above_entry_directory_is_allowed() {
            let p = Project::new(&importing("../../shared.mul"));
            p.write("shared.mul", LIB);
            p.accepts(&[], 37);
        }

        #[test]
        fn shared_abi_above_entry_directory_is_allowed() {
            let p = Project::new("import api from '../../api.json';halt 6;");
            p.write("api.json", "[]");
            p.accepts(&[], 6);
        }

        #[cfg(unix)]
        #[test]
        fn linked_shared_module_is_allowed() {
            let p = Project::new(&importing("shared.mul"));
            p.write("shared.mul", LIB);
            p.link("../../shared.mul", "project/src/shared.mul");
            p.accepts(&[], 37);
        }

        #[test]
        fn invalid_path_syntax_and_case_remain_errors() {
            let p = Project::new("halt;");
            p.write("project/src/lib.mul", LIB);
            p.write("project/src/lib.txt", LIB);
            p.write(OUT, b"old");
            let absolute = p.0.path().join("project/src/lib.mul");
            for path in [absolute.to_str().unwrap(), r".\lib.mul", "lib.txt", "LIB.mul"] {
                p.write(ENTRY, importing(path));
                p.rejects(&[], &["invalidimport", "missing import", "invalid import"]);
            }
        }

        #[test]
        fn working_directory_cannot_supply_a_missing_module() {
            let p = Project::new(&importing("lib.mul"));
            p.write("lib.mul", LIB);
            p.rejects(&[], &["missing import"]);
        }

        #[test]
        fn output_hard_link_to_transitive_input_is_preserved() {
            let p = linked_project();
            p.rejects(&[], &["alias"]);
            assert_alias(&p);
        }
    }

    fn linked_project() -> Project {
        let p = Project::new(&importing("mid.mul"));
        p.write("project/src/mid.mul",
            "import dep from '../lib.mul';export fn answer()->uint{return dep.answer();}");
        p.write("project/lib.mul", LIB);
        fs::hard_link(p.0.path().join("project/lib.mul"), p.0.path().join(OUT)).unwrap();
        p
    }

    fn assert_alias(p: &Project) {
        assert!(same_file::is_same_file(p.0.path().join(OUT), p.0.path().join("project/lib.mul")).unwrap());
        assert_eq!(p.read("project/lib.mul").unwrap(), LIB.as_bytes());
    }

    mod restricted {
        use super::*;

        #[test]
        fn shared_module_inside_root_and_explicit_output_outside_root_are_allowed() {
            let p = Project::new(&importing("../lib.mul"));
            p.write("project/lib.mul", LIB);
            p.write("lib.mul", "export fn answer()->uint{return 99;}");
            p.accepts(ROOT, 37);
        }

        #[test]
        fn absolute_root_and_relative_root_agree() {
            let p = Project::new(&importing("../lib.mul"));
            p.write("project/lib.mul", LIB);
            let root = p.0.path().join("project");
            p.accepts(&["--import-root", root.to_str().unwrap()], 37);
            p.accepts(ROOT, 37);
        }

        #[test]
        fn entry_must_belong_to_selected_root() {
            let p = Project::new("halt 1;");
            p.write("other/lib.mul", LIB);
            p.rejects(&["--import-root", "other"], BOUNDARY);
        }

        #[test]
        fn missing_root_never_falls_back_to_trusted_mode() {
            let p = Project::new("halt 1;");
            p.rejects(&["--import-root", "absent"], &["root", "absent"]);
        }

        #[test]
        fn sibling_with_common_name_prefix_is_outside() {
            let p = Project::new(&importing("../../project-copy/lib.mul"));
            p.write("project-copy/lib.mul", LIB);
            p.write(OUT, b"previous");
            p.rejects(ROOT, BOUNDARY);
        }

        #[test]
        fn unused_abi_import_still_requires_authorization() {
            let p = Project::new("import api from '../../api.json';halt 0;");
            p.write("api.json", "[]");
            p.rejects(ROOT, BOUNDARY);
        }

        #[test]
        fn indirect_import_is_checked_relative_to_importer() {
            let p = Project::new(&importing("../lib/mid.mul"));
            p.write("project/lib/mid.mul",
                "import dep from '../../shared.mul';export fn answer()->uint{return dep.answer();}");
            p.write("shared.mul", LIB);
            p.rejects(ROOT, BOUNDARY);
        }

        #[test]
        fn outside_text_never_appears_in_source_diagnostics() {
            let p = Project::new(&importing("../../hidden.mul"));
            p.write("hidden.mul", format!("@ {PRIVATE}"));
            p.write(OUT, b"previous");
            p.rejects(ROOT, BOUNDARY);
        }

        #[test]
        fn absolute_import_inside_root_still_violates_language_rules() {
            let p = Project::new("halt;");
            let path = p.0.path().join("project/lib.mul");
            p.write("project/lib.mul", LIB);
            p.write(ENTRY, importing(path.to_str().unwrap()));
            p.rejects(ROOT, &["invalidimport", "invalid import", "absolute"]);
        }

        #[test]
        fn normalized_duplicate_paths_share_nominal_types() {
            let p = Project::new("import a from '../lib.mul';import b from '../src/../lib.mul';
            a.Box x=b.Box(17);halt x.n;");
            p.write("project/lib.mul", "export struct Box {uint n;}");
            p.accepts(ROOT, 17);
        }

        #[test]
        fn output_alias_protection_survives_restricted_loading() {
            let p = linked_project();
            p.rejects(ROOT, &["alias"]);
            assert_alias(&p);
        }

        #[cfg(unix)]
        #[test]
        fn linked_module_inside_root_is_allowed() {
            let p = Project::new(&importing("alias.mul"));
            p.write("project/lib.mul", LIB);
            p.link("../lib.mul", "project/src/alias.mul");
            p.accepts(ROOT, 37);
        }

        #[cfg(unix)]
        #[test]
        fn linked_directory_outside_root_is_rejected() {
            let p = Project::new(&importing("lib/mod.mul"));
            p.write("shared/mod.mul", LIB);
            p.link("../../shared", "project/src/lib");
            p.rejects(ROOT, BOUNDARY);
        }

        #[cfg(unix)]
        #[test]
        fn linked_abi_outside_root_is_rejected() {
            let p = Project::new("import api from 'api.json';halt 4;");
            p.write("api.json", "[]");
            p.link("../../api.json", "project/src/api.json");
            p.rejects(ROOT, BOUNDARY);
        }

        #[cfg(unix)]
        #[test]
        fn chained_links_are_checked_at_final_destination() {
            let p = Project::new(&importing("alias.mul"));
            p.write("shared.mul", LIB);
            p.link("../../shared.mul", "project/src/mid.mul");
            p.link("mid.mul", "project/src/alias.mul");
            p.rejects(ROOT, BOUNDARY);
        }

        #[cfg(unix)]
        #[test]
        fn linked_entry_cannot_select_outside_source() {
            let p = Project(tempdir().unwrap());
            p.write("main.mul", "halt 1;");
            fs::create_dir_all(p.0.path().join("project/src")).unwrap();
            p.link("../../main.mul", ENTRY);
            p.rejects(ROOT, BOUNDARY);
        }

        #[cfg(unix)]
        #[test]
        fn output_symlink_to_abi_cannot_replace_input() {
            let p = Project::new("import api from 'api.json';halt 1;");
            p.write("project/src/api.json", "[]");
            p.link("project/src/api.json", OUT);
            p.rejects(ROOT, &["alias"]);
            assert!(p.0.path().join(OUT).is_symlink());
            assert_eq!(p.read("project/src/api.json").unwrap(), b"[]");
        }
    }

    mod budgets {
        use super::*;

        #[test]
        fn entry_bytes_include_bom_and_utf8() {
            let source = "\u{feff}// λ\nhalt 8;";
            let p = Project::new(source);
            p.budget(source.len(), 1, 8);
            p.over("--max-source-bytes", source.len() - 1);
        }

        #[test]
        fn unused_abi_bytes_count_toward_total() {
            let source = "import api from 'api.json';halt 9;";
            let abi = format!("[]{}", " ".repeat(4096));
            let p = Project::new(source);
            p.write("project/src/api.json", &abi);
            let bytes = source.len() + abi.len();
            p.budget(bytes, 2, 9);
            p.over("--max-source-bytes", bytes - 1);
            p.over("--max-source-files", 1);
        }

        #[test]
        fn diamond_counts_shared_input_once() {
            let source = "import a from 'a.mul';import b from 'b.mul';halt a.get()+b.get();";
            let left = "import lib from '../lib.mul';export fn get()->uint{return lib.answer();}";
            let right = "import lib from './../lib.mul';export fn get()->uint{return lib.answer();}";
            let p = Project::new(source);
            p.write("project/src/a.mul", left);
            p.write("project/src/b.mul", right);
            p.write("project/lib.mul", LIB);
            let bytes = source.len() + left.len() + right.len() + LIB.len();
            p.budget(bytes, 4, 74);
            p.over("--max-source-files", 3);
            p.over("--max-source-bytes", bytes - 1);
        }

        #[test]
        fn unrelated_files_do_not_consume_source_budget() {
            let source = "halt 2;";
            let p = Project::new(source);
            p.write("project/src/unused.mul", " ".repeat(8192));
            p.budget(source.len(), 1, 2);
        }

        #[test]
        fn oversized_dependency_fails_before_diagnostics_expose_content() {
            let p = Project::new(&importing("lib.mul"));
            p.write("project/src/lib.mul", format!("@ {PRIVATE}{}", " ".repeat(8192)));
            p.over("--max-source-bytes", 1024);
        }
    }

    mod properties {
        use super::*;

        proptest! {
            #![proptest_config(ProptestConfig { cases: 16, failure_persistence: None, ..Default::default() })]

            #[test]
            fn trusted_relative_imports_preserve_selected_module(
                depth in 1usize..7, n in 0u16..10000
            ) {
                let prefix = "d/".repeat(depth);
                let p = Project::new(&importing(&format!("{prefix}mid.mul")));
                let path = format!("{}lib.mul", "../".repeat(depth + 1));
                p.write(&format!("project/src/{prefix}mid.mul"),
                    format!("import lib from '{path}';export fn answer()->uint{{return lib.answer();}}"));
                p.write("project/lib.mul", format!("export fn answer()->uint{{return {n};}}"));
                p.accepts(&[], n.into());
            }

            #[test]
            fn normalized_paths_respect_component_boundaries(
                depth in 1usize..6, outside in any::<bool>(), dots in 0usize..4
            ) {
                let prefix = "d/".repeat(depth);
                let p = Project::new(&importing(&format!("{prefix}mid.mul")));
                let parents = depth + 1 + usize::from(outside);
                let path = format!("{}{}lib.mul", "./".repeat(dots), "../".repeat(parents));
                p.write(&format!("project/src/{prefix}mid.mul"),
                    format!("import lib from '{path}';export fn answer()->uint{{return lib.answer();}}"));
                p.write("project/lib.mul", LIB);
                p.write("lib.mul", "export fn answer()->uint{return 98;}");
                if outside {
                    p.rejects(ROOT, BOUNDARY);
                } else {
                    p.accepts(ROOT, 37);
                }
            }

            #[test]
            fn repeated_normalized_imports_use_one_dependency_budget(
                count in 2usize..12, padding in 0usize..512
            ) {
                let mut source = String::new();
                for i in 0..count {
                    source.push_str(&format!("import a{i} from '{}lib.mul';", "./".repeat(i)));
                }
                source.push_str(&format!("halt a0.answer()+a{}.answer();", count - 1));
                let lib = format!("{LIB}{}", " ".repeat(padding));
                let p = Project::new(&source);
                p.write("project/src/lib.mul", &lib);
                p.budget(source.len() + lib.len(), 2, 74);
            }

            #[test]
            fn byte_budget_tracks_raw_bytes_across_modules(
                prefix in 0usize..256, suffix in 0usize..256
            ) {
                let source = format!("// {}\n{}", "λ".repeat(prefix), importing("lib.mul"));
                let lib = format!("// {}\n{LIB}", "🦀".repeat(suffix));
                let p = Project::new(&source);
                p.write("project/src/lib.mul", &lib);
                let total = source.len() + lib.len();
                p.budget(total, 2, 37);
                p.over("--max-source-bytes", total - 1);
            }

            #[test]
            fn file_budget_bounds_breadth_independently_of_depth(count in 2usize..20) {
                let mut source = String::new();
                for i in 0..count {
                    source.push_str(&format!("import m{i} from 'm{i}.mul';"));
                }
                source.push_str("halt m0.answer();");
                let p = Project::new(&source);
                for i in 0..count {
                    p.write(&format!("project/src/m{i}.mul"), LIB);
                }
                p.budget(source.len() + count * LIB.len(), count + 1, 37);
                p.over("--max-source-files", count);
            }

            #[cfg(unix)]
            #[test]
            fn link_chain_policy_depends_on_destination(
                length in 1usize..7, outside in any::<bool>()
            ) {
                let p = Project::new(&importing("link0.mul"));
                p.write("project/lib.mul", LIB);
                p.write("shared.mul", LIB);
                for i in 0..length {
                    let target = if i + 1 < length {
                        format!("link{}.mul", i + 1)
                    } else if outside {
                        "../../shared.mul".to_owned()
                    } else {
                        "../lib.mul".to_owned()
                    };
                    p.link(&target, &format!("project/src/link{i}.mul"));
                }
                if outside {
                    p.rejects(ROOT, BOUNDARY);
                } else {
                    p.accepts(ROOT, 37);
                }
            }
        }
    }
}

mod codegen_api {
    use super::*;
    use mulc::{codegen::generate_typed, sema::{Analysis, SemanticType}};
    use std::{fs, path::Path, process::Command};
    use tempfile::tempdir;

    fn emit(analysis: &Analysis) -> Vec<u8> {
        let generate: fn(&Analysis) -> anyhow::Result<Vec<u8>> = generate_typed;
        let code = generate(analysis).expect("generate from complete analysis");
        assert!(!code.is_empty());
        code
    }

    fn standalone(source: &str) -> Vec<u8> {
        let analysis = support::checked(source, &[]);
        let code = emit(&analysis);
        assert_eq!(code, mulc::compile(source).unwrap(), "{source}");
        assert_eq!(code, emit(&analysis), "second emission changed bytes");
        code
    }

    fn published(source: &str, imports: &[(&str, &str)]) -> Vec<u8> {
        let analysis = support::checked(source, imports);
        let code = emit(&analysis);
        let dir = tempdir().unwrap();
        let input = dir.path().join("main.mul");
        let output = dir.path().join("out.bin");
        fs::write(&input, source).unwrap();
        for (name, text) in imports {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        mulc::compile_to_file(&input, &output).unwrap();
        assert_eq!(code, fs::read(output).unwrap(), "published bytes differ");
        drop(dir);
        assert_eq!(code, emit(&analysis), "generation required original files");
        code
    }

    #[test]
    fn legacy_client_must_fail_to_import_four_argument_generator() {
        let client = tempdir().unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let manifest = format!(r#"[package]
name = "mulc-legacy-client"
version = "0.0.0"
edition = "2024"

[dependencies]
mulc = {{ path = {:?} }}
"#, root);
        fs::write(client.path().join("Cargo.toml"), manifest).unwrap();
        fs::copy(root.join("Cargo.lock"), client.path().join("Cargo.lock")).unwrap();
        fs::create_dir(client.path().join("src")).unwrap();
        fs::write(client.path().join("src/main.rs"), include_str!("fixtures/legacy_client.rs")).unwrap();
        let result = Command::new(env!("CARGO"))
            .args(["run", "--offline", "--quiet", "--message-format=json"])
            .current_dir(client.path())
            .env("CARGO_TARGET_DIR", client.path().join("target"))
            .output().expect("launch isolated Rust API consumer");
        assert!(!result.status.success(),
            "legacy and typed outputs agree, but mulc::codegen::generate is still public");
        let stdout = String::from_utf8_lossy(&result.stdout);
        let messages: Vec<serde_json::Value> = stdout.lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|m| m["reason"] == "compiler-message" && m["message"]["level"] == "error")
            .collect();
        assert!(!messages.is_empty(), "client failed without Rust diagnostics: {}",
            String::from_utf8_lossy(&result.stderr));
        for message in messages {
            let error = &message["message"];
            assert!(matches!(error["code"]["code"].as_str(), Some("E0432" | "E0603")),
                "unrelated consumer error: {error}");
            assert!(error["spans"].as_array().unwrap().iter().any(|span|
                span["is_primary"] == true && span["file_name"] == "src/main.rs"
                    && span["text"][0]["text"] == "use mulc::codegen::generate;"),
                "unexpected API failure: {error}");
        }
    }

    #[test]
    fn empty_source_is_distinct_from_missing_analysis() {
        let code = standalone("");
        assert_eq!(execute(&code, 0), Returned(vec![]));
        let missing = Analysis::default();
        let first = generate_typed(&missing).unwrap_err().to_string();
        assert!(first.to_lowercase().contains("analy"), "{first}");
        assert_eq!(generate_typed(&missing).unwrap_err().to_string(), first);
    }

    #[test]
    fn imported_module_analysis_is_not_an_entry_program() {
        let root = support::checked("import m from 'lib.mul';halt m.answer();",
            &[("lib.mul", "export fn answer()->uint{return 17;}halt 99;")]);
        let child = &root.imports["lib.mul"];
        let error = generate_typed(child).unwrap_err().to_string();
        assert!(error.to_lowercase().contains("analy"), "{error}");
        assert_eq!(execute(&emit(&root), 0), Returned(word(17)));
    }

    #[test]
    fn oversized_abi_layout_preserves_cause_and_existing_output() {
        let source = "uint[134217728] xs=(uint256[134217728]).decode(bytes(callvalue()));halt xs[0];";
        let analysis = support::checked(source, &[]);
        let error = generate_typed(&analysis).unwrap_err();
        let cause = error.root_cause().to_string();
        assert!(cause.contains("ABI"), "{error:#}");
        assert_eq!(mulc::compile(source).unwrap_err().root_cause().to_string(), cause);
        let dir = tempdir().unwrap();
        let input = dir.path().join("order.mul");
        let output = dir.path().join("order.bin");
        fs::write(&input, source).unwrap();
        fs::write(&output, b"previous").unwrap();
        let published = mulc::compile_to_file(&input, &output).unwrap_err();
        assert_eq!(published.root_cause().to_string(), cause);
        assert!(format!("{published:#}").contains("order.mul"));
        assert_eq!(fs::read(output).unwrap(), b"previous");
        assert_eq!(generate_typed(&analysis).unwrap_err().root_cause().to_string(), cause);
    }

    #[test]
    fn emission_preserves_public_type_and_constant_queries() {
        let source = "uint n=2+3;halt n*callvalue();";
        let analysis = support::checked(source, &[]);
        let start = source.find("2+3").unwrap();
        let span = start..start+3;
        for _ in 0..2 {
            assert_eq!(analysis.type_at(span.clone()), Some(&SemanticType::Uint));
            assert_eq!(analysis.constant_bytes(span.clone()), Some(word(5).as_slice()));
            assert_eq!(execute(&emit(&analysis), 7), Returned(word(35)));
        }
    }

    #[test]
    fn generated_buffers_are_independently_owned() {
        let analysis = support::checked("halt callvalue()+3;", &[]);
        let mut previous = emit(&analysis);
        let expected = previous.clone();
        previous.fill(0xff);
        assert_eq!(emit(&analysis), expected);
        drop(analysis);
        assert_eq!(execute(&expected, 8), Returned(word(11)));
    }

    #[test]
    fn aliased_transitive_imports_keep_nominal_identity_after_publication() {
        let code = published("import a from 'lib/a.mul';import t from 'types.mul';
        t.Box x=a.make(callvalue());halt x.n;", &[
            ("lib/a.mul", "import t from '../types.mul';export fn make(uint x)->t.Box{return t.Box(x+1);}"),
            ("types.mul", "export struct Box {uint n;}"),
        ]);
        assert_eq!(execute(&code, 19), Returned(word(20)));
    }

    #[test]
    fn imported_abi_keeps_selector_and_narrowing_check() {
        let api = r#"[{"type":"function","name":"read","stateMutability":"view",
        "inputs":[{"type":"uint8"}],"outputs":[]}]"#;
        let code = published("import api from 'api.json';halt api.read(uint8).encode(callvalue());",
            &[("api.json", api)]);
        let selector = ethabi::short_signature("read", &[ethabi::ParamType::Uint(8)]);
        assert_eq!(execute(&code, 255), returned_bytes(&[selector.to_vec(), word(255)].concat()));
        assert_eq!(execute(&code, 256), Reverted(vec![]));
    }

    #[test]
    fn effectful_calls_keep_order_and_exact_revert_payload() {
        let source = format!("(bool ok,bytes a)=call({},0,0x);
        (bool done,bytes b)=call({},0,0x);
        if(!ok||!done){{revert;}}if(callvalue()==0){{revert 'zero';}}halt uint(a)*10+uint(b);",
            literal(&runtime::COUNTER), literal(&runtime::COUNTER));
        let code = standalone(&source);
        assert_eq!(execute(&code, 0), Reverted([4u32.to_le_bytes().as_slice(), b"zero"].concat()));
        assert_eq!(execute(&code, 1), Returned(word(12)));
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 32, failure_persistence: None, ..Default::default() })]

        #[test]
        fn generated_arithmetic_preserves_model_and_exact_bytes(
            seed in any::<u32>(), ops in prop::collection::vec((any::<bool>(), 1u8..16), 1..10)
        ) {
            let mut expected = u128::from(seed);
            let mut source = String::from("uint x=callvalue();");
            for (multiply, value) in ops {
                if multiply {
                    source.push_str(&format!("x=x*{value};"));
                    expected *= u128::from(value);
                } else {
                    source.push_str(&format!("x=x+{value};"));
                    expected += u128::from(value);
                }
            }
            source.push_str("halt x;");
            let code = standalone(&source);
            prop_assert_eq!(execute(&code, seed.into()), Returned(word(expected)));
        }

        #[test]
        fn literal_payloads_keep_framing_and_exit_kind(
            data in prop::collection::vec(any::<u8>(), 0..97), revert in any::<bool>()
        ) {
            let op = if revert { "revert" } else { "halt" };
            let code = standalone(&format!("bytes data={};{op} data;", literal(&data)));
            let mut payload = (data.len() as u32).to_le_bytes().to_vec();
            payload.extend(data);
            let expected = if revert { Reverted(payload) } else { Returned(payload) };
            prop_assert_eq!(execute(&code, 0), expected);
        }

        #[test]
        fn interleaved_import_graphs_remain_independent(
            first in 0u16..1000, delta in 1u16..1000, input in any::<u16>()
        ) {
            let source = "import m from 'lib.mul';halt m.run(callvalue());";
            let graph = |n| {
                let lib = format!("export fn run(uint x)->uint{{return x+{n};}}");
                support::checked(source, &[("lib.mul", &lib)])
            };
            let a = graph(first);
            let b = graph(first + delta);
            let original = emit(&a);
            let expected = u128::from(input) + u128::from(first);
            prop_assert_eq!(execute(&emit(&b), input.into()), Returned(word(expected + u128::from(delta))));
            prop_assert_eq!(execute(&original, input.into()), Returned(word(expected)));
            prop_assert_eq!(emit(&a), original);
        }

        #[test]
        fn generated_fixed_array_bounds_preserve_exact_traps(
            values in prop::collection::vec(any::<u16>(), 1..9), index in 0usize..10
        ) {
            let items = values.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
            let code = standalone(&format!("uint[{}] a=[{items}];halt a[callvalue()];", values.len()));
            let expected = values.get(index).map_or_else(|| Reverted(vec![]), |n| Returned(word((*n).into())));
            prop_assert_eq!(execute(&code, index as u128), expected);
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod resources {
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
result = subprocess.run([sys.argv[1], 'main.mul', 'out.bin'])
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

    mod type_expansion {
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

    mod nesting_limits {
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
                fs::write(dir.path().join(format!("reader{i}.mul")),
                    "import t from './leaf.mul';export fn read(t.Box b)->uint{return b.n;}").unwrap();
                source.push_str(&format!("import reader{i} from 'reader{i}.mul';"));
            }
            source.push_str("leaf.Box b=leaf.Box(callvalue());halt reader0.read(b)+reader23.read(b);");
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
}


use proptest::prelude::*;
use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};
use support::{literal, resolve, word};

fn expect(source: &str, cases: &[(u128, Outcome)]) {
    let source = source.replace("$echo", &literal(&runtime::ECHO))
        .replace("$counter", &literal(&runtime::COUNTER))
        .replace("$fail", &literal(&runtime::FAIL));
    let program = mulc::compile(&source).unwrap_or_else(|e| panic!("{source}: {e:#}"));
    for (value, expected) in cases {
        assert_eq!(&execute(&program, *value), expected, "{source} with value {value}");
    }
}

fn returned_bytes(data: &[u8]) -> Outcome {
    let mut result = u32::try_from(data.len()).unwrap().to_le_bytes().to_vec();
    result.extend_from_slice(data);
    Returned(result)
}

mod call_payload_lifetime {
    use super::*;

    #[test]
    fn discarded_result_still_transfers_payload_length() {
        expect("bytes p='abc';call($echo,len(p),p);halt balance($echo);",
            &[(5, Returned(word(126))), (2, Returned(word(123)))]);
    }

    #[test]
    fn target_and_value_can_both_read_payload() {
        expect("bytes p=$echo;(bool ok,bytes reply)=call(address(p),len(p),p);
            if(!ok || balance($echo)!=143){revert;}halt reply;",
            &[(21, returned_bytes(&runtime::ECHO))]);
    }

    #[test]
    fn nested_repeated_reads_preserve_exact_payload_and_value() {
        expect("bytes p='abc';(bool ok,bytes reply)=call($echo,len(p)*2+len(p),p);
            if(!ok || balance(self())!=1){revert;}halt reply;",
            &[(10, returned_bytes(b"abc"))]);
    }

    #[test]
    fn value_side_effect_precedes_receiver_and_each_runs_once() {
        expect("fn tick()->uint{
                (bool ok,bytes r)=call($counter,0,0x);
                if(!ok){revert;}return uint(r);
            }
            bytes p='abc';(bool ok,bytes reply)=call($counter,len(p)+tick(),p);
            if(!ok || balance($counter)!=4 || uint(reply)!=2){revert;}halt tick();",
            &[(9, Returned(word(3)))]);
    }

    #[test]
    fn reverted_transfer_keeps_value_and_returns_original_payload() {
        expect("bytes p='abc';(bool ok,bytes reply)=call($fail,len(p),p);
            if(ok || balance(self())!=5){revert;}halt reply;",
            &[(5, returned_bytes(b"abc"))]);
    }

    #[test]
    fn alias_and_original_remain_readable_after_call() {
        expect("bytes p='abc';bytes q=p;(bool ok,bytes reply)=call($echo,len(q),q);
            if(!ok){revert;}halt concat(p,concat(q,reply));",
            &[(3, returned_bytes(b"abcabcabc"))]);
    }

    #[test]
    fn single_use_payload_needs_no_other_reads() {
        expect("bytes p='abc';(bool ok,bytes reply)=call($echo,1,p);
            if(!ok || balance(self())!=0){revert;}halt reply;",
            &[(1, returned_bytes(b"abc"))]);
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..Default::default() })]

        #[test]
        fn binary_payload_matches_echo_and_payment(
            data in prop::collection::vec(any::<u8>(), 0..97),
            extra in 0u128..32,
        ) {
            let cost = data.len() as u128 + extra;
            let source = format!("bytes p={};
                (bool ok,bytes reply)=call($echo,len(p)+{extra},p);
                if(!ok || balance($echo)!={} || balance(self())!=7){{revert;}}
                halt reply;", literal(&data), 123 + cost);
            expect(&source, &[(cost + 7, returned_bytes(&data))]);
        }
    }
}

mod guarded_decoding {
    use super::*;

    fn check_width(bits: u32, value: u128, pivot: u128, reversed: bool) {
        let decode = format!("(uint{bits}).decode(bytes(callvalue()))");
        let compare = if reversed {
            format!("{pivot}<{decode}")
        } else {
            format!("{decode}>{pivot}")
        };
        let result = || if value < (1u128 << bits) {
            Returned(vec![u8::from(value > pivot)])
        } else {
            Reverted(vec![])
        };
        for predicate in [compare.clone(), format!("!(!({compare}))")] {
            expect(&format!("bool valid={predicate};halt valid;"), &[(value, result())]);
        }
    }

    #[test]
    fn comparison_order_preserves_exact_narrow_integer_limits() {
        for bits in [8, 16, 24, 64, 120] {
            let limit = 1u128 << bits;
            for value in [0, limit - 1, limit, u128::MAX] {
                for reversed in [true, false] {
                    check_width(bits, value, limit - 2, reversed);
                }
            }
        }
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Encoding {
        Canonical,
        OffsetIntoHead,
        OversizedLength,
        Truncated,
        TrailingWord,
        DirtyPadding,
    }

    impl Encoding {
        const CASES: [Self; 6] = [
            Self::Canonical, Self::OffsetIntoHead, Self::OversizedLength,
            Self::Truncated, Self::TrailingWord, Self::DirtyPadding,
        ];

        fn payload(self, data: Vec<u8>) -> Vec<u8> {
            let mut raw = ethabi::encode(&[ethabi::Token::Bytes(data)]);
            match self {
                Self::Canonical => (),
                Self::OffsetIntoHead => raw[31] = 0,
                Self::OversizedLength => raw[32] = 1,
                Self::Truncated => { raw.pop(); }
                Self::TrailingWord => raw.extend([0u8; 32]),
                Self::DirtyPadding => *raw.last_mut().unwrap() = 1,
            }
            raw
        }
    }

    fn check_dynamic(data: Vec<u8>, encoding: Encoding) {
        let len = data.len();
        let raw = literal(&encoding.payload(data));
        for (guard, skipped) in [("callvalue()==0 ||", 1), ("callvalue()!=0 &&", 0)] {
            let taken = if encoding == Encoding::Canonical { Returned(vec![1]) } else { Reverted(vec![]) };
            let src = format!("bytes raw={raw};bool valid={guard}
                len((bytes).decode(raw))=={len};halt valid;");
            expect(&src, &[(0, Returned(vec![skipped])), (1, taken)]);
        }
    }

    #[test]
    fn unused_payload_still_requires_canonical_offsets_lengths_and_padding() {
        for width in [0, 1, 31, 32, 33, 63, 64, 65] {
            for encoding in Encoding::CASES {
                if width % 32 == 0 && encoding == Encoding::DirtyPadding { continue; }
                check_dynamic(vec![0xab; width], encoding);
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn narrow_comparisons_match_unsigned_range_and_order(
            bytes in 1u32..16, x in any::<u128>(), pivot in any::<u64>(),
            valid in any::<bool>(), reversed in any::<bool>(),
        ) {
            let bits = bytes * 8;
            let limit = 1u128 << bits;
            let value = if valid { x % limit } else { x | limit };
            check_width(bits, value, u128::from(pivot) % limit, reversed);
        }

        #[test]
        fn guarded_dynamic_reads_validate_only_the_taken_branch(
            data in prop::collection::vec(any::<u8>(), 0..97), mutation in 0usize..Encoding::CASES.len(),
        ) {
            let mut encoding = Encoding::CASES[mutation];
            if encoding == Encoding::DirtyPadding && data.len() % 32 == 0 {
                encoding = Encoding::Canonical;
            }
            check_dynamic(data, encoding);
        }
    }
}

mod decoded_comparisons {
    use super::*;

    #[test]
    fn condition_can_compare_decoded_integer() {
        expect("bytes raw=bytes(callvalue());if((uint256).decode(raw)>0){halt 1;}halt 0;",
            &[(0, Returned(word(0))), (1, Returned(word(1)))]);
    }

    #[test]
    fn right_operand_can_decode_integer() {
        expect("bool b=7<(uint256).decode(bytes(callvalue()));halt b;",
            &[(7, Returned(vec![0])), (8, Returned(vec![1]))]);
    }

    #[test]
    fn negated_comparison_keeps_signed_operand_type() {
        expect("bool b=!((int256).decode(bytes(callvalue()))<sint(5));halt b;",
            &[(4, Returned(vec![0])), (5, Returned(vec![1]))]);
    }

    #[test]
    fn short_circuit_skips_invalid_decode_only_when_unused() {
        expect("bool b=callvalue()==0 || (uint256).decode(0x01)>0;halt b;",
            &[(0, Returned(vec![1])), (1, Reverted(vec![]))]);
    }

    #[test]
    fn comparison_still_checks_narrow_uint_padding() {
        expect("bool b=(uint8).decode(bytes(callvalue()))==255;halt b;",
            &[(254, Returned(vec![0])), (255, Returned(vec![1])), (256, Reverted(vec![]))]);
    }

    #[test]
    fn comparison_still_rejects_trailing_bytes() {
        expect("bytes raw=concat(bytes(callvalue()),0x00);bool b=(uint256).decode(raw)>0;halt b;",
            &[(1, Reverted(vec![]))]);
    }

    #[test]
    fn incompatible_destinations_and_operands_remain_errors() {
        for source in [
            "bool b=(uint256).decode(bytes(callvalue()));halt b;",
            "uint n=(bool).decode(bytes(callvalue()));halt n;",
            "bool b=(uint256).decode(bytes(callvalue()))==true;halt b;",
        ] {
            let err = resolve("main.mul", source, &[]).err().expect("expected type error");
            assert_eq!(err.kind, mulc::sema::ErrorKind::TypeMismatch, "{source}");
        }
    }

    #[test]
    fn all_comparisons_match_explicitly_typed_temporary() {
        for (op, results) in [
            ("==", [0, 1, 0]), ("!=", [1, 0, 1]), ("<", [1, 0, 0]),
            ("<=", [1, 1, 0]), (">", [0, 0, 1]), (">=", [0, 1, 1]),
        ] {
            let cases: Vec<_> = [6, 7, 8].into_iter().zip(results)
                .map(|(n, bit)| (n, Returned(vec![bit]))).collect();
            expect(&format!("uint n=(uint256).decode(bytes(callvalue()));bool b=n{op}7;halt b;"), &cases);
            expect(&format!("bool b=(uint256).decode(bytes(callvalue())){op}7;halt b;"), &cases);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..Default::default() })]

        #[test]
        fn two_runtime_decodes_match_unsigned_ordering(a in any::<u64>(), b in any::<u64>()) {
            let input = (u128::from(a) << 64) | u128::from(b);
            expect("bytes x=bytes(callvalue()>>64);bytes y=bytes(callvalue()&18446744073709551615);
                bool result=(uint64).decode(x)<=(uint64).decode(y);halt result;",
                &[(input, Returned(vec![u8::from(a <= b)]))]);
        }
    }
}
