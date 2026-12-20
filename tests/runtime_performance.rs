#[allow(dead_code)]
mod benchmark {
    include!("../benches/performance/main.rs");

    use proptest::prelude::*;
    use std::sync::OnceLock;

    const REFERENCE: &str = include_str!("fixtures/performance_reference.txt");
    const HISTORICAL: &str = include_str!("fixtures/benchmark_baseline.txt");
    const ORDER: &str = "struct Order {address maker; uint amount; bytes memo;}";
    const ENCODE: &str = "b.submitBatch(Order[]).encode(orders)";
    const SUBMIT: &str = "submitBatch((address,uint256,bytes)[])";
    const IDENTITY: &str = "0x0000000000000000000000000000000000000004";

    include!("common/runtime_fixture.rs");

    fn case(name: &str, value: u128, expected: Vec<u8>, calls: usize, revert: bool) -> Case {
        Case {
            name: name.into(), source: String::new(), value, expected, calls, revert,
            native: vec![], hand: vec![],
        }
    }

    fn program(body: &str) -> Vec<u8> {
        let (_, imports) = fixture();
        let mut input = case("runtime workload", 0, vec![], 0, false);
        input.source = format!("import b from 'Book.json'; {ORDER} {body}");
        compile(&input, imports)
    }

    fn literal(bytes: &[u8]) -> String {
        assert_ne!(bytes.len(), 20, "address-shaped byte literal");
        format!("0x{}", hex::encode(bytes))
    }

    fn frame(bytes: &[u8]) -> Vec<u8> {
        [(bytes.len() as u32).to_le_bytes().to_vec(), bytes.to_vec()].concat()
    }

    use metrics::metric;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Cost {
        tx: u64,
        gas: u64,
        steps: u64,
        peak: u64,
        size: u64,
        calldata: u64,
        input: u64,
    }

    impl Cost {
        fn read(row: &Value, code: &[u8]) -> Self {
            let input = abi("multicall(bytes)", &[Token::Bytes(code.to_vec())]);
            let [tx, gas, size, calldata, steps, peak] =
                metrics::Cost::checked_program(row, code, &input).0;
            Self { tx, gas, steps, peak, size, calldata, input: metric(row, "calldata_bytes") }
        }

        fn overhead(self, base: Self) -> [i128; 6] {
            let fields = |c: Self| [c.gas, c.steps, c.peak, c.size, c.calldata, c.tx];
            let (a, b) = (fields(self), fields(base));
            std::array::from_fn(|i| i128::from(a[i]) - i128::from(b[i]))
        }

        fn bound(self, label: &str, base: Self, gas: u64, steps: u64, peak: u64, size: u64) {
            let delta = self.overhead(base);
            let input = 16 * (size + 32);
            let caps = [gas, steps, peak, size, input, gas + input];
            let fields = ["execution gas", "steps", "peak bytes", "program bytes", "calldata gas", "tx gas"];
            let failures = (0..6).filter(|&i| delta[i] > i128::from(caps[i]))
                .map(|i| format!("{} +{} > {}", fields[i], delta[i], caps[i])).collect::<Vec<_>>();
            assert!(failures.is_empty(), "{label}: {failures:?}, actual {self:?}, control {base:?}");
        }
    }

    fn run(code: &[u8], test: &Case) -> (Cost, engine::Effects) {
        let (row, effects) = fixture().0.measure(test, "Mul", Some(code));
        assert_eq!(metric(&row, "direct_calls"), test.calls as u64);
        if test.revert || test.calls == 0 {
            assert_eq!(metric(&row, "storage_changes"), 0);
            assert_eq!(metric(&row, "logs"), 0);
        }
        (Cost::read(&row, code), effects)
    }

    fn matched(code: &[u8], control: &[u8], test: &Case) -> (Cost, Cost) {
        let (actual, effects) = run(code, test);
        let (base, expected) = run(control, test);
        assert_eq!(effects, expected, "{} value={}: ordered calls, storage, balances and logs", test.name, test.value);
        (actual, base)
    }

    mod execution_cost {
        use super::*;

        #[test]
        fn runtime_digests_and_word_round_trips_stay_within_three_times_handwritten() {
            let (env, imports) = fixture();
            let mut codes = BTreeMap::new();
            let mut failures = Vec::new();
            let mut count = 0;
            for pair in comparisons(env).into_iter().filter(|p|
                p.name.starts_with("digest/") || p.name.starts_with("scalar_path/cast/"))
            {
                let (hand, _, _, _) = reference_programs(env, &pair);
                let mut test = case(&pair.name, pair.value, pair.expected, pair.calls, pair.revert);
                test.source = pair.source;
                let code = codes.entry(test.source.clone()).or_insert_with(|| compile(&test, imports));
                let (actual, reference) = matched(code, &hand, &test);
                if actual.gas > 3 * reference.gas || actual.tx > 3 * reference.tx {
                    failures.push((test.name, actual, reference));
                }
                count += 1;
            }
            assert!(count >= 50);
            assert!(failures.is_empty(), "{failures:?}");
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(24))]

            #[test]
            fn conditional_call_inputs_forward_last_matching_value(
                input in any::<u16>(), size in 0usize..70, second in 0u16..4,
            ) {
                let default = vec![0xf2; if size == 20 { 21 } else { size }];
                let code = program(&format!("bytes payload={};
                    if((callvalue()&3)==1){{payload=0x0102;}}
                    if((callvalue()&3)=={second}){{payload=0xff;}}
                    (bool ok,bytes reply)=call({IDENTITY},0,payload);if(!ok){{revert;}}halt reply;",
                    literal(&default)));
                let key = input & 3;
                let expected = if key == second { vec![0xff] } else if key == 1 { vec![1,2] } else { default };
                run(&code, &case("selected call", input.into(), frame(&expected), 1, false));
            }

            #[test]
            fn conditional_digest_keeps_literal_and_runtime_paths(
                payload in prop::collection::vec(any::<u8>(), 0..256), n in 1u128..100_000,
            ) {
                let code = program(&format!("bytes raw=0x{};if(callvalue()!=0){{raw=bytes(callvalue());}}
                    halt uint(keccak(raw));", hex::encode(&payload)));
                for (input, bytes) in [(0, payload), (n, word(n))] {
                    let expected = Keccak256::digest(&bytes).to_vec();
                    run(&code, &case("conditional hash", input, expected, 0, false));
                }
            }

            #[test]
            fn joining_adjacent_ranges_keeps_both_bounds_checks(
                n in 0usize..100, split in 0usize..100, width in 1usize..97,
            ) {
                let data = vec![0x67; width];
                let code = program(&format!("bytes pool=0x{};uint n=callvalue() >> 8;
                    uint cut=callvalue() & 255;
                    halt uint(keccak(concat(slice(pool,0,cut),slice(pool,cut,n-cut))));",
                    hex::encode(&data)));
                let invalid = split > n || n > width;
                let expected = if invalid { vec![] } else { Keccak256::digest(&data[..n]).to_vec() };
                run(&code, &case("adjacent ranges", (n * 256 + split) as u128, expected, 0, invalid));
            }

            #[test]
            fn nested_slice_checks_inner_and_outer_lengths_independently(
                first in 0usize..82, len in 0usize..80, start in 1usize..32,
            ) {
                let pool: Vec<u8> = (0..64).collect();
                let code = program(&format!("bytes data=0x{};
                    halt uint(keccak(slice(slice(data,0,callvalue() >> 8),{start},callvalue() & 255)));",
                    hex::encode(&pool)));
                let invalid = first > pool.len() || start + len > first;
                let expected = if invalid { vec![] } else { Keccak256::digest(&pool[start..start+len]).to_vec() };
                run(&code, &case("nested slice", (first * 256 + len) as u128, expected, 0, invalid));
            }

            #[test]
            fn repeated_branches_recheck_mutable_inputs_and_preserve_order(
                n in 0u128..50, times in 2usize..20,
            ) {
                let body = "if(x%2==0){x=x+1;}else{x=x+3;}".repeat(times);
                let code = program(&format!("uint x=callvalue();{body}halt x;"));
                let mut expected = n;
                for _ in 0..times {
                    expected += if expected % 2 == 0 { 1 } else { 3 };
                }
                run(&code, &case("changing guard", n, word(expected), 0, false));
            }
        }
    }

    mod measurement_isolation {
        use super::*;

        fn sample(data: &[u8], n: usize, revert: bool) -> (Vec<u8>, Case) {
            let exit = if revert { "revert" } else { "halt" };
            let code = program(&format!("bytes pool=0x{};bytes part=slice(pool,0,callvalue());
                (bool ok,bytes reply)=call({IDENTITY},0,part);
                if(!ok){{revert;}}{exit} reply;", hex::encode(data)));
            let input = case("identity round trip", n as u128, frame(&data[..n]), 1, revert);
            (code, input)
        }

        fn interleave(data: &[u8], n: usize, other: usize, revert: bool) {
            let (code, first) = sample(data, n, revert);
            let (alternate, second) = sample(data, other, !revert);
            let left = run(&code, &first);
            let right = run(&alternate, &second);
            assert_eq!(run(&code, &first), left);
            assert_eq!(run(&alternate, &second), right);
            assert_eq!(left.0.overhead(left.0), [0; 6]);
            let forward = left.0.overhead(right.0);
            let backward = right.0.overhead(left.0);
            assert_eq!(forward, backward.map(|v| -v));
            assert_eq!(forward[3], code.len() as i128 - alternate.len() as i128);
            assert_eq!(forward[5], forward[0] + forward[4]);
        }

        #[test]
        fn same_label_different_outcomes_and_inputs_keep_independent_measurements() {
            let data: Vec<u8> = (0..=96).collect();
            for (n, other) in [(0, 97), (31, 32), (33, 1), (64, 64)] {
                interleave(&data, n, other, false);
                interleave(&data, other, n, true);
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(10))]

            #[test]
            fn measurement_order_preserves_call_effects_and_signed_deltas(
                data in prop::collection::vec(any::<u8>(), 33..98),
                a in 0usize..98, b in 0usize..98, revert in any::<bool>(),
            ) {
                interleave(&data, a % (data.len() + 1), b % (data.len() + 1), revert);
            }
        }
    }

    mod hashing {
        use super::*;

        fn pool(n: usize) -> Vec<u8> {
            (0..n).map(|i| (73*i+17) as u8).collect()
        }

        fn prefix_program(data: &[u8], expression: &str) -> Vec<u8> {
            program(&format!("bytes pool=0x{}; uint n=callvalue();
                halt {expression};",hex::encode(data)))
        }

        fn prefix_case(data: &[u8], n: usize, framed: bool) -> Case {
            let digest = Keccak256::digest(&data[..n]);
            let expected = if framed { frame(&digest) } else { digest.to_vec() };
            case("runtime digest",n as u128,expected,0,false)
        }

        #[test]
        fn literal_digest_execution_competes_with_handwritten_hashing() {
            let (env, imports) = fixture();
            let mut widths = Vec::new();
            let mut excess = Vec::new();
            for input in catalog(env).0 {
                let Some(width) = input.name.strip_prefix("hashBlob/") else { continue };
                widths.push(width.parse::<usize>().unwrap());
                let code = compile(&input,imports);
                let (actual,hand) = matched(&code,&input.hand,&input);
                eprintln!("{} Mul={} V1={} bytes={}",input.name,actual.gas,hand.gas,actual.size);
                if actual.gas > hand.gas + 5_000 || actual.tx > hand.tx + 8_000 {
                    excess.push((input.name,actual,hand));
                }
            }
            widths.sort_unstable();
            assert!( [0,1,31,32,33,256,1024,4096].iter().all(|n| widths.contains(n)));
            assert!(excess.is_empty(),"literal hash cost above handwritten allowance: {excess:?}");
        }

        #[test]
        fn literal_digest_only_programs_have_bounded_size_and_workspace() {
            for n in [0,20,32,135,136,137,512,4096] {
                let data = pool(n);
                let digest = Keccak256::digest(&data);
                let expected = case("literal digest",0,frame(&digest),0,false);
                let control = program(&format!("halt {};",literal(&digest)));
                for source in [
                    format!("halt keccak(0x{});",hex::encode(&data)),
                    format!("bytes payload=0x{}; halt keccak(payload);",hex::encode(&data)),
                ] {
                    let (actual,ready) = matched(&program(&source),&control,&expected);
                    actual.bound(&format!("literal length {n}"),ready,2_000,700,128,64);
                }
            }
        }

        #[test]
        fn runtime_digest_catalog_limits_fixed_cost_against_handwritten_v1() {
            let (env,imports) = fixture();
            let mut programs = BTreeMap::new();
            let mut excess = Vec::new();
            let mut seen = std::collections::BTreeSet::new();
            for pair in consumer_controls::cases(env) {
                let framed = pair.name.starts_with("digest/wrap/");
                if !framed && !pair.name.starts_with("digest/hash_only/") { continue; }
                let (hand,_,_,_) = reference_programs(env,&pair);
                let mut input = case(&pair.name,pair.value,pair.expected,0,false);
                input.source = pair.source;
                let code = programs.entry(framed).or_insert_with(|| compile(&input,imports));
                let (actual,reference) = matched(code,&hand,&input);
                seen.insert((framed,pair.value));
                let allowance = if framed { 50_000 } else { 45_000 };
                eprintln!("{} Mul={} V1={} extra={}",input.name,actual.gas,reference.gas,
                    i128::from(actual.gas)-i128::from(reference.gas));
                if actual.gas > reference.gas + allowance {
                    excess.push((input.name,actual.gas,reference.gas));
                }
            }
            for n in [0,1,31,32,33,128,256,512] {
                assert!(seen.contains(&(true,n)) && seen.contains(&(false,n)));
            }
            assert!(excess.is_empty(),"runtime digest exceeds V1 allowance: {excess:?}");
        }

        #[test]
        fn runtime_digest_framing_adds_only_fixed_output_work() {
            let data = pool(4096);
            let raw = prefix_program(&data,"uint(keccak(slice(pool,0,n)))");
            let direct = prefix_program(&data,"keccak(slice(pool,0,n))");
            let converted = prefix_program(&data,"bytes(uint(keccak(slice(pool,0,n))))");
            let mut excess = Vec::new();
            for n in [0,1,31,32,33,135,136,137,512,1024,4096] {
                let (scalar,_) = run(&raw,&prefix_case(&data,n,false));
                let (bytes,round_trip) = matched(&direct,&converted,&prefix_case(&data,n,true));
                for cost in [bytes,round_trip] {
                    if cost.gas > scalar.gas + 5_000 || cost.peak > scalar.peak + 128 {
                        excess.push((n,cost,scalar));
                    }
                }
            }
            assert!(excess.is_empty(),"framed digest versus raw word: {excess:?}");
        }

        #[test]
        fn increasing_runtime_width_charges_for_hash_words_without_another_buffer() {
            let data = pool(4096);
            for (framed,expr) in [(false,"uint(keccak(slice(pool,0,n)))"),(true,"keccak(slice(pool,0,n))")] {
                let code = prefix_program(&data,expr);
                let (empty,_) = run(&code,&prefix_case(&data,0,framed));
                for n in [1usize,31,32,33,135,136,137,256,512,1024,4095,4096] {
                    let (actual,_) = run(&code,&prefix_case(&data,n,framed));
                    let words = n.div_ceil(32) as u64;
                    assert!(actual.gas <= empty.gas + 256 + 9*words,
                        "n={n} framed={framed} actual={actual:?} empty={empty:?}");
                    assert!(actual.peak <= empty.peak + 64,"n={n} {actual:?} {empty:?}");
                }
                run(&code,&case("past end",4097,vec![],0,true));
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(16))]

            #[test]
            fn arbitrary_literal_word_cost_tracks_returning_the_digest(
                data in prop::collection::vec(any::<u8>(),0..=1024),
            ) {
                let digest = Keccak256::digest(&data);
                let input = case("literal word",0,digest.to_vec(),0,false);
                let code = program(&format!("bytes payload=0x{}; halt uint(keccak(payload));",hex::encode(&data)));
                let control = program(&format!("halt uint({});",literal(&digest)));
                let (actual,ready) = matched(&code,&control,&input);
                prop_assert!(actual.size <= ready.size + 64, "actual={:?} ready={:?}",actual,ready);
                prop_assert!(actual.gas <= ready.gas + 2_000, "actual={:?} ready={:?}",actual,ready);
            }

            #[test]
            fn runtime_digest_return_cost_stays_bounded_for_variable_contents(
                a in any::<u64>(), b in any::<u64>(),
            ) {
                let direct = program("halt keccak(bytes(callvalue()));");
                let raw = program("halt uint(keccak(bytes(callvalue())));");
                for value in [a,b,!a] {
                    let digest = Keccak256::digest(word(value.into()));
                    let (scalar,_) = run(&raw,&case("scalar digest",value.into(),digest.to_vec(),0,false));
                    let (bytes,_) = run(&direct,&case("byte digest",value.into(),frame(&digest),0,false));
                    prop_assert!(bytes.gas <= scalar.gas + 5_000, "bytes={:?} scalar={:?}",bytes,scalar);
                }
            }
        }
    }

