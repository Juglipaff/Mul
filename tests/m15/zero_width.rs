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