    mod equivalent_programs {
        use super::*;

        #[test]
        fn catalog_has_distinct_controls_for_each_runtime_family() {
            let pairs = comparisons(&fixture().0);
            let mut names = std::collections::BTreeSet::new();
            for pair in &pairs {
                assert!(names.insert(pair.name.as_str()), "duplicate {}", pair.name);
                assert_ne!(pair.source.trim(), pair.control.trim(), "{}", pair.name);
            }
            for family in ["layout/", "growth_control/", "retention/", "reduction/",
                           "response/", "digest/", "helper/", "scalar_path/", "lifetime/",
                           "validation/", "discard/", "transfer_cost/", "runtime_frame/", "checked_input/"] {
                assert!(names.iter().any(|name| name.starts_with(family)), "missing {family}");
            }
        }

        fn check_measurement(row: &Value, label: &str, calls: usize) {
            let m = &row[label];
            assert_eq!(m["direct_calls"], calls);
            if label != "solidity" {
                assert!(metric(m, "root_mcopy_bytes") >= metric(m, "copied_bytes"));
                assert!(m["dup_count"].is_u64());
            }
            assert!(metric(m, "steps") > 0);
            assert!(metric(m, "peak_frame_bytes") > 0);
            assert_eq!(metric(m, "tx_gas") + metric(m, "refund"),
                21_000 + metric(m, "calldata_gas") + metric(m, "execution_gas"));
        }

        fn equivalent_controls_preserve_observable_behavior(prefix: &str) {
            let (env, imports) = fixture();
            let pairs: Vec<_> = comparisons(env).into_iter().filter(|p| p.name.starts_with(prefix)).collect();
            assert!(!pairs.is_empty(), "missing {prefix}");
            let rows = compare_programs(env, imports, &pairs, "");
            assert_eq!(rows.len(), pairs.len());
            for pair in pairs {
                let row = &rows[&pair.name];
                assert_eq!(row["payload_bytes"], pair.expected.len());
                assert_eq!(row["revert"], pair.revert);
                for label in ["candidate", "control", "hand", "solidity"] {
                    check_measurement(row, label, pair.calls);
                }
                let actual = ["execution_gas", "tx_gas"].map(|key| metric(&row["candidate"], key));
                check_gas_limit(&pair.name, actual, &row["hand"], "hand");
                if pair.name.starts_with("layout/") || pair.name.starts_with("runtime_frame/") {
                    check_gas_limit(&pair.name, actual, &row["hand_runtime"], "runtime hand");
                }
            }
        }

        macro_rules! families {
            ($($name:ident => $prefix:literal),* $(,)?) => {$(
                #[test]
                fn $name() { equivalent_controls_preserve_observable_behavior($prefix); }
            )*};
        }

        families! {
            multi_tail_packing => "layout/pack/",
            malformed_layouts => "layout/invalid/",
            nested_projection => "layout/decode/nested/",
            fixed_projection => "layout/decode/fixed/",
            dynamic_projection => "layout/decode/dynamic/",
            composite_growth => "growth_control/",
            retained_roots => "retention/",
            scalar_reductions => "reduction/",
            isolated_responses => "response/probe/",
            delayed_metadata => "response/metadata/",
            forwarded_responses => "response/forward/",
            boolean_responses => "response/boolean/",
            digest_consumers => "digest/",
            dynamic_helpers => "helper/dynamic/",
            scalar_helpers => "helper/scalar/",
            arithmetic_forms => "scalar_path/",
            cast_order => "checked_input/",
            binding_lifetimes => "lifetime/",
            validation_facts => "validation/",
            discarded_computations => "discard/",
            transfers_and_constants => "transfer_cost/",
            folded_frames => "runtime_frame/",
        }

        #[test]
        fn independent_runtime_axes_remain_in_the_catalog() {
            let all = comparisons(&fixture().0);
            let names = all.iter().map(|p| p.name.as_str()).collect::<std::collections::BTreeSet<_>>();
            let require = |name: String| assert!(names.contains(name.as_str()), "missing {name}");
            for kind in ["status","length","word","abi"] {
                for success in [false,true] {
                    for width in [0,31,32,33,512] {
                        for input in [0,128] {
                            require(format!("response/probe/{kind}/{success}/{width}/{input}"));
                        }
                    }
                }
            }
            for sites in [1,2,4] {
                for steps in [11,12,13,19,20,21] {
                    require(format!("helper/scalar/{steps}/{sites}"));
                }
                for reads in [10,11,12,21,22] {
                    for width in [0,65,512] {
                        require(format!("helper/dynamic/{reads}/{sites}/{width}"));
                    }
                }
            }
            for n in [0,1,16,64] {
                for family in ["rotation","squares","recursive"] {
                    require(format!("reduction/{family}/{n}"));
                }
            }
            for n in [0,1,17,65535] {
                for form in ["reassign","single_use","cast"] {
                    require(format!("scalar_path/{form}/{n}"));
                }
                for depth in [1,4,16] {
                    for kind in ["join","constants"] {
                        require(format!("transfer_cost/{kind}/{depth}/{n}"));
                    }
                }
            }
            for rounds in [1,8,32] {
                for width in [1,3,8] { require(format!("lifetime/{rounds}/{width}")); }
            }
            for n in [0,1,16,42,64] {
                for kind in ["branch","counted"] { require(format!("discard/{kind}/{n}")); }
            }
            for count in [1,4,16] {
                for d in [1,2,17] { require(format!("validation/join/{count}/{d}")); }
            }
        }

        #[test]
        fn invariant_tail_offsets_keep_setup_and_per_row_costs_bounded() {
            let (env, imports) = fixture();
            let reference = hand::pack_with_offset_reuse("return", true);
            let mut encoder = None;
            let mut failures = Vec::new();
            let mut covered = std::collections::BTreeSet::new();
            for pair in record_layouts::cases(env) {
                if !pair.name.starts_with("layout/pack/return/") { continue; }
                let n = (pair.value & 255) as u64;
                let mut input = case(&pair.name, pair.value, pair.expected, pair.calls, pair.revert);
                input.source = pair.source;
                let code = encoder.get_or_insert_with(|| compile(&input, imports));
                let (actual, reused) = matched(code, &reference, &input);
                let cap = match n {
                    0 => 151_000,
                    1 => 323_000,
                    _ => reused.gas + 95_000 + 32_000 * n,
                };
                covered.insert((n, pair.value >> 8));
                eprintln!("{} mul={} reused={} cap={cap}", pair.name, actual.gas, reused.gas);
                if actual.gas > cap {
                    failures.push((pair.name, actual.gas, cap));
                }
            }
            for (n, left, right) in [(0,0,0),(1,31,32),(8,0,0),(8,33,0),(8,0,33),(8,33,33),(24,65,129)] {
                assert!(covered.contains(&(n, left + (right << 8))));
            }
            assert!(failures.is_empty(), "workload, execution gas, cap: {failures:?}");
        }

        #[test]
        fn second_tail_offset_reuse_preserves_runtime_layouts() {
            let (env, _) = fixture();
            let reused = hand::pack_with_offset_reuse("return", true);
            let repeated = hand::pack_with_offset_reuse("return", false);
            let mut counts = std::collections::BTreeSet::new();
            for pair in record_layouts::cases(env) {
                if !pair.name.starts_with("layout/pack/return/") { continue; }
                let count = pair.value & 255;
                counts.insert(count);
                let input = case(&pair.name, pair.value, pair.expected, pair.calls, pair.revert);
                let (once, each) = matched(&reused, &repeated, &input);
                eprintln!("{} reused={} repeated={}", pair.name, once.gas, each.gas);
                if count > 1 {
                    assert!(once.gas < each.gas, "{}", pair.name);
                }
            }
            assert!(counts.is_superset(&[0,1,8,24].into_iter().collect()));
        }

        #[test]
        fn runtime_layout_controls_use_one_program_per_operation() {
            let (env, _) = fixture();
            let mut groups = BTreeMap::<String, (Vec<u8>, usize)>::new();
            for pair in record_layouts::cases(env) {
                let code = hand::runtime_layout_reference(&pair)
                    .unwrap_or_else(|| panic!("missing runtime V1 reference for {}", pair.name));
                let depth = if pair.name.starts_with("layout/decode/") { 4 } else { 3 };
                let key = pair.name.split('/').take(depth).collect::<Vec<_>>().join("/");
                let entry = groups.entry(key.clone()).or_insert_with(|| (code.clone(), 0));
                assert_eq!(entry.0, code, "{key}: runtime reference specialized to input");
                entry.1 += 1;
                let input = case(&pair.name, pair.value, pair.expected, pair.calls, pair.revert);
                run(&code, &input);
            }
            for action in ["return","call","hash","revert","filtered","helper","reuse","snapshot"] {
                let key = format!("layout/pack/{action}");
                assert!(groups.get(&key).is_some_and(|(_, n)| *n >= 2), "{key}");
            }
            for kind in ["dynamic", "fixed", "nested"] {
                let key = format!("layout/invalid/{kind}");
                let expected = if kind == "nested" { 9 } else { 8 };
                assert_eq!(groups.get(&key).map(|(_, n)| *n), Some(expected), "{key}");
                for action in ["validate", "first", "middle", "last", "field_first", "field_last", "reencode", "iterate"] {
                    let key = format!("layout/decode/{kind}/{action}");
                    assert!(groups.get(&key).is_some_and(|(_, n)| *n >= 2), "{key}");
                }
            }
        }

        #[test]
        fn discarded_checked_conversions_do_not_skip_validation_after_mutation() {
            let pairs = scalar_controls::checked_inputs(&fixture().0);
            let mut counts = BTreeMap::new();
            for pair in &pairs {
                let family = pair.name.split('/').nth(1).unwrap();
                let flags = counts.entry(family).or_insert([false; 2]);
                flags[usize::from(pair.revert)] = true;
                let mut input = case(&pair.name, pair.value, pair.expected.clone(), 1, pair.revert);
                input.source = pair.source.clone();
                let source = compile(&input, &fixture().1);
                input.source = pair.control.clone();
                let control = compile(&input, &fixture().1);
                let (a, b) = matched(&source, &control, &input);
                a.bound(&pair.name, b, 80_000, 30_000, 1024, 4096);
            }
            for kind in ["staged", "discarded", "revalidated"] {
                assert_eq!(counts[kind], [true, true]);
            }
        }

        #[test]
        fn static_costs_count_instructions_without_decoding_push_data() {
            let mut code = Vec::new();
            let payload = [1u8; 32];
            for _ in 0..3 {
                code.extend([0, 0, 0, 0, 32]);
                code.extend(payload);
            }
            code.extend([0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 32, 2]);
            let stats = transfer_stats(&code);
            assert_eq!(stats["adjacent_pushes"], 3);
            assert_eq!(stats["repeated_words"], 2);
            assert_eq!(stats["jumps"], 0);
            assert_eq!(stats["fallthrough_jumps"], 0);
            let jump = [0,0,0,0,5,1,0,0,0,11,1,0,0,0,0,8,0,0,0,0,0,0,0,0,2];
            assert_eq!(transfer_stats(&jump)["fallthrough_jumps"], 1);
        }

        fn compare(source: &str, control: &str, value: u128, expected: u128) -> (Cost, Cost) {
            let input = case("equivalent programs", value, word(expected), 0, false);
            matched(&program(source), &program(control), &input)
        }

        fn prefix(code: &[u8]) -> usize {
            assert_eq!(code[0], 0);
            let bytes = u32::from_be_bytes(code[1..5].try_into().unwrap()) as usize;
            assert_eq!(bytes % 32, 0);
            bytes
        }

        fn check_lifetimes(rounds: usize, width: usize, input: u128) {
            let (flat, scoped, expected) = scalar_controls::bindings(rounds, width, input);
            let code = program(&flat);
            let control = program(&scoped);
            let test = case("live scalar width", input, word(expected), 0, false);
            let (a, b) = matched(&code, &control, &test);
            assert!(prefix(&code) <= prefix(&control) + 32, "{rounds} x {width}");
            assert!(a.peak <= b.peak + 128, "{a:?} vs {b:?}");
            assert!(a.size <= b.size + 64);
        }

        #[test]
        fn register_prefix_depends_on_live_width_instead_of_declaration_count() {
            for width in [1, 3, 8] {
                for rounds in [1, 8, 32] { check_lifetimes(rounds, width, 17); }
            }
        }

        #[test]
        fn repeated_checks_after_branch_joins_charge_once_per_invariant() {
            for checks in [1, 4, 16] {
                let (guarded, control) = scalar_controls::joined(checks);
                for n in [1, 2, 15, 256] {
                    let expected = 300 / n * checks as u128;
                    let (actual, base) = compare(&guarded, &control, n, expected);
                    actual.bound("joined divisor", base, 15_000, 5_000, 512, 1024);
                }
                let code = program(&guarded);
                run(&code, &case("first failure", 0, word(11), 0, true));
            }
        }

        #[test]
        fn repeated_guards_preserve_the_first_failure_on_each_mutating_backedge() {
            let make = |guard: &str| program(&format!("uint[] a=[2,4,6,8];uint i=0;uint total=0;
                uint stop=callvalue()%8;uint change=callvalue()/8;
                while{{if(i==stop){{break;}}
                    if({guard}){{revert 101;}}
                    total=total+a[i];if(i==change){{pop(a);}}
                    if({guard}){{revert 102;}}
                    total=total+a[i];i=i+1;
                }}halt total;"));
            let direct = make("i>=len(a)");
            let reversed = make("len(a)<=i");
            for change in 0u128..6 {
                for stop in 0u128..7 {
                    let (value, fail) = if stop >= 4 && change == 3 { (102,true) }
                        else if (stop >= 4 && change < 3) || stop > 4 { (101,true) }
                        else { (2*stop*(stop+1),false) };
                    let test = case("backedge mutation", change*8+stop, word(value), 0, fail);
                    let (a,b) = matched(&reversed,&direct,&test);
                    a.bound("equivalent repeated guards", b, 8_000, 3_000, 256, 512);
                }
            }
        }

        #[test]
        fn joins_keep_live_values_across_expired_bindings_and_calls() {
            let make = |scoped: bool| {
                let mut src = String::from("uint keep=callvalue()+1;uint sum=0;");
                for i in 0..24 {
                    let step = format!("uint t{i}=callvalue()+{i};
                        if(t{i}%2==0){{sum=sum+t{i};}}else{{sum=sum+2*t{i};}}");
                    if scoped { src.push_str(&format!("{{{step}}}")); } else { src.push_str(&step); }
                }
                src.push_str(&format!("(bool ok,bytes out)=call({IDENTITY},0,bytes(sum));
                    if(!ok){{revert 17;}}halt uint(out)+keep;"));
                program(&src)
            };
            let flat = make(false);
            let scoped = make(true);
            for n in [0u128,1,3,127] {
                let total = (n..n+24).map(|x| x*(1+x%2)).sum::<u128>();
                let test = case("live through join", n, word(total+n+1), 1, false);
                let (a,b) = matched(&flat,&scoped,&test);
                assert!(a.peak <= b.peak+128, "{a:?} vs {b:?}");
                assert!(prefix(&flat) <= prefix(&scoped)+64);
            }
        }

        #[test]
        fn equivalent_branch_exits_avoid_per_branch_transfer_overhead() {
            for p in scalar_controls::cases().into_iter().filter(|p| p.name.starts_with("transfer_cost/join/")) {
                let a = program(&p.source);
                let b = program(&p.control);
                let (actual, base) = matched(&a, &b, &case(&p.name, p.value, p.expected, 0, false));
                actual.bound(&p.name, base, 2_500, 1_000, 128, 128);
            }
        }

        #[test]
        fn induction_guards_do_not_repeat_validation_after_each_successful_read() {
            for n in [1, 4, 16, 32] {
                let data = (1..=n).map(|i| i.to_string()).collect::<Vec<_>>().join(",");
                let source = |condition: &str| format!("uint[] a=[{data}];uint i=0;uint sum=0;
                    while{{if({condition}){{break;}}sum=sum+a[i];i=i+1;}}halt sum;");
                let control = source("i>=len(a)");
                for guard in ["len(a)<=i", "!(i<len(a))", "!(len(a)>i)"] {
                    let (actual, base) = compare(&source(guard), &control, 1, n*(n+1)/2);
                    actual.bound(guard, base, 8_000 + n as u64 * 800, 3_000 + n as u64 * 300, 256, 512);
                }
            }
        }

        #[test]
        fn checked_casts_preserve_call_order_first_failure_and_rollback() {
            let asset = fixture().0.asset;
            let payment = format!("import t from 'Asset.json';
                (bool sent,bytes out)=call({asset:#x},0,t.transfer(address,uint256).encode(caller(),1));
                if(!sent || !t.transfer(address,uint256).decode(out)){{revert 33;}}");
            let make = |local: bool| {
                let cast = if local { "uint x=uint(data);uint y=x*3;halt y+7;" }
                    else { "halt uint(data)*3+7;" };
                let src = format!("{payment}bytes data=slice(bytes(callvalue()),0,callvalue());
                    if(callvalue()==1){{revert 55;}}{cast}");
                let mut input = case("payment before cast", 0, vec![], 1, false);
                input.source = src;
                compile(&input, &fixture().1)
            };
            let a = make(true);
            let b = make(false);
            for n in [0, 1, 31, 32, 33] {
                let expected = match n { 1 => word(55), 32 => word(103), _ => vec![] };
                matched(&a, &b, &case("checked payment", n, expected, 1, n != 32));
            }
        }

        #[test]
        fn folded_and_runtime_frames_agree_across_independent_axes() {
            let cases = scalar_controls::frames();
            let source = &cases[0].source;
            let code = program(source);
            let mut outputs = std::collections::BTreeSet::new();
            for pair in &cases {
                assert_eq!(&pair.source, source);
                let test = case(&pair.name, pair.value, pair.expected.clone(), 0, false);
                let (runtime, literal) = matched(&code, &program(&pair.control), &test);
                outputs.insert(pair.expected.clone());
                assert!(runtime.gas <= literal.gas + 750_000);
            }
            assert!(outputs.len() >= 10);
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(20))]

            #[test]
            fn runtime_entry_layouts_match_the_wire_oracle(
                count in 0usize..13, width in 0usize..=160, seed in 0usize..64
            ) {
                static CODE: OnceLock<(Vec<u8>, Vec<u8>)> = OnceLock::new();
                let (mul, hand) = CODE.get_or_init(|| (
                    program(&scalar_controls::frames()[0].source), hand::variable_entries()
                ));
                let pool = records::pool();
                let entries = (seed..seed+count).map(|id|
                    Token::Tuple(vec![num(id as u128),Token::Bytes(pool[id..id+width].to_vec())])
                ).collect();
                let value = (count | width<<8 | seed<<16) as u128;
                let expected = frame(&encode(&[Token::Array(entries)]));
                let test = case("variable single tail", value, expected, 0, false);
                let (a,b) = matched(mul, hand, &test);
                a.bound("single tail above runtime hand", b, 250_000 + count as u64*300_000,
                    90_000 + count as u64*90_000, 8192 + 1024*count as u64, 8192);
            }

            #[test]
            fn generated_blocks_reuse_only_dead_bindings(
                width in 1usize..7, rounds in 2usize..18, input in 0u128..5000
            ) {
                check_lifetimes(rounds, width, input);
            }

            #[test]
            fn equivalent_reassignments_and_casts_share_arithmetic_cost(x in any::<u64>()) {
                let expected = x as u128 * 3 + 7;
                for source in ["uint y=callvalue();y=y*3;y=y+7;halt y;",
                    "uint y=uint(bytes(callvalue()));halt y*3+7;",
                    "uint x=callvalue();uint y=x*3;uint z=y+7;halt z;"] {
                    let (actual, base) = compare(source, "halt callvalue()*3+7;", x.into(), expected);
                    actual.bound(source, base, 8_000, 3_000, 384, 512);
                }
            }

            #[test]
            fn branch_join_invalidates_only_written_facts(
                index in 0u128..6, mode in 0u128..4, earlier in any::<bool>()
            ) {
                let input = index + mode*8 + u128::from(earlier)*32;
                let code = program("uint[] a=[7,11,13,17];uint i=callvalue()%8;
                    if(i>=len(a)){revert 41;}uint x=a[i];uint mode=(callvalue()/8)%4;
                    if(mode==1){pop(a);}else if(mode==2){i=i+1;}else if(mode==3){a=[9];}
                    if(callvalue()>=32){revert 42;}halt x+a[i];");
                let data = [7u128, 11, 13, 17];
                let (expected, revert) = if index >= 4 { (word(41), true) }
                    else if earlier { (word(42), true) }
                    else {
                        let next = match mode { 1 => &data[..3], 3 => &[9u128][..], _ => &data[..] };
                        let i = index as usize;
                        match next.get(i + usize::from(mode == 2)) {
                            Some(y) => (word(data[i] + *y), false),
                            None => (vec![], true),
                        }
                    };
                run(&code, &case("mutated join", input, expected, 0, revert));
            }

            #[test]
            fn discarded_short_circuit_evaluates_only_reachable_failures(
                flag in any::<bool>(), divisor in 0u128..5, count in 0u128..10
            ) {
                let code = program("fn visit(uint n,uint d)->bool{
                    uint i=0;while{if(i>=n){break;}if(i==d){revert i+61;}i=i+1;}return true;}
                    bool dead=callvalue()%2==1 && visit(callvalue()/16,(callvalue()/2)%8);
                    halt 5;");
                let fail = flag && divisor < count;
                let value = 16*count + 2*divisor + u128::from(flag);
                run(&code, &case("discarded condition", value, word(if fail { divisor+61 } else { 5 }), 0, fail));
            }
        }
    }

    mod measurement_contract {
        use super::{Case, Env, fixture};

        fn context() -> (&'static Env, &'static std::collections::BTreeMap<String,String>) {
            let f = fixture();
            (&f.0,&f.1)
        }

        include!("common/measurement_checks.rs");

        fn cost([gas,steps,peak,size,calldata,tx]: [u64;6]) -> super::Cost {
            super::Cost { tx,gas,steps,peak,size,calldata,input:99 }
        }

        #[test]
        fn every_reference_maps_exact_names_to_tx_execution_and_input_bytes() {
            let current = super::references();
            let expected = super::REFERENCE.lines().skip(1).collect::<Vec<_>>();
            assert_eq!(expected.len(),472);
            assert_eq!(current.len(),expected.len());
            for line in expected.into_iter().rev() {
                let fields = line.split_whitespace().collect::<Vec<_>>();
                let [name,tx,execution,input] = fields[..] else { panic!("{line}") };
                assert_eq!(current[name],[tx,execution,input].map(|s| s.parse::<u64>().unwrap()),"{name}");
            }
            let mut changed = current.clone();
            changed.clear();
            assert_eq!(super::references(),current);
        }

        #[test]
        fn signed_savings_and_regressions_never_cancel_each_others_caps() {
            let base = cost([1000,2000,512,100,900,23000]);
            let at_cap = cost([1010,2020,544,108,1540,23650]);
            at_cap.bound("equal",base,10,20,32,8);
            let over = cost([1011,1,545,1,1,1]);
            let failure = catch_unwind(|| over.bound("compare/17",base,10,20,32,8)).unwrap_err();
            let message = diagnostic(failure);
            for fragment in ["compare/17","execution gas","peak","11","33"] {
                assert!(message.contains(fragment),"{message}");
            }
        }

        #[test]
        fn invalid_accounting_and_wrong_program_identity_are_rejected() {
            let case = workload(8,false);
            let code = mulc::compile(&case.source).unwrap();
            let (row,_) = context().0.measure(&case,"Mul",Some(&code));
            super::Cost::read(&row,&code);
            for pointer in ["/program/bytes","/calldata_bytes","/zero_bytes","/calldata_gas",
                            "/tx_gas","/execution_gas","/refund","/peak_frame_bytes"] {
                let mut bad = row.clone();
                let slot = bad.pointer_mut(pointer).unwrap();
                *slot = Value::from(slot.as_u64().unwrap()+1);
                assert!(catch_unwind(|| super::Cost::read(&bad,&code)).is_err(),"{pointer}");
            }
            let mut other = code.clone();
            other[0] ^= 1;
            assert!(catch_unwind(|| super::Cost::read(&row,&other)).is_err());
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(32))]

            #[test]
            fn signed_overhead_keeps_all_six_dimensions_without_narrowing(
                actual in any::<[u64;6]>(), base in any::<[u64;6]>(),
            ) {
                let delta = cost(actual).overhead(cost(base));
                for i in 0..6 {
                    prop_assert_eq!(delta[i],i128::from(actual[i])-i128::from(base[i]));
                }
                prop_assert_eq!(cost(base).overhead(cost(actual)),delta.map(|x| -x));
                prop_assert_eq!(cost(actual).overhead(cost(actual)),[0;6]);
            }

            #[test]
            fn refund_reduces_transaction_charge_without_changing_execution_work(refund in 0u64..=1000) {
                let case = workload(3,false);
                let code = mulc::compile(&case.source).unwrap();
                let (mut row,_) = context().0.measure(&case,"Mul",Some(&code));
                let before = super::Cost::read(&row,&code);
                row["refund"] = Value::from(refund);
                row["tx_gas"] = Value::from(before.tx-refund);
                let after = super::Cost::read(&row,&code);
                prop_assert_eq!(after.overhead(before),[0,0,0,0,0,-i128::from(refund)]);
            }

            #[test]
            fn current_reference_allowances_round_up_and_keep_one_word_of_input_slack(
                fields in any::<[u32;3]>(),
            ) {
                let values = fields.map(u64::from);
                let caps = super::limits(values);
                for i in 0..3 {
                    let margin = (values[i]+19)/20;
                    prop_assert_eq!(caps[i]-values[i],if i==2 { margin.max(32) } else { margin });
                }
            }
        }
    }

    fn references() -> BTreeMap<String, [u64; 3]> {
        metrics::references(REFERENCE, "case tx_gas execution_gas calldata_bytes")
    }

    #[test]
    fn current_reference_covers_every_workload_and_preserves_historical_comparisons() {
        let rows = references();
        let catalog = catalog(&fixture().0).0;
        let mut names = catalog.iter().map(|c| c.name.as_str()).collect::<Vec<_>>();
        names.sort_unstable();
        assert_eq!(names, rows.keys().map(String::as_str).collect::<Vec<_>>());
        for line in HISTORICAL.lines().skip(1) {
            let name = line.split_whitespace().next().unwrap();
            assert!(rows.contains_key(name), "missing comparison for {name}");
        }
    }

    #[test]
    fn runtime_comparisons_match_payloads_and_reuse_programs() {
        let (all, controls) = catalog(&fixture().0);
        let cases: BTreeMap<_, _> = all.iter().map(|case| (case.name.as_str(), case)).collect();
        for (name, base) in &controls {
            let case = cases[name.as_str()];
            let control = cases[base.as_str()];
            assert_eq!((case.calls, case.revert), (control.calls, control.revert), "{name}");
            if !name.contains("/mutate/") {
                assert_eq!(case.expected, control.expected, "{name}");
            }
            if !name.starts_with("pack/construct/") && !name.starts_with("pack/finalize/") {
                assert_eq!(case.value, control.value, "{name}");
            }
        }
        for (a,b) in [
            ("pack/submit/0/0", "pack/submit/8/129"),
            ("pack/return/1/0", "pack/return/16/65"),
            ("pack/variable/8/1", "pack/variable/8/129"),
            ("pack/construct/8/65", "pack/finalize/8/65"),
            ("pack/literal/8/65", "pack/construct/8/65"),
            ("decode/records/validate/0/0", "decode/records/validate/6/65"),
            ("decode/records/first/6/65", "decode/records/last/6/65"),
            ("decode/packet/reencode/1/33", "decode/packet/reencode/12/129"),
            ("growth/direct/length/8/33/255", "growth/direct/return/64/129/1"),
            ("growth/helper/length/0/0/1", "growth/helper/length/16/65/2"),
            ("growth/echo/return/8/33/255", "growth/echo/return/64/65/8"),
            ("records/repeat/8/129/0", "records/repeat/8/129/64"),
            ("records/pop/48/33/0", "records/pop/48/33/48"),
            ("records/mutate/8/0/0", "records/mutate/8/0/7"),
            ("scratch/mutate/8/129/3", "scratch/mutate/104/256/3"),
            ("ragged/hash/6/0", "ragged/hash/6/1"),
        ] {
            assert_eq!(cases[a].source, cases[b].source, "{a} vs {b}");
            assert_ne!(cases[a].value, cases[b].value, "{a} vs {b}");
        }
    }

    #[test]
    fn guarded_batch_shares_construction_for_checked_and_encoded_exits() {
        for count in [0, 1, 4, 8, 16] {
            let s = Shape { count, width: 129, offset: 127, trim: 71, seed: 255 };
            let payload = request(&s.wire(None));
            let code = guarded_program(&payload);
            let measure = |mode| {
                let input = case("conditional output", s.value() | (mode << 44), frame(&payload), 0, false);
                run(&code, &input).0
            };
            let built = measure(1u128);
            let encoded = measure(7u128);
            let n = u64::from(count);
            encoded.bound("finalization", built, 65_000 + 15_000*n + 20*s.padded(),
                22_000 + 5000*n + 6*s.padded(), 1024, 0);
        }
    }

    fn guarded_program(fallback: &[u8]) -> Vec<u8> {
        program(&format!("uint mode=callvalue() >> 44;
            if(mode!=0){{{} if(mode==7){{halt {ENCODE};}}if(mode==9){{halt orders;}}}}
            halt {};", builder("seed+i"), literal(fallback)))
    }

    fn check_guarded_batch(s: Shape, mode: u128) {
        let bad = mode != 0 && (1..=usize::from(s.count)).any(|i| {
            let w = usize::from(s.width);
            usize::from(s.offset) + w - usize::from(s.trim) * i % (w+1) > 256
        });
        let expected = if bad {
            vec![]
        } else if mode == 7 {
            frame(&request(&s.wire(None)))
        } else if mode == 9 {
            let mut rows = u32::from(s.count).to_le_bytes().to_vec();
            for i in 1..=usize::from(s.count) {
                let mut row = fixture().0.executor.as_slice().to_vec();
                row.extend(word(s.amount(i)));
                row.extend(frame(&s.memo(i)));
                rows.extend(frame(&row));
            }
            rows
        } else {
            frame(b"unused")
        };
        static CODE: OnceLock<Vec<u8>> = OnceLock::new();
        let code = CODE.get_or_init(|| guarded_program(b"unused"));
        run(code, &case("guarded batch", s.value() | (mode << 44), expected, 0, bad));
    }

    #[test]
    fn guarded_batch_checks_each_live_slice_even_if_the_array_is_discarded() {
        for count in [0, 1, 2, 4] {
            for mode in [0, 1, 7, 8, 9, 256] {
                check_guarded_batch(Shape { count, width: 63, offset: 224, trim: 32, seed: 177 }, mode);
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20))]

        #[test]
        fn guarded_batch_preserves_native_and_abi_output(
            count in 0u8..15, width in any::<u8>(), offset in any::<u8>(),
            trim in any::<u8>(), seed in any::<u8>(),
        ) {
            for mode in [0, 1, 7, 9] {
                check_guarded_batch(Shape { count, width, offset, trim, seed }, mode);
            }
        }
    }

    #[test]
    fn conditional_growth_stays_within_three_times_handwritten_gas() {
        let (env, imports) = fixture();
        let mut programs = BTreeMap::new();
        let cases = catalog(env).0;
        for test in cases.iter().filter(|c| c.name.starts_with("growth/")) {
            let code = programs.entry(&test.source).or_insert_with(|| compile(test, imports));
            let (actual, reference) = matched(code, &test.hand, test);
            assert!(actual.gas <= reference.gas * 3, "{}: {} vs {}", test.name, actual.gas, reference.gas);
            assert!(actual.tx <= reference.tx * 3, "{}: {} vs {}", test.name, actual.tx, reference.tx);
        }
        assert!(!programs.is_empty());
    }

    #[test]
    fn growth_controls_preserve_calls_and_skip_output_work() {
        let env = &fixture().0;
        let cases = catalog(env).0;
        let cases: BTreeMap<_,_> = cases.iter().map(|c| (c.name.as_str(), c)).collect();
        for form in ["direct", "echo"] {
            let code = hand::runtime_growth(&pool(), form == "echo");
            for suffix in ["0/0/1","8/0/1","8/33/255","16/65/2","64/129/1","64/65/8"] {
                let measure = |mode: &str| {
                    let c = cases[format!("growth/{form}/{mode}/{suffix}").as_str()];
                    let (special, effects) = env.measure(c, "specialized", Some(&c.hand));
                    let (runtime, observed) = env.measure(c, "runtime", Some(&code));
                    assert_eq!(observed, effects, "{}", c.name);
                    [metric(&special,"execution_gas"), metric(&runtime,"execution_gas")]
                };
                let length = measure("length");
                let full = measure("return");
                if suffix.starts_with("64/") {
                    for i in 0..2 { assert!(length[i] < full[i], "{form} {suffix} {length:?} {full:?}"); }
                }
            }
        }
    }

    fn limits([tx, gas, bytes]: [u64; 3]) -> [u64; 3] {
        [tx + tx.div_ceil(20), gas + gas.div_ceil(20), bytes + bytes.div_ceil(20).max(32)]
    }

    fn check_gas_limit(name: &str, actual: [u64; 2], reference: &Value, label: &str) {
        for (key, used) in ["execution_gas", "tx_gas"].into_iter().zip(actual) {
            let gas = metric(reference, key);
            assert!(used <= 3 * gas, "{name} {key}: {used} exceeds 3 × {label} ({gas})");
        }
    }

    #[test]
    fn catalog_preserves_reference_effects_and_current_cost_envelopes() {
        let (env, imports) = fixture();
        let rows = references();
        let mut failures = Vec::new();
        let (cases, controls) = catalog(env);
        let mut effects_by_name = BTreeMap::new();
        for test in cases {
            let code = compile(&test, imports);
            let (actual, effects) = run(&code, &test);
            let (reference, manual) = env.measure(&test, "hand", Some(&test.hand));
            let (_, native) = env.measure(&test, "Solidity", None);
            assert_eq!(effects, manual, "{} handwritten effects", test.name);
            assert_eq!(effects, native, "{} Solidity effects", test.name);
            let measured = [actual.gas, actual.tx];
            check_gas_limit(&test.name, measured, &reference, "hand");
            if test.name.starts_with("growth/") {
                let runtime = hand::runtime_growth(&records::pool(), test.name.starts_with("growth/echo"));
                let (reference, observed) = env.measure(&test, "runtime hand", Some(&runtime));
                assert_eq!(effects, observed, "{} runtime handwritten effects", test.name);
                check_gas_limit(&test.name, measured, &reference, "runtime hand");
            }
            if test.calls != 0 {
                effects_by_name.insert(test.name.clone(), effects);
            }
            let caps = limits(rows[&test.name]);
            for ((key, value), cap) in [("tx gas", actual.tx), ("execution gas", actual.gas),
                                        ("calldata bytes", actual.input)].into_iter().zip(caps) {
                if value > cap { failures.push(format!("{} {key} {value} > {cap}", test.name)); }
            }
        }
        for (name, base) in controls {
            if let Some(effects) = effects_by_name.get(&name) {
                assert_eq!(effects, &effects_by_name[&base], "{name} vs {base}");
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[derive(Debug, Clone, Copy)]
    struct Shape {
        count: u8,
        width: u8,
        offset: u8,
        trim: u8,
        seed: u8,
    }

    fn shape(count: u8, width: u8) -> Shape {
        Shape { count, width, offset: 0, trim: 0, seed: 1 }
    }

    fn pool() -> Vec<u8> {
        (0..=255).map(|n| (n * 73 + 19) as u8).collect()
    }

    impl Shape {
        fn value(self) -> u128 {
            [self.count, self.width, self.offset, self.trim, self.seed].into_iter()
                .rev().fold(0, |v, byte| (v << 8) | u128::from(byte))
        }

        fn memo(self, i: usize) -> Vec<u8> {
            let width = usize::from(self.width);
            let size = width - (usize::from(self.trim) * i % (width + 1));
            let start = usize::from(self.offset);
            pool()[start..start + size].to_vec()
        }

        fn amount(self, i: usize) -> u128 { u128::from(self.seed) + i as u128 }

        fn wire(self, bad: Option<usize>) -> Vec<u8> {
            let rows = (1..=usize::from(self.count)).map(|i| {
                let amount = if Some(i) == bad { 0 } else { self.amount(i) };
                Token::Tuple(vec![address(fixture().0.executor), num(amount), Token::Bytes(self.memo(i))])
            }).collect();
            encode(&[Token::Array(rows)])
        }

        fn padded(self) -> u64 {
            (1..=usize::from(self.count)).map(|i| self.memo(i).len().next_multiple_of(32) as u64).sum()
        }
    }

    fn inputs() -> String {
        format!("uint n=callvalue() & 255; uint width=(callvalue() >> 8) & 255;
            uint start=(callvalue() >> 16) & 255; uint trim=(callvalue() >> 24) & 255;
            uint seed=(callvalue() >> 32) & 255; bytes pool={};", literal(&pool()))
    }

    fn builder(amount: &str) -> String {
        record_loop(amount, "slice(pool,start,width-cut)")
    }

    fn record_loop(amount: &str, memo: &str) -> String {
        format!("{} Order[] orders=Order[](); uint i=0;
            while {{ if(i==n){{break;}} i=i+1;
                uint cut=(trim*i)%(width+1);
                push(orders,Order(self(),{amount},{memo}));
            }}", inputs())
    }

    fn batch(exit: &str) -> Vec<u8> {
        program(&format!("{} {exit}", builder("seed+i")))
    }

    fn request(raw: &[u8]) -> Vec<u8> {
        use ethabi::ParamType;
        let order = ParamType::Tuple(vec![ParamType::Address, ParamType::Uint(256), ParamType::Bytes]);
        let signature = ethabi::short_signature("submitBatch", &[ParamType::Array(Box::new(order))]);
        [signature.to_vec(), raw.to_vec()].concat()
    }

    fn runtime_hash(data: &[u8]) -> Vec<u8> {
        program(&format!("bytes data={};if((callvalue() >> 64)!=0){{data=bytes(callvalue());}}
            halt uint(keccak(data));", literal(data)))
    }

    #[test]
    fn hash_control_replays_distinct_inputs_on_one_binary() {
        let bytes = shape(4,33).wire(None);
        for data in [bytes.clone(), request(&bytes)] {
            let code = runtime_hash(&data);
            for value in [0, 1, 1u128 << 64, (1u128 << 64) + 1] {
                let input = if value >> 64 == 0 { data.clone() } else { word(value) };
                run(&code, &case("runtime hash control", value, Keccak256::digest(input).to_vec(), 0, false));
            }
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum Consumer { Return, Revert, Hash, DirectCall, StoredCall, StoredReturn, Helper }

    impl Consumer {
        fn exit(self, input: &str) -> String {
            match self {
                Self::Return => format!("halt {input};"),
                Self::Revert => format!("revert {input};"),
                Self::Hash => format!("halt uint(keccak({input}));"),
                Self::DirectCall => format!("(bool ok,bytes raw)=call({:#x},0,{input});if(!ok){{revert raw;}}halt uint(raw);", fixture().0.book),
                Self::StoredCall => format!("bytes data={input};(bool ok,bytes raw)=call({:#x},0,data);if(!ok){{revert raw;}}halt uint(raw);", fixture().0.book),
                Self::StoredReturn => format!("bytes data={input};halt data;"),
                Self::Helper => format!("halt {input};"),
            }
        }

        fn code(self) -> Vec<u8> {
            if matches!(self, Self::Helper) {
                program(&format!("fn pack(Order[] xs)->bytes{{return b.submitBatch(Order[]).encode(xs);}}
                    {} halt pack(orders);", builder("seed+i")))
            } else {
                batch(&self.exit(ENCODE))
            }
        }

        fn compare(self, code: &[u8], s: Shape) -> (Cost, Cost) {
            let raw = s.wire(None);
            let data = request(&raw);
            assert_eq!(&data[..4], selector(SUBMIT).as_slice());
            assert_eq!(data.len() as u64, 68 + 160 * u64::from(s.count) + s.padded());
            let call = matches!(self, Self::DirectCall | Self::StoredCall);
            let expected = match self {
                Self::DirectCall | Self::StoredCall => Keccak256::digest(&raw).to_vec(),
                Self::Hash => Keccak256::digest(&data).to_vec(),
                _ => frame(&data),
            };
            let test = case(&format!("{self:?} {s:?}"), s.value(), expected, call as usize,
                            matches!(self, Self::Revert));
            let control = if matches!(self, Self::Hash) {
                runtime_hash(&data)
            } else {
                program(&self.exit(&literal(&data)))
            };
            matched(code, &control, &test)
        }
    }

    fn check_work(consumer: Consumer, code: &[u8], s: Shape) {
        let (actual, control) = consumer.compare(code, s);
        let n = u64::from(s.count);
        let bytes = s.padded();
        actual.bound(&format!("{consumer:?} {s:?}"), control,
            200_000 + 300_000*n + 20*bytes, 65_000 + 90_000*n + 6*bytes,
            4096 + 640*n + 2*bytes, 8192);
    }

    fn shapes() -> impl Strategy<Value = Shape> {
        (0u8..=12, prop_oneof![prop::sample::select(vec![0u8,1,19,20,31,32,33,63,64,65,127,128,129]),
             0u8..=160], 0u8..=95, any::<u8>(), any::<u8>())
            .prop_map(|(count,width,offset,trim,seed)| Shape { count,width,offset,trim,seed })
    }

    #[test]
    fn one_program_varies_count_contents_width_amount_and_tail_distribution_independently() {
        let code = Consumer::Return.code();
        let base = shape(4, 65);
        let (first, _) = Consumer::Return.compare(&code, base);
        for changed in [Shape { count: 3, ..base }, Shape { width: 64, ..base },
                        Shape { offset: 7, ..base }, Shape { trim: 17, ..base }, Shape { seed: 11, ..base }] {
            assert_ne!(base.wire(None), changed.wire(None));
            let (next, _) = Consumer::Return.compare(&code, changed);
            assert_eq!((first.size, first.input, first.calldata), (next.size, next.input, next.calldata));
        }
        assert_eq!(first, Consumer::Return.compare(&code, base).0);
    }

    #[test]
    fn book_submission_replays_empty_mixed_and_full_batches_with_identical_effects() {
        for consumer in [Consumer::DirectCall, Consumer::StoredCall] {
            let code = consumer.code();
            for s in [shape(0,0), shape(1,0), shape(8,33), Shape { trim: 17, offset: 1, ..shape(8,65) }] {
                consumer.compare(&code, s);
            }
        }
    }

    #[test]
    fn rejected_first_middle_and_last_orders_match_prebuilt_rollback() {
        let send = Consumer::DirectCall;
        let code = program(&format!("{} Order[] orders=Order[]();uint i=0;
            while {{if(i==n){{break;}}i=i+1;uint amount=seed+i;
                if(i==(callvalue() >> 40)){{amount=0;}}
                push(orders,Order(self(),amount,slice(pool,start,width-(trim*i)%(width+1))));
            }} {}", inputs(), send.exit(ENCODE)));
        let s = Shape { offset: 7, trim: 11, ..shape(8,65) };
        for bad in [1usize, 4, 8] {
            let control = program(&send.exit(&literal(&request(&s.wire(Some(bad))))));
            let error = abi("Error(string)", &[Token::String("empty order".into())]);
            let test = case("rejected batch", s.value() | ((bad as u128) << 40), frame(&error), 1, true);
            matched(&code, &control, &test);
        }
    }

    macro_rules! consumer_budget {
        ($($name:ident => $kind:ident),+ $(,)?) => {$(
            #[test]
            fn $name() {
                let consumer = Consumer::$kind;
                let code = consumer.code();
                for s in [shape(1,0), shape(4,32), Shape { trim: 17, offset: 13, ..shape(8,129) }] {
                    check_work(consumer, &code, s);
                }
            }
        )+};
    }

    consumer_budget! {
        direct_book_submission_has_bounded_overhead => DirectCall,
        stored_book_submission_has_bounded_overhead => StoredCall,
        hashing_runtime_records_has_bounded_overhead => Hash,
        stored_encoding_has_bounded_overhead => StoredReturn,
        helper_return_has_bounded_overhead => Helper,
        direct_revert_has_bounded_overhead => Revert,
        direct_return_has_bounded_overhead => Return,
    }

    #[test]
    fn book_work_above_identical_prebuilt_calls_scales_with_live_payload() {
        let consumer = Consumer::DirectCall;
        let code = consumer.code();
        let mut samples = Vec::new();
        for count in [0, 1, 2, 4, 8, 16, 32] {
            let s = Shape { trim: 17, offset: 3, ..shape(count,65) };
            let (actual, direct) = consumer.compare(&code, s);
            samples.push((i128::from(count), i128::from(s.padded()), actual.overhead(direct)));
        }
        for pair in samples.windows(2) {
            let (lo, before, a) = pair[0];
            let (hi, after, b) = pair[1];
            let n = hi - lo;
            let bytes = after - before;
            for (i, cap) in [300_000*n + 20*bytes + 20_000, 90_000*n + 6*bytes + 6000,
                              640*n + 2*bytes + 512].into_iter().enumerate() {
                assert!(b[i]-a[i] <= cap, "{lo}..{hi} metric {i}, delta {} > {cap}, {samples:?}", b[i]-a[i]);
            }
        }
    }

    #[test]
    fn empty_tails_and_padding_transitions_share_the_same_encoder() {
        let code = Consumer::Return.code();
        for count in [0, 1, 8, 16] {
            check_work(Consumer::Return, &code, shape(count,0));
        }
        for width in [1,19,20,21,31,32,33,63,64,65,95,96,97,127,128,129] {
            check_work(Consumer::Return, &code, shape(4,width));
        }
    }

    fn decode_input(frames: &[Vec<u8>]) -> String {
        let mut source = format!("bytes input={};", literal(&frames[0]));
        for (i, bytes) in frames.iter().enumerate().skip(1) {
            source.push_str(&format!("if((callvalue() & 255)=={i}){{input={};}}", literal(bytes)));
        }
        format!("{source}(bool ok,bytes reply)=call({IDENTITY},0,input);if(!ok){{revert;}}")
    }

    fn decode_cases(s: Shape) -> Vec<Vec<u8>> {
        let frames = vec![s.wire(None), Shape { offset: s.offset ^ 1, seed: s.seed ^ 1, ..s }.wire(None),
            Shape { width: 0, seed: s.seed ^ 2, ..s }.wire(None)];
        assert_ne!(frames[0], frames[1]);
        frames
    }

    const DECODE: &str = "Order[] decoded=(Order[]).decode(reply);";

    fn projection(s: Shape, index: u8, budget: bool) {
        let frames = decode_cases(s);
        let init = decode_input(&frames);
        let code = program(&format!("{init}{DECODE}halt decoded[callvalue() >> 8].amount;"));
        let control = program(&format!("{init}{DECODE}halt (callvalue() >> 8)+1+({} ^ (callvalue() & 255));", s.seed));
        for variant in 0..frames.len() {
            let value = ((index as u128) << 8) | variant as u128;
            let expected = u128::from(s.seed ^ variant as u8) + u128::from(index) + 1;
            let test = case("runtime projection", value, word(expected), 1, false);
            let (actual, base) = matched(&code, &control, &test);
            if budget {
                eprintln!("projection count={} index={index} variant={variant} delta={:?}", s.count, actual.overhead(base));
                actual.bound("projection after validation", base, 100_000, 100_000/3, 1024, 8192);
            }
        }
    }

    fn decode_budget(label: &str, actual: Cost, base: Cost, count: u8, size: usize) {
        let n = u64::from(count);
        let bytes = size as u64;
        let gas = 100_000 + 70_000*n + 12*bytes;
        actual.bound(label, base, gas, gas/3, 1024 + 64*n + bytes, 8192);
    }

    #[test]
    fn projection_replays_different_external_frames_and_selected_indices() {
        for i in [0, 3, 7] {
            projection(Shape { trim: 9, ..shape(8,65) }, i, false);
        }
    }

    #[test]
    fn first_middle_and_last_projection_have_bounded_incremental_work() {
        for i in [0, 3, 7] {
            projection(Shape { trim: 9, ..shape(8,65) }, i, true);
        }
    }

    fn frame_costs(s: Shape, reencode: bool) {
        let mut frames = decode_cases(s);
        frames.push(shape(0,0).wire(None));
        frames.push(shape(1,33).wire(None));
        let init = decode_input(&frames);
        let validated = program(&format!("{init}{DECODE}halt reply;"));
        let (label, code, control) = if reencode {
            ("re-encode after validation", program(&format!("{init}{DECODE}halt (Order[]).encode(decoded);")), validated)
        } else {
            ("validation and materialization", validated, program(&format!("{init}halt reply;")))
        };
        let mut results = Vec::new();
        for (i, bytes) in frames.iter().enumerate() {
            let test = case(label, i as u128, frame(bytes), 1, false);
            let (actual, base) = matched(&code, &control, &test);
            eprintln!("{label} variant={i} bytes={} gas={} control={} delta={:?}",
                bytes.len(), actual.gas, base.gas, actual.overhead(base));
            results.push((actual, base));
        }
        for ((actual, base), (bytes, count)) in results.into_iter().zip(frames.iter().zip([s.count,s.count,s.count,0,1])) {
            decode_budget(label, actual, base, count, bytes.len());
        }
    }

    #[test]
    fn canonical_validation_cost_above_raw_forwarding() {
        frame_costs(Shape { trim: 5, ..shape(6,65) }, false);
    }

    #[test]
    fn validated_reencoding_matches_forwarding_runtime_frames() {
        frame_costs(Shape { trim: 5, ..shape(6,65) }, true);
    }

    #[test]
    fn malformed_unselected_tail_fails_before_forwarding_or_projection() {
        let valid = shape(4,33).wire(None);
        let mut padding = valid.clone();
        *padding.last_mut().unwrap() = 1;
        let mut offset = valid.clone();
        offset[64 + 4*32 - 1] ^= 1;
        let mut trailing = valid.clone();
        trailing.extend([0;32]);
        let frames = vec![valid.clone(), padding, offset, trailing, valid[..valid.len()-1].to_vec()];
        let init = decode_input(&frames);
        for (exit, expected) in [("halt reply;", frame(&valid)),
                                  ("halt (callvalue() >> 8)+1+(1 ^ (callvalue() & 255));", word(2)),
                                  ("halt decoded[0].amount;", word(2)),
                                  ("halt (Order[]).encode(decoded);", frame(&valid))] {
            let code = program(&format!("{init}{DECODE}{exit}"));
            run(&code, &case("canonical input", 0, expected, 1, false));
            for i in 1..frames.len() {
                run(&code, &case("noncanonical input", i as u128, vec![], 1, true));
            }
        }
    }

    fn heterogeneous_source(data: &[Vec<u8>], exit: &str) -> Vec<u8> {
        let mut bank = Vec::<u8>::new();
        let mut starts = Vec::new();
        let mut widths = Vec::new();
        for item in data {
            starts.push(bank.len().to_string());
            widths.push(item.len().to_string());
            bank.extend_from_slice(item);
        }
        bank.extend([0; 21]);
        program(&format!("struct Row {{uint id; bytes memo;}}
            bytes bank={}; uint[] starts=[{}]; uint[] widths=[{}];
            uint n=callvalue() & 255; uint salt=callvalue() >> 8;
            Row[] rows=Row[]();uint i=0;
            while {{if(i==n){{break;}}uint k=(i+salt)%len(widths);
                push(rows,Row(salt+i,slice(bank,starts[k],widths[k])));i=i+1;}}
            {exit}", literal(&bank), starts.join(","), widths.join(",")))
    }

    fn ragged(data: &[Vec<u8>], hash: bool) {
        let exit = if hash { "halt uint(keccak((Row[]).encode(rows)));" } else { "halt (Row[]).encode(rows);" };
        let code = heterogeneous_source(data, exit);
        let mut samples = Vec::new();
        for (count, salt) in [(0,0), (data.len(),0), (data.len(),1), (data.len()+1,3)] {
            let rows = (0..count).map(|i| Token::Tuple(vec![
                num((salt+i) as u128), Token::Bytes(data[(i+salt)%data.len()].clone())
            ])).collect();
            let raw = encode(&[Token::Array(rows)]);
            let (control, expected) = if hash {
                (runtime_hash(&raw), Keccak256::digest(&raw).to_vec())
            } else {
                (program(&format!("halt {};", literal(&raw))), frame(&raw))
            };
            let test = case("rotated runtime rows", (count | salt << 8) as u128, expected, 0, false);
            let (actual, base) = matched(&code, &control, &test);
            samples.push((actual, base, count as u64, raw.len() as u64));
        }
        for (actual, base, n, bytes) in samples {
            let bank = data.iter().map(|v| v.len() as u64 + 64).sum::<u64>();
            actual.bound("rotated runtime rows", base, 300_000+300_000*n+20*bytes,
                90_000+90_000*n+6*bytes, 4096+bank+640*n+2*bytes, 8192+bank);
        }
    }

    #[test]
    fn heterogeneous_tuple_packing_uses_runtime_indices_and_amounts() {
        ragged(&[vec![], vec![0xff;31], vec![1;32], vec![7;33], vec![9;65]], false);
    }

    #[test]
    fn hashed_frame_changes_with_runtime_row_order() {
        ragged(&[vec![0;20], vec![0xaa;64], vec![], vec![1;129]], true);
    }

    fn compare_forms(label: &str, left: &[u8], right: &[u8], value: u128, expected: Vec<u8>) {
        let test = case(label, value, expected, 0, false);
        let (a, b) = matched(left, right, &test);
        for (actual, base) in [(a,b), (b,a)] {
            actual.bound(label, base, 20_000 + base.gas/4, 6500 + base.steps/4,
                         512 + base.peak/4, 512 + base.size/4);
        }
    }

    fn filter(branch: bool) -> Vec<u8> {
        let append = "push(orders,Order(self(),seed+i,slice(pool,start,width-(trim*i)%(width+1))));";
        let body = if branch {
            format!("if(i%3!=1){{{append}}}")
        } else {
            format!("if(i%3==1){{continue;}}{append}")
        };
        program(&format!("{} Order[] orders=Order[]();uint i=0;
            while {{if(i==n){{break;}}i=i+1;{body}}}halt {ENCODE};", inputs()))
    }

    fn filtered(s: Shape) {
        let rows = (1..=usize::from(s.count)).filter(|i| i%3 != 1).map(|i|
            Token::Tuple(vec![address(fixture().0.executor),num(s.amount(i)),Token::Bytes(s.memo(i))])
        ).collect();
        let data = request(&encode(&[Token::Array(rows)]));
        compare_forms("branch vs continue", &filter(true), &filter(false), s.value(), frame(&data));
    }

    fn fixed_and_runtime(width: usize, count: u8) {
        let mut bytes = pool()[..width].to_vec();
        let memo = if width == 20 {
            bytes.push(0);
            format!("slice({},0,20)", literal(&bytes))
        } else { literal(&bytes) };
        let encode = |field: &str| program(&format!("{} halt {ENCODE};", record_loop("seed+i+start+cut", field)));
        let fixed = encode(&memo);
        let runtime = encode("slice(pool,start,width-cut)");
        let s = shape(count, width as u8);
        let test = case("equal effective widths", s.value(), frame(&request(&s.wire(None))), 0, false);
        let (actual, base) = matched(&runtime, &fixed, &test);
        actual.bound("runtime vs fixed", base, base.gas, base.steps, 1024, 4096);
    }

    #[test]
    fn equivalent_direct_local_and_helper_encodings_share_a_cost_envelope() {
        let direct = Consumer::Return.code();
        for form in [Consumer::StoredReturn, Consumer::Helper] {
            let other = form.code();
            for s in [shape(0,0), shape(1,32), Shape { trim: 13, ..shape(8,65) }] {
                compare_forms("encoding consumer", &other, &direct, s.value(), frame(&request(&s.wire(None))));
            }
        }
    }

    #[test]
    fn branch_and_continue_preserve_the_same_selected_work() {
        filtered(Shape { trim: 17, ..shape(12,65) });
    }

    #[test]
    fn same_payload_with_fixed_and_runtime_lengths_at_word_boundaries() {
        for width in [0,1,20,31,32,33,63,64,65,129] { fixed_and_runtime(width, 8); }
    }

    #[test]
    fn construction_and_finalization_are_reported_separately_from_standalone_cost() {
        let direct = Consumer::Return.code();
        let mut samples = Vec::new();
        for count in [0,1,4,8,16] {
            let s = Shape { trim: 11, ..shape(count,65) };
            let data = request(&s.wire(None));
            let output = frame(&data);
            let code = program(&format!("uint path=callvalue() >> 40;
                if(path!=0){{ {}
                    if(path==2){{halt {ENCODE};}}
                    if(path==3){{halt orders;}}
                }} halt {};", builder("seed+i"), literal(&data)));
            let measure = |path: u128, expected: Vec<u8>| {
                run(&code, &case("matched paths", s.value() | (path<<40), expected, 0, false)).0
            };
            let mut native = u32::from(count).to_le_bytes().to_vec();
            for i in 1..=usize::from(count) {
                let record = [fixture().0.executor.as_slice().to_vec(), word(s.amount(i)), frame(&s.memo(i))].concat();
                native.extend(frame(&record));
            }
            measure(3, native);
            let literal = measure(0, output.clone());
            let built = measure(1, output.clone());
            let full = measure(2, output.clone());
            let standalone = run(&direct, &case("standalone", s.value(), output, 0, false)).0;
            let construction = built.overhead(literal);
            let finish = full.overhead(built);
            let combined = full.overhead(literal);
            for i in 0..6 { assert_eq!(combined[i], construction[i] + finish[i]); }
            for i in [3,4] { assert_eq!((construction[i],finish[i]), (0,0)); }
            eprintln!("{s:?} standalone={standalone:?} return={literal:?} build={built:?} full={full:?} construction={construction:?} finalization={finish:?}");
            samples.push((s, standalone, literal, built, full));
        }
        for (s, standalone, literal, built, full) in samples {
            let n = u64::from(s.count);
            let bytes = s.padded();
            let gas = 200_000 + 300_000*n + 20*bytes;
            let steps = 65_000 + 90_000*n + 6*bytes;
            assert!(standalone.gas <= gas && standalone.steps <= steps, "{s:?} {standalone:?}");
            built.bound("construction", literal, gas, steps, 2048 + 320*n + bytes, 0);
            full.bound("combined", literal, gas, steps, 3072 + 640*n + 2*bytes, 0);
            full.bound("finalization", built, 65_000 + 15_000*n + 20*bytes,
                       22_000 + 5000*n + 6*bytes, 1024, 0);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 12, max_shrink_iters: 12, failure_persistence: None, ..Default::default()
        })]

        #[test]
        fn changing_runtime_inputs_keeps_one_program_and_exact_outputs(s in shapes()) {
            let code = Consumer::Return.code();
            let changed = Shape { count: s.count + 1, trim: s.trim ^ 7, ..s };
            prop_assert_ne!(s.wire(None), changed.wire(None));
            let first = Consumer::Return.compare(&code, s).0;
            let second = Consumer::Return.compare(&code, changed).0;
            prop_assert_eq!((first.size, first.input, first.calldata), (second.size, second.input, second.calldata));
            prop_assert_eq!(first, Consumer::Return.compare(&code, s).0);
        }

        #[test]
        fn generated_book_inputs_have_exact_effects_for_both_call_forms(s in shapes()) {
            for consumer in [Consumer::DirectCall, Consumer::StoredCall] {
                let code = consumer.code();
                consumer.compare(&code, shape(0,0));
                consumer.compare(&code, s);
            }
        }

        #[test]
        fn generated_book_cost_excludes_the_matched_contract_work(s in shapes()) {
            let consumer = Consumer::DirectCall;
            check_work(consumer, &consumer.code(), s);
        }

        #[test]
        fn generated_ragged_rows_match_independent_abi_and_cost_bounds(
            data in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..98), 2..9)
        ) {
            ragged(&data, false);
        }

        #[test]
        fn runtime_projection_validates_different_frames_at_any_index(s in shapes(), pick in any::<u8>()) {
            let s = Shape { count: s.count.max(1), ..s };
            projection(s, pick % s.count, true);
        }

        #[test]
        fn generated_filter_forms_have_comparable_cost(s in shapes()) {
            filtered(s);
        }

        #[test]
        fn equivalent_runtime_widths_do_not_multiply_work(width in 0usize..=129, count in 1u8..=12) {
            fixed_and_runtime(width, count);
        }

        #[test]
        fn scalar_expressions_locals_and_helpers_preserve_cost_and_values(
            x in any::<u64>(), multiplier in 1u32..256, addend in 1u32..256
        ) {
            let direct = program(&format!("halt callvalue()*{multiplier}+{addend};"));
            let local = program(&format!("uint x=callvalue();uint y=x*{multiplier};uint z=y+{addend};halt z;"));
            let helper = program(&format!("fn f(uint x)->uint{{return x*{multiplier}+{addend};}}halt f(callvalue());"));
            for value in [0, u128::from(x)] {
                let expected = word(value*u128::from(multiplier)+u128::from(addend));
                compare_forms("local scalar", &local, &direct, value, expected.clone());
                compare_forms("helper scalar", &helper, &direct, value, expected);
            }
        }

        #[test]
        fn signed_cost_deltas_preserve_improvements_and_regressions(a in any::<[u64;6]>(), b in any::<[u64;6]>()) {
            let cost = |v: [u64;6]| Cost {gas:v[0],steps:v[1],peak:v[2],size:v[3],calldata:v[4],tx:v[5],input:0};
            let delta = cost(a).overhead(cost(b));
            for i in 0..6 {
                prop_assert_eq!(i128::from(b[i])+delta[i], i128::from(a[i]));
                prop_assert_eq!(delta[i], -cost(b).overhead(cost(a))[i]);
            }
        }
    }

    mod composite_materialization {
        use super::*;

        const PACKET: &str = "struct Packet {Order[] orders; bytes note;}";
        const EDIT_ALL: &str = "uint i=0;while{if(i==len(decoded)){break;}
            decoded[i].amount=decoded[i].amount+1;i=i+1;}";

        #[derive(Clone, Debug)]
        struct Row {
            amount: u128,
            memo: Vec<u8>,
        }

        impl Row {
            fn token(&self) -> Token {
                Token::Tuple(vec![address(fixture().0.executor), num(self.amount), Token::Bytes(self.memo.clone())])
            }

            fn native(&self) -> Vec<u8> {
                frame(&[fixture().0.executor.as_slice().to_vec(), word(self.amount), frame(&self.memo)].concat())
            }
        }

        fn rows(s: Shape) -> Vec<Row> {
            (1..=usize::from(s.count)).map(|i| Row { amount: s.amount(i), memo: s.memo(i) }).collect()
        }

        fn orders(items: &[Row]) -> Token {
            Token::Array(items.iter().map(Row::token).collect())
        }

        fn packet(items: &[Row], note: &[u8]) -> Token {
            Token::Tuple(vec![orders(items), Token::Bytes(note.to_vec())])
        }

        fn native(items: &[Row]) -> Vec<u8> {
            let mut data = (items.len() as u32).to_le_bytes().to_vec();
            for item in items { data.extend(item.native()); }
            data
        }

        fn history(mut live: Vec<Row>, note: Vec<u8>, ops: &[u8]) {
            let original = packet(&live, &note);
            let wire = encode(std::slice::from_ref(&original));
            let mut saved = original.clone();
            let mut extracted = live[0].clone();
            let mut label = note;
            for (step, &op) in ops.iter().enumerate() {
                let k = usize::from(op >> 3) % live.len();
                let tag = step as u128 + 1;
                match op & 7 {
                    0 => live[k].amount += tag,
                    1 => live[k].memo = word(tag),
                    2 => saved = packet(&live, &label),
                    3 => extracted = live[k].clone(),
                    4 => live.push(live[k].clone()),
                    5 if live.len() > 1 => { live.pop(); }
                    5 => live[0].memo.clear(),
                    6 => live[k] = extracted.clone(),
                    _ => std::mem::swap(&mut live[k].memo, &mut label),
                }
            }
            let expected = encode(&[original, saved, packet(&live, &label), extracted.token(), Token::Bytes(wire.clone())]);
            let commands = ops.iter().map(u8::to_string).collect::<Vec<_>>().join(",");
            let init = decode_input(&[wire]);
            let code = program(&format!("{PACKET}{init}
                Packet p=(Packet).decode(reply);Packet original=p;Packet saved=p;
                Order child=p.orders[0];uint[] ops=[{commands}];uint i=0;
                while{{if(i==len(ops)){{break;}}uint op=ops[i];i=i+1;
                    uint k=(op >> 3)%len(p.orders);uint kind=op & 7;
                    if(kind==0){{p.orders[k].amount=p.orders[k].amount+i;}}
                    if(kind==1){{p.orders[k].memo=bytes(i);}}
                    if(kind==2){{saved=p;}}
                    if(kind==3){{child=p.orders[k];}}
                    if(kind==4){{push(p.orders,p.orders[k]);}}
                    if(kind==5){{if(len(p.orders)>1){{pop(p.orders);}}else{{p.orders[0].memo=0x;}}}}
                    if(kind==6){{p.orders[k]=child;}}
                    if(kind==7){{bytes before=p.note;p.note=p.orders[k].memo;p.orders[k].memo=before;}}
                }}
                halt (Packet,Packet,Packet,Order,bytes).encode(original,saved,p,child,reply);"));
            run(&code, &case("packet history", 0, frame(&expected), 1, false));
        }

        #[test]
        fn parent_child_and_wire_snapshots_survive_detachment_and_reuse() {
            let data = [0,1,20,31,32,33,64,65].into_iter().enumerate().map(|(i,n)|
                Row { amount: i as u128, memo: vec![i as u8; n] }).collect();
            history(data, vec![0xff;33], &[59,5,2,12,57,7,16,30,5,5,4,9,23,0]);
            history(rows(shape(1, 65)), vec![], &[3,5,2,4,14,15,1,5,6]);
        }

        #[test]
        fn function_arguments_and_returned_children_keep_independent_values() {
            let s = Shape { trim: 9, ..shape(5,65) };
            let init = decode_input(&[s.wire(None)]);
            let code = program(&format!("fn edit(Order[] xs,uint k)->(Order[] changed,Order previous){{
                    Order before=xs[k];xs[k].memo=concat(xs[k].memo,0xff);push(xs,before);
                    return (xs,before);}}
                {init}{DECODE}uint k=callvalue();
                (Order[] copy,Order old)=edit(decoded,k);
                old.amount=0;decoded[k].memo=0x;copy[len(copy)-1].amount=99;
                halt (Order[],Order[],Order).encode(decoded,copy,old);"));
            for k in [0,2,4,5] {
                let expected = if k == 5 { vec![] } else {
                    let mut original = rows(s);
                    let mut copy = original.clone();
                    let mut old = original[k].clone();
                    copy[k].memo.push(255);
                    copy.push(old.clone());
                    copy.last_mut().unwrap().amount = 99;
                    original[k].memo.clear();
                    old.amount = 0;
                    frame(&encode(&[orders(&original), orders(&copy), old.token()]))
                };
                run(&code, &case("helper detach", k as u128, expected, 1, k == 5));
            }
        }

        #[test]
        fn pop_then_reinsert_checks_logical_length_before_rhs() {
            let init = decode_input(&[shape(3,33).wire(None)]);
            let code = program(&format!("fn fail()->uint{{revert 'rhs';}}{init}{DECODE}
                Order last=decoded[2];pop(decoded);
                if(callvalue()!=0){{push(decoded,last);}}
                decoded[2].amount=fail();halt decoded;"));
            run(&code, &case("removed slot", 0, vec![], 1, true));
            run(&code, &case("restored slot", 1, frame(b"rhs"), 1, true));
        }

        #[test]
        fn full_width_wrapping_mutation_preserves_retained_maximum() {
            let maximum = Token::Uint(ethabi::Uint::MAX);
            let record = |amount| Token::Array(vec![Token::Tuple(vec![address(fixture().0.executor),
                amount, Token::Bytes(vec![0;32])])]);
            let init = decode_input(&[encode(&[record(maximum.clone())])]);
            let code = program(&format!("{init}{DECODE}Order[] old=decoded;{EDIT_ALL}
                halt (Order[],Order[]).encode(old,decoded);"));
            let expected = encode(&[record(maximum), record(num(0))]);
            run(&code, &case("word wrap", 0, frame(&expected), 1, false));
        }

        fn submit_edited(s: Shape, k: usize, fail: bool) {
            let init = decode_input(&[s.wire(None)]);
            let mut edited = rows(s);
            edited[k].amount += 1;
            edited[k].memo.extend([0,255]);
            let raw = encode(&[orders(&edited)]);
            let send = |data: &str| format!("(bool sent,bytes response)=call({:#x},0,{data});
                if(!sent){{revert response;}}", fixture().0.book);
            let code = program(&format!("{init}{DECODE}Order[] before=decoded;
                uint k=callvalue() & 255;decoded[k].amount=decoded[k].amount+1;
                decoded[k].memo=concat(decoded[k].memo,0x00ff);
                {} if((callvalue() >> 8)!=0){{pop(decoded);decoded[len(decoded)].amount=0;}}
                halt (bytes,Order[]).encode(response,before);", send("b.submitBatch(Order[]).encode(decoded)")));
            let payload = encode(&[Token::Bytes(Keccak256::digest(&raw).to_vec()), orders(&rows(s))]);
            let exit = if fail { "revert;".to_owned() } else { format!("halt {};", literal(&payload)) };
            let control = program(&format!("{init}{}{exit}", send(&literal(&request(&raw)))));
            let expected = if fail { vec![] } else { frame(&payload) };
            let value = k as u128 | (u128::from(fail) << 8);
            let test = case("edited Book submission", value, expected, 2, fail);
            matched(&code, &control, &test);
        }

        #[test]
        fn edited_book_calls_match_prebuilt_submission_and_late_rollback() {
            for k in [0,3,6] {
                for fail in [false,true] {
                    submit_edited(Shape { trim: 7, ..shape(7,65) }, k, fail);
                }
            }
        }

        #[test]
        fn malformed_unedited_tail_reverts_before_mutation_or_submission() {
            let s = shape(3,33);
            let valid = s.wire(None);
            let mut dirty = valid.clone();
            *dirty.last_mut().unwrap() = 1;
            let mut maker = valid.clone();
            maker[64 + 3*32 + 2*(128+64)] = 1;
            let mut offset = valid.clone();
            offset[64+3*32-1] ^= 1;
            let mut trailing = valid.clone();
            trailing.extend([0;32]);
            let init = decode_input(&[valid.clone(),dirty,maker,offset,trailing,valid[..valid.len()-1].to_vec()]);
            let code = program(&format!("{init}{DECODE}decoded[0].amount=7;
                (bool sent,bytes result)=call({:#x},0,b.submitBatch(Order[]).encode(decoded));
                if(!sent){{revert result;}}halt uint(result);", fixture().0.book));
            let mut edited = rows(s);
            edited[0].amount = 7;
            let digest = Keccak256::digest(encode(&[orders(&edited)])).to_vec();
            run(&code, &case("valid before edit", 0, digest, 2, false));
            for i in 1..=5 { run(&code, &case("bad tail", i, vec![], 1, true)); }
        }

        use records::Form;

        fn grow(form: Form) -> Vec<u8> {
            builder_program(form, true)
        }

        fn builder_program(form: Form, edit: bool) -> Vec<u8> {
            let mut test = case("record builder", 0, vec![], 0, false);
            test.source = records::builder_program(form, edit);
            compile(&test, &fixture().1)
        }

        fn growth_sample(code: &[u8], form: Form, s: Shape, period: u8) -> (Cost, u64, u64) {
            builder_sample(code, form, s, period, false)
        }

        fn builder_sample(code: &[u8], form: Form, s: Shape, period: u8, scalar: bool) -> (Cost, u64, u64) {
            let mut selected = Vec::new();
            let mut bytes = Vec::new();
            for i in (1..=s.count).filter(|i| i % period == 0) {
                let memo = s.memo(i.into());
                bytes.extend_from_slice(&memo);
                selected.push(Row { amount: s.amount(i.into()) + memo.len() as u128, memo });
            }
            let saved = &selected[..usize::from(s.count/2/period)];
            let output = frame(&[native(&selected), native(saved), frame(&bytes)].concat());
            let size = output.len() as u64;
            let output = if scalar { word((selected.len()+saved.len()+bytes.len()) as u128) } else { output };
            let value = s.value() | (u128::from(period) << 40) | (u128::from(scalar) << 48);
            let calls = if matches!(form, Form::Echo) { selected.len() } else { 0 };
            let test = case(&format!("growth {form:?} {s:?} period={period}"), value, output, calls, false);
            (run(code, &test).0, selected.len() as u64, size)
        }

        #[test]
        fn sparse_growth_cost_depends_on_selected_rows() {
            for form in [Form::Direct, Form::Continue, Form::Helper, Form::Echo] {
                let code = grow(form);
                for scalar in [false, true] {
                    for n in [0, 1, 8] {
                        let dense = builder_sample(&code, form, shape(n, 33), 1, scalar).0;
                        let sparse = builder_sample(&code, form, shape(16*n, 33), 16, scalar).0;
                        assert!(sparse.gas <= dense.gas + 25_000, "{form:?} {n} {scalar}: {} vs {}", sparse.gas, dense.gas);
                    }
                }
            }
        }

        #[test]
        fn strided_growth_uses_reply_width_and_preserves_partial_prefixes() {
            let code = program("struct Batch { Order[] live; Order[] old; bytes payload; }
                uint n=callvalue()&255; uint step=2; bytes pool=0xaa;
                Order[] xs=Order[](); Order[] before=Order[](); bytes all=0x; uint i=0;
                while{if(i==n){break;} if(i==n/3){before=xs;} i=i+1;
                    if(i%step==0){
                        bytes chunk=slice(pool,0,0);
                        (bool ok,bytes reply)=call(0x0000000000000000000000000000000000000002,0,chunk);
                        if(!ok){revert;}
                        push(xs,Order(self(),i+len(reply),reply)); all=concat(all,reply);
                    }
                }
                if((callvalue()>>8)!=0){halt len(xs)+len(before)+len(all);}
                halt Batch(xs,before,all);");
            let hash = hex::decode("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855").unwrap();
            for n in [1usize, 2, 5, 6, 11, 12] {
                let rows: Vec<_> = (1..=n/2).map(|i| Row {
                    amount: (2*i + hash.len()) as u128, memo: hash.clone(),
                }).collect();
                let saved = &rows[..n/3/2];
                let all = hash.repeat(rows.len());
                let result = frame(&[native(&rows), native(saved), frame(&all)].concat());
                let total = word((rows.len() + saved.len() + all.len()) as u128);
                run(&code, &case("reply frames", n as u128, result, rows.len(), false));
                run(&code, &case("reply lengths", n as u128 | 256, total, rows.len(), false));
            }
        }

        #[test]
        fn empty_growth_skips_bounds_and_skips_division_only_when_no_iteration_runs() {
            for form in [Form::Direct, Form::Echo] {
                let code = grow(form);
                for scalar in [false, true] {
                    let flags = (scalar as u128) << 48;
                    let bad_slice = Shape { offset: 255, ..shape(0, 2) };
                    let empty = if scalar { word(0) } else { frame(&[0; 12]) };
                    for (n, period, fails) in [(0,0,false),(1,0,true),(3,4,false),(4,4,true)] {
                        let value = bad_slice.value() | flags | n | period << 40;
                        let output = if fails { vec![] } else { empty.clone() };
                        run(&code, &case("skipped growth", value, output, 0, fails));
                    }
                }
            }
        }

        #[test]
        fn conditional_builders_keep_selected_values_and_midpoint_snapshot() {
            for form in [Form::Direct, Form::Continue, Form::Helper, Form::Echo] {
                let code = grow(form);
                for (count, width, period) in [(0,0,1),(1,20,1),(7,31,9),(9,32,2),(12,33,3),(17,129,1)] {
                    growth_sample(&code, form, Shape { trim: 7, offset: 11, ..shape(count,width) }, period);
                }
            }
        }

        fn growth_budget(form: Form, s: Shape, period: u8, counts: &[u8]) {
            let code = builder_program(form, false);
            let mut prior = builder_sample(&code, form, Shape { count: 0, ..s }, period, true);
            let mut previous = 0;
            for &count in counts {
                let sample = builder_sample(&code, form, Shape { count, ..s }, period, true);
                let iterations = u64::from(count-previous);
                let added = sample.1-prior.1;
                let output = sample.2-prior.2;
                let per_row = match form { Form::Echo => 525_000, Form::Helper => 425_000, _ => 335_000 };
                let gas = 100_000 + iterations*40_000 + added*per_row + output*40;
                let peak = 4096 + added*640 + 4*output;
                let label = format!("{form:?} {previous}..{count}, period {period}, {} live rows", sample.1);
                sample.0.bound(&label, prior.0, gas, gas/3, peak, 0);
                prior = sample;
                previous = count;
            }
        }

        #[test]
        fn post_insert_edit_above_constructing_the_final_value() {
            let fused = builder_program(Form::Direct, false);
            let edited = grow(Form::Direct);
            for count in [8,16,32,64] {
                let s = Shape { offset: 3, trim: 17, ..shape(count,129) };
                let base = growth_sample(&fused, Form::Direct, s, 1).0;
                let cost = growth_sample(&edited, Form::Direct, s, 1).0;
                let gas = 250_000 + u64::from(count)*135_000;
                cost.bound(&format!("{count} post-insert edits"), base, gas, gas/3, 8192, 4096);
            }
        }

        #[test]
        fn serialization_charges_per_returned_record_including_snapshot() {
            let code = builder_program(Form::Direct, false);
            for count in [0,8,16,32,64] {
                let s = Shape { offset: 3, trim: 17, ..shape(count,129) };
                let scalar = builder_sample(&code, Form::Direct, s, 1, true).0;
                let (full, live, bytes) = growth_sample(&code, Form::Direct, s, 1);
                let returned = live + live/2;
                let gas = 400_000 + returned*115_000 + bytes*40;
                let payload = bytes.next_multiple_of(32);
                let stack_and_return_buffers = 3*payload;
                full.bound(&format!("serialize {returned} records"), scalar, gas, gas/3,
                    4096 + stack_and_return_buffers, 0);
            }
        }

        #[test]
        fn helper_and_echo_overheads_exclude_shared_builder_work() {
            let direct = builder_program(Form::Direct, false);
            for (form, extra) in [(Form::Helper,90_000), (Form::Echo,190_000)] {
                let code = builder_program(form, false);
                for period in [1,2,8,255] {
                    let s = Shape { trim: 11, ..shape(16,65) };
                    let (base, live, bytes) = growth_sample(&direct, Form::Direct, s, period);
                    let cost = growth_sample(&code, form, s, period).0;
                    let gas = 100_000 + live*extra;
                    cost.bound(&format!("{form:?} above direct, {live} selected"), base,
                        gas, gas/3, 4096 + 2*bytes, 4096);
                }
            }
        }

        #[test]
        fn mixed_builders_scale_with_selected_rows_and_bytes() {
            let s = Shape { offset: 3, trim: 17, ..shape(0,129) };
            for period in [1,2,8,255] {
                growth_budget(Form::Direct, s, period, &[8,16,32,64]);
            }
        }

        #[test]
        fn helper_produced_records_do_not_accumulate_previous_prefixes() {
            growth_budget(Form::Helper, Shape { trim: 5, ..shape(0,65) }, 1, &[8,16,32,64]);
        }

        #[test]
        fn conditional_external_replies_charge_only_selected_iterations() {
            for period in [2,8,255] {
                growth_budget(Form::Echo, Shape { trim: 11, ..shape(0,65) }, period, &[8,16,32,64]);
            }
        }

        #[test]
        fn continue_and_branch_have_comparable_cost_at_equal_density() {
            let a = grow(Form::Direct);
            let b = grow(Form::Continue);
            for period in [1,3,17,255] {
                let s = Shape { trim: 13, ..shape(32,65) };
                let x = growth_sample(&a, Form::Direct, s, period).0;
                let y = growth_sample(&b, Form::Continue, s, period).0;
                for (actual, base) in [(x,y),(y,x)] {
                    actual.bound("conditional growth", base, 80_000+base.gas/4, 30_000+base.steps/4, 2048, 1024);
                }
            }
        }

        fn drain(code: &[u8], initial: &[Row], removed: usize) -> Cost {
            let mut after = initial[..initial.len()-removed].to_vec();
            let mut sum = 0;
            for row in initial.iter().rev().take(removed) { sum += row.amount; }
            after.push(Row { amount: sum, memo: word(removed as u128) });
            let output = frame(&[native(initial), native(&after)].concat());
            run(code, &case("shrink and refill", removed as u128, output, 1, false)).0
        }

        #[test]
        fn repeated_pop_keeps_one_snapshot_and_charges_per_removal() {
            let s = Shape { trim: 7, ..shape(48,33) };
            let initial = rows(s);
            let init = decode_input(&[s.wire(None)]);
            let code = program(&format!("struct Pair {{Order[] before;Order[] after;}}{init}{DECODE}
                Order[] saved=decoded;uint sum=0;uint i=0;while{{if(i==callvalue()){{break;}}
                sum=sum+decoded[len(decoded)-1].amount;pop(decoded);i=i+1;}}
                push(decoded,Order(self(),sum,bytes(i)));halt Pair(saved,decoded);"));
            let control = program(&format!("struct Pair {{Order[] before;Order[] after;}}{init}{DECODE}
                Order[] saved=decoded;uint sum=0;uint i=0;while{{if(i==callvalue()){{break;}}
                sum=sum+decoded[len(decoded)-1-i].amount;i=i+1;}}
                decoded=slice(decoded,0,len(decoded)-i);
                push(decoded,Order(self(),sum,bytes(i)));halt Pair(saved,decoded);"));
            for n in [1,8,16,32,48] {
                let cost = drain(&code, &initial, n);
                let gas = 200_000 + n as u64 * 135_000;
                let base = drain(&control, &initial, n);
                let delta = cost.overhead(base);
                assert!(delta[0] <= i128::from(gas) && delta[1] <= i128::from(gas/3),
                    "{n} pops above one slice: {delta:?}, gas budget {gas}");
                assert!(delta[2] <= 8192, "{n} pops above one slice: peak +{} > 8192", delta[2]);
            }
        }

        fn churn() -> Vec<u8> {
            scratch_program(false)
        }

        fn scratch_program(hash_only: bool) -> Vec<u8> {
            let mut test = case("scratch allocation", 0, vec![], 0, false);
            test.source = records::scratch_program(hash_only);
            compile(&test, &fixture().1)
        }

        fn churn_sample(code: &[u8], n: u8, pick: u8, width: usize) -> Cost {
            scratch_sample(code, n, pick, width, false)
        }

        fn scratch_sample(code: &[u8], n: u8, pick: u8, width: usize, hash_only: bool) -> Cost {
            let mut current = vec![Row { amount: 0, memo: vec![] };2];
            let mut saved = current.clone();
            let mut other = current[0].clone();
            let mut digest = Vec::new();
            let data = pool();
            for i in 1..=usize::from(n) {
                let scratch = [word(i as u128), data[..width].to_vec()].concat();
                digest = Keccak256::digest([digest,scratch].concat()).to_vec();
                if hash_only { continue; }
                current[i%2] = Row { amount: i as u128, memo: data[..i*17%(width+1)].to_vec() };
                if i == usize::from(pick) { saved = current.clone(); }
                if i%3 != 0 {
                    other = current[i%2].clone();
                    other.memo.push(255);
                }
            }
            let expected = frame(&[native(&current), native(&saved), other.native(), frame(&digest)].concat());
            let value = u128::from(n) | (u128::from(pick) << 8) | ((width as u128) << 16);
            run(code, &case("retained roots", value, expected, 0, false)).0
        }

        #[test]
        fn multiple_roots_keep_distinct_generations_across_continue() {
            let code = churn();
            for width in [0,20,31,32,33,129,256] {
                for (n,pick) in [(0,0),(1,1),(3,3),(9,2),(11,12)] {
                    churn_sample(&code, n, pick, width);
                }
            }
        }

        #[test]
        fn fixed_live_set_bounds_peak_memory_independently_of_scratch_volume() {
            let code = churn();
            for width in [0,32,256] {
                let base = churn_sample(&code, 8, 3, width);
                for n in [32,56,80,104] {
                    let sample = churn_sample(&code, n, 3, width);
                    let work = u64::from(n - 8) * 800_000;
                    assert!(sample.gas <= base.gas + work && sample.steps <= base.steps + work/3,
                        "{n} iterations width {width}: {sample:?} above {base:?}");
                    let cap = base.peak + 4096 + 6*width as u64;
                    assert!(sample.peak <= cap, "{n} iterations width {width}: {sample:?} peak cap {cap}");
                }
            }
        }

        #[test]
        fn composite_updates_above_hashing_have_bounded_marginal_cost() {
            let code = churn();
            let hash = scratch_program(true);
            let measure = |n| {
                let full = churn_sample(&code, n, 4, 129);
                let control = scratch_sample(&hash, n, 4, 129, true);
                full.overhead(control)
            };
            let mut previous = measure(8);
            let mut first = None;
            for n in [32,56,80,104] {
                let cost = measure(n);
                let gas = cost[0]-previous[0];
                let steps = cost[1]-previous[1];
                let initial = *first.get_or_insert(gas);
                eprintln!("{}..{n} updates above scratch hashing: gas {gas}, steps {steps}", n-24);
                assert!(gas <= 24*480_000 && steps <= 24*160_000,
                    "{n} iterations: gas {gas}, steps {steps} above hashing");
                assert!(gas <= initial + initial.abs()/10 + 10_000,
                    "cost of 24 updates grew from {initial} to {gas} by iteration {n}");
                previous = cost;
            }
        }

        #[test]
        fn native_output_keeps_record_boundaries_after_slicing_and_replacement() {
            let s = Shape { trim: 7, ..shape(8,65) };
            let init = decode_input(&[s.wire(None)]);
            let code = program(&format!("{init}{DECODE}
                Order[] part=slice(decoded,1,6);Order[] saved=part;
                uint k=callvalue();part[k].memo=0x;decoded[k+1].amount=0;
                part[5]=decoded[0];halt concat(saved,concat(part,decoded));"));
            for k in [0usize,3,5,6] {
                let mut source = rows(s);
                let mut expected = vec![];
                if k < 6 {
                    let mut part = source[1..7].to_vec();
                    let saved = part.clone();
                    part[k].memo.clear();
                    source[k+1].amount = 0;
                    part[5] = source[0].clone();
                    expected = native(&[saved,part,source].concat());
                }
                run(&code, &case("detached slice", k as u128, expected, 1, k == 6));
            }
        }

        fn repeated_writes(check_width: bool) {
            let narrow = shape(8,0);
            let wide = shape(8,129);
            let init = decode_input(&[narrow.wire(None),wide.wire(None)]);
            let code = program(&format!("{init}{DECODE}Order[] saved=decoded;uint i=0;
                while{{if(i==(callvalue() >> 8)){{break;}}uint k=i%len(decoded);
                    decoded[k].amount=decoded[k].amount+i;i=i+1;}}
                halt concat(saved,decoded);"));
            let sample = |s: Shape, variant: u128, rounds: usize| {
                let original = rows(s);
                let mut changed = original.clone();
                for i in 0..rounds { changed[i%8].amount += i as u128; }
                let expected = native(&[original,changed].concat());
                let value = variant | ((rounds as u128) << 8);
                run(&code, &case("repeated edits", value, expected, 1, false)).0
            };
            let baseline = [sample(narrow,0,0),sample(wide,1,0)];
            for n in [8,32,64] {
                let small = sample(narrow,0,n);
                let large = sample(wide,1,n);
                let gas = 250_000 + 135_000*n as u64;
                if !check_width {
                    for (cost, base) in [(small,baseline[0]),(large,baseline[1])] {
                        cost.bound(&format!("{n} fixed-size edits"), base, gas, gas/3, 8192, 0);
                    }
                    continue;
                }
                let small_delta = small.overhead(baseline[0]);
                let large_delta = large.overhead(baseline[1]);
                assert!(large_delta[0] <= small_delta[0]+100_000+5000*n as i128,
                    "{n} writes: narrow {small_delta:?}, wide {large_delta:?}");
            }
        }

        #[test]
        fn unmodified_memo_width_does_not_multiply_the_cost_of_repeated_writes() {
            repeated_writes(true);
        }

        #[test]
        fn repeated_writes_have_bounded_cost_per_update() {
            repeated_writes(false);
        }

        fn catalog_costs(family: &str, action: &str, base: &str, count: u8, width: u8) -> (Cost, Cost, u64) {
            let (env, imports) = fixture();
            let cases = catalog(env).0;
            let measure = |name: &str| {
                let key = format!("decode/{family}/{name}/{count}/{width}");
                let test = cases.iter().find(|c| c.name == key).expect(&key);
                let code = compile(test, imports);
                (run(&code, test), test.expected.len() as u64)
            };
            let ((cost, effects), size) = measure(action);
            let ((control, reference), _) = measure(base);
            assert_eq!(effects, reference, "{family} {action} vs {base}");
            (cost, control, size)
        }

        const SIZES: [(u8,u8);5] = [(0,0),(1,33),(6,0),(6,65),(12,129)];

        fn edited_records_budget(family: &str) {
            let mut samples = Vec::new();
            for (n, width) in SIZES {
                let (actual, control, size) = catalog_costs(family, "mutate", "reencode", n, width);
                eprintln!("{family} edit {n}/{width}: gas {} control {} delta {:?}",
                    actual.gas, control.gas, actual.overhead(control));
                samples.push((n, width, actual, control, size));
            }
            for (n,width,actual,control,size) in samples {
                let rows = u64::from(n);
                let gas = 350_000 + rows*400_000 + size*64;
                actual.bound(&format!("{family} mutation above re-encoding {n}/{width}"),
                    control, gas, gas/3, 12_288 + rows*512 + size*3, 12_288);
            }
        }

        #[test]
        fn editing_every_record_has_bounded_overhead_above_a_round_trip() {
            edited_records_budget("records");
        }

        #[test]
        fn editing_nested_records_preserves_the_other_tail_with_bounded_work() {
            edited_records_budget("packet");
        }

        #[test]
        fn end_to_end_nested_mutation_cannot_hide_cost_in_the_control() {
            for (n, width) in SIZES {
                let (actual, control, size) = catalog_costs("packet", "mutate", "forward", n, width);
                let gas = 1_000_000 + u64::from(n)*650_000 + size*80;
                actual.bound(&format!("nested decode, edit and encode {n}/{width}"),
                    control, gas, gas/3, 24_576 + size*4, 24_576);
            }
        }

        #[test]
        fn decoded_length_above_validation_has_bounded_setup_cost() {
            for (count,width) in SIZES {
                let s = Shape { trim: 5, ..shape(count,width) };
                let init = decode_input(&[s.wire(None)]);
                let validate = program(&format!("{init}{DECODE}halt callvalue();"));
                let length = program(&format!("{init}{DECODE}halt len(decoded);"));
                let n = u64::from(count);
                let test = case("length", count.into(), word(count.into()), 1, false);
                let (cost, base) = matched(&length, &validate, &test);
                let gas = 200_000 + n*175_000 + s.padded()*24;
                cost.bound(&format!("length above validation {count}/{width}"), base, gas, gas/3,
                    8192 + n*256 + s.padded(), 8192);
            }
        }

        fn read_all(s: Shape, checked: bool) {
            let init = decode_input(&[s.wire(None)]);
            let guard = if checked { format!("if(len(decoded)!={}){{revert;}}", s.count) }
                        else { String::new() };
            let control = program(&format!("{init}{DECODE}{guard}halt callvalue();"));
            let code = program(&format!("{init}{DECODE}{guard}
                uint i=0;uint total=0;while{{if(i==len(decoded)){{break;}}
                total=total+decoded[i].amount+len(decoded[i].memo);i=i+1;}}halt total;"));
            let sum = rows(s).iter().map(|r| r.amount+r.memo.len() as u128).sum::<u128>();
            let test = case("read all amounts and lengths", sum, word(sum), 1, false);
            let (cost, baseline) = matched(&code, &control, &test);
            let n = u64::from(s.count);
            let gas = 200_000 + n*175_000 + s.padded()*24;
            cost.bound(&format!("readback checked={checked} {s:?}"), baseline, gas, gas/3,
                8192 + n*256 + s.padded(), 8192);
        }

        #[test]
        fn reading_all_fields_charges_one_pass_above_validation() {
            for (count,width) in SIZES { read_all(Shape { trim: 5, ..shape(count,width) }, false); }
        }

        #[test]
        fn field_iteration_above_checked_length_has_bounded_cost() {
            for (count,width) in SIZES { read_all(Shape { trim: 5, ..shape(count,width) }, true); }
        }

        fn single_edit(s: Shape, index: usize, checked: bool) {
            let init = decode_input(&[s.wire(None)]);
            let guard = if checked { format!("if(len(decoded)!={}){{revert;}}", s.count) }
                        else { String::new() };
            let source = format!("{init}{DECODE}{guard}uint k=callvalue();
                decoded[k].amount=decoded[k].amount+1;halt (Order[]).encode(decoded);");
            let code = program(&source);
            let control = program(&format!("{init}{DECODE}{guard}halt (Order[]).encode(decoded);"));
            let mut edited = rows(s);
            edited[index].amount += 1;
            let expected = frame(&encode(&[orders(&edited)]));
            let (cost, effects) = run(&code, &case("single edit", index as u128, expected, 1, false));
            let (base, reference) = run(&control, &case("round trip", index as u128, frame(&s.wire(None)), 1, false));
            assert_eq!(effects, reference);
            let gas = 375_000 + 175_000*u64::from(s.count) + s.padded()*48;
            cost.bound(&format!("single edit {index} {s:?}"), base, gas, gas/3,
                10_240 + 384*u64::from(s.count) + 2*s.padded(), 10_240);
        }

        #[test]
        fn first_middle_and_last_edits_preserve_unrelated_dynamic_payloads() {
            for width in [0,32,129] {
                for index in [0,4,8] {
                    single_edit(Shape { trim: 11, ..shape(9,width) }, index, false);
                }
            }
        }

        #[test]
        fn single_edit_above_checked_round_trip() {
            for width in [0,32,129] {
                for index in [0,4,8] {
                    single_edit(Shape { trim: 11, ..shape(9,width) }, index, true);
                }
            }
        }

        #[test]
        fn all_edits_above_checked_round_trip() {
            for (count,width) in SIZES {
                let s = Shape { trim: 5, ..shape(count,width) };
                let raw = s.wire(None);
                let init = decode_input(&[raw.clone()]);
                let prefix = format!("{init}{DECODE}if(len(decoded)!={count}){{revert;}}");
                let exit = "halt (Order[]).encode(decoded);";
                let control = program(&format!("{prefix}{exit}"));
                let edited = program(&format!("{prefix}{EDIT_ALL}{exit}"));
                let mut changed = rows(s);
                for item in &mut changed { item.amount += 1; }
                let expected = frame(&encode(&[orders(&changed)]));
                let size = expected.len() as u64;
                let (cost, effects) = run(&edited, &case("all edits", 0, expected, 1, false));
                let (base, reference) = run(&control, &case("checked round trip", 0, frame(&raw), 1, false));
                assert_eq!(effects, reference);
                let gas = 350_000 + u64::from(count)*400_000 + size*64;
                cost.bound(&format!("all edits above checked round trip {count}/{width}"),
                    base, gas, gas/3, 12_288 + u64::from(count)*512 + size*3, 12_288);
            }
        }

        #[test]
        fn invalid_width_after_a_real_submission_rolls_back_without_a_second_call() {
            let s = shape(3, 33);
            let init = decode_input(&[s.wire(None)]);
            let send = format!("(bool sent,bytes result)=call({:#x},0,b.submitBatch(Order[]).encode(decoded));
                if(!sent){{revert result;}}", fixture().0.book);
            let prefix = format!("{init}{DECODE}{send}");
            let code = program(&format!("{prefix}decoded[1].amount=callvalue();
                halt ((address,uint8,bytes)[]).encode(decoded);"));
            let control = program(&format!("{prefix}revert;"));
            let mut edited = rows(s);
            edited[1].amount = 255;
            let expected = frame(&encode(&[orders(&edited)]));
            run(&code, &case("in range", 255, expected, 2, false));
            matched(&code, &control, &case("late width trap", 256, vec![], 2, true));
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 12, max_shrink_iters: 12, failure_persistence: None, ..Default::default()
            })]

            #[test]
            fn strided_growth_preserves_snapshot_bytes_and_call_counts(
                count in 0u8..42, period in 1u8..22, width in 0u8..=160,
                offset in 0u8..=96, trim in any::<u8>(), seed in any::<u8>(), edit in any::<bool>(),
            ) {
                let s = Shape { count, width, offset, trim, seed };
                for form in [Form::Continue, Form::Echo] {
                    let code = builder_program(form, edit);
                    for scalar in [false, true] {
                        builder_sample(&code, form, s, period, scalar);
                    }
                }
            }

            #[test]
            fn nested_edit_sequences_follow_a_value_model(
                data in prop::collection::vec((any::<u64>(), prop::collection::vec(any::<u8>(),0..98)),1..6),
                note in prop::collection::vec(any::<u8>(),0..70),
                ops in prop::collection::vec(any::<u8>(),1..17),
            ) {
                let data = data.into_iter().map(|(n,memo)| Row { amount: n.into(), memo }).collect();
                history(data, note, &ops);
            }

            #[test]
            fn edited_batches_retain_original_values_and_effects(
                s in shapes(), pick in any::<u8>(), fail in any::<bool>()
            ) {
                let s = Shape { count: s.count.max(1), ..s };
                submit_edited(s, usize::from(pick%s.count), fail);
            }

            #[test]
            fn conditional_growth_matches_selected_payloads_for_all_forms(
                s in shapes(), period in 1u8..16
            ) {
                for form in [Form::Direct, Form::Continue, Form::Helper, Form::Echo] {
                    growth_sample(&grow(form), form, s, period);
                }
            }

            #[test]
            fn changing_tail_widths_and_snapshot_timing_preserve_all_roots(
                n in 1u8..36, pick in 0u8..36, width in 0usize..=256
            ) {
                churn_sample(&churn(), n, pick, width);
            }

            #[test]
            fn one_edit_has_a_bounded_cost_for_generated_layouts(s in shapes(), pick in any::<u8>()) {
                let s = Shape { count: s.count.max(1), ..s };
                single_edit(s, usize::from(pick%s.count), true);
            }

            #[test]
            fn helper_growth_charges_for_live_output_and_work(s in shapes(), period in 1u8..9) {
                growth_budget(Form::Helper, s, period, &[8,16,32]);
            }

            #[test]
            fn additional_iterations_keep_a_bounded_live_set(width in 0usize..=256, pick in 1u8..=8) {
                let code = churn();
                let base = churn_sample(&code, 8, pick, width);
                let later = churn_sample(&code, 40, pick, width);
                prop_assert!(later.peak <= base.peak + 4096 + 6*width as u64,
                    "width {} pick {}: {} -> {}", width, pick, base.peak, later.peak);
            }
        }
    }
}
