#[allow(dead_code)]
mod suite {
    include!("../benches/performance/cliff_cases.rs");

    use proptest::{prelude::any, prop_assert, prop_assert_eq, proptest, test_runner::Config};

    fn failures(sweep: &Sweep, seed: u16) -> Vec<String> {
        let report = evaluate(sweep, seed);
        let mut errors = Vec::new();
        for category in ["invalid", "findings", "capacity"] {
            for detail in report[category].as_array().unwrap() {
                errors.push(format!("{} seed {seed} {category} {detail}", sweep.name));
            }
        }
        assert_eq!(report["gas_limit"], 20_000_000);
        if errors.is_empty() {
            let sizes = sweep.samples(seed);
            let rows = report["rows"].as_array().unwrap();
            assert_eq!(rows.len(), sizes.len(), "{} seed {seed}", sweep.name);
            for (row, size) in rows.iter().zip(sizes) {
                let base = (sweep.generate)(size, usize::from(seed));
                let mut expected: BTreeSet<_> = sources(sweep, size, seed, &base).into_keys().collect();
                expected.insert("hand");
                if base.control_hand.is_some() {
                    expected.insert("control_hand");
                }
                let costs = row["costs"].as_object().unwrap();
                assert_eq!(row["size"], size);
                assert_eq!(costs.keys().map(String::as_str).collect::<BTreeSet<_>>(), expected,
                    "{} seed {seed} size {size}", sweep.name);
                assert!(row["unpaired"].as_object().unwrap().is_empty());
            }
        }
        errors
    }

    fn family_sweeps(name: &str) -> Vec<Sweep> {
        let selected: Vec<_> = sweeps().into_iter().filter(|s| s.family() == name).collect();
        assert!(!selected.is_empty(), "no sweeps for {name}");
        selected
    }

    macro_rules! cover_families {
        ($($family:ident),+ $(,)?) => {
            const TESTED: &[&str] = &[$(stringify!($family)),+];

            $(
                mod $family {
                    use super::*;

                    #[test]
                    fn equivalent_forms_stay_in_budget_across_sizes() {
                        let mut errors = Vec::new();
                        for sweep in family_sweeps(stringify!($family)) {
                            for &seed in DEFAULT_SEEDS {
                                errors.extend(failures(&sweep, seed));
                            }
                        }
                        assert!(errors.is_empty(), "{}", errors.join("\n"));
                    }

                    proptest! {
                        #![proptest_config(Config {
                            cases: 6, max_shrink_iters: 12, failure_persistence: None,
                            ..Config::default()
                        })]

                        #[test]
                        fn changing_inputs_and_rewrite_combinations_preserves_cost_bounds(
                            seed in any::<u16>(),
                            axis in 0..family_sweeps(stringify!($family)).len(),
                        ) {
                            let sweep = &family_sweeps(stringify!($family))[axis];
                            let errors = failures(sweep, seed);
                            prop_assert!(errors.is_empty(), "{}", errors.join("\n"));
                        }
                    }
                }
            )+
        };
    }

    cover_families!(
        opaque, staged, scratch, growth, packing, ragged, consecutive, snapshot, cyclic,
        deferred, projection, digest, scalar_bytes, addition, reduction, recursion, input_bits,
        dispatch, array_reduction,
    );

    #[test]
    fn every_family_has_a_replayable_size_series_and_independent_control() {
        let cases = sweeps();
        let expected = FAMILIES.iter().copied().collect::<BTreeSet<_>>();
        assert_eq!(expected, TESTED.iter().copied().collect::<BTreeSet<_>>());
        assert_eq!(expected, cases.iter().map(Sweep::family).collect::<BTreeSet<_>>());
        let mut seen = BTreeSet::new();
        for sweep in cases {
            assert!(seen.insert(sweep.name));
            assert!(sweep.sizes.len() >= 4);
            assert!(sweep.sizes.windows(2).all(|pair| pair[0] < pair[1]));
            for &seed in DEFAULT_SEEDS {
                let sizes = sweep.samples(seed);
                assert!(sizes.windows(2).all(|pair| pair[0] < pair[1]));
                assert!(sweep.sizes.iter().all(|size| sizes.contains(size)));
                for size in sizes {
                    let base = (sweep.generate)(size, usize::from(seed));
                    let forms = sources(&sweep, size, seed, &base);
                    assert_eq!(forms["original"], base.source);
                    assert_eq!(forms["control"], base.control);
                    assert!(base.hand.is_some());
                    for name in ["input_helper", "input_local", "combined", "composed"] {
                        assert!(forms.contains_key(name), "{}/{name}", sweep.name);
                    }
                    assert!(forms.values().all(|source| !source.trim().is_empty()));
                }
            }
        }
    }

    fn sweep_named(name: &str) -> Sweep {
        sweeps().into_iter().find(|s| s.name == name).unwrap()
    }

    fn check_four_tails(case: &Variant, n: usize, width: usize, seed: usize) {
        assert_eq!(case.value, (n | (width << 8) | (13 << 16)) as u128);
        assert_eq!(case.revert, n + width > 256);
        if case.revert {
            assert!(case.expected.is_empty());
            return;
        }
        let raw = &case.expected[4..];
        assert_eq!(&case.expected[..4], &(raw.len() as u32).to_le_bytes());
        let check = |at: usize, value: usize| {
            assert_eq!(&raw[at..at + 32], word(value as u128).as_slice(), "offset {at}");
        };
        check(0, 32);
        check(32, n);
        let id = seed % 5;
        let mut cursor = 64 + 32 * n;
        for k in 1..=n {
            let row = cursor;
            check(64 + 32 * (k - 1), row - 64);
            check(row + 32 * id, k);
            cursor += 5 * 32;
            let spans = [(k, width), (7, 13 + k), (0, (width + k) % 67), (k + 1, (13 + k) % 33)];
            for (j, (start, len)) in spans.into_iter().enumerate() {
                check(row + 32 * (j + usize::from(j >= id)), cursor - row);
                if j == 3 {
                    check(cursor, k + 13);
                    check(cursor + 32, 64);
                    cursor += 64;
                }
                check(cursor, len);
                cursor += 32;
                for i in 0..len {
                    let index = if seed & 1 != 0 && j % 2 != 0 { 255 - start - i } else { start + i };
                    assert_eq!(raw[cursor + i], (index * 73 + 19) as u8);
                }
                let padded = len.next_multiple_of(32);
                assert!(raw[cursor + len..cursor + padded].iter().all(|&b| b == 0));
                cursor += padded;
            }
        }
        assert_eq!(cursor, raw.len());
    }

    #[test]
    fn nested_batches_keep_large_cases_and_cross_every_runtime_padding_boundary() {
        let existing = sweep_named("packing/nested_rows");
        let rows = sweep_named("packing/four_tail_rows");
        let widths = sweep_named("packing/four_tail_width");
        for &seed in DEFAULT_SEEDS {
            let s = usize::from(seed);
            for n in [64, 128] {
                assert!(existing.samples(seed).contains(&n));
                let case = (existing.generate)(n, s);
                assert!(!case.revert);
                assert_eq!(&case.expected[36..68], word(n as u128).as_slice());
            }
            let counts = rows.samples(seed);
            for n in [0, 1, 15, 16, 17, 31, 32, 33, 63, 64, 65, 127, 128] {
                assert!(counts.contains(&n));
                check_four_tails(&(rows.generate)(n, s), n, 31 + s % 3, s);
            }
            let sizes = widths.samples(seed);
            for edge in (32..256).step_by(32).chain([248]) {
                assert!((edge - 1..=edge + 1).all(|width| sizes.contains(&width)));
            }
            for width in sizes {
                check_four_tails(&(widths.generate)(width, s), 8, width, s);
            }
        }
    }

    #[test]
    fn reductions_include_no_removals_through_complete_drain() {
        let sweep = sweep_named("array_reduction/removals");
        for &seed in DEFAULT_SEEDS {
            assert_eq!(sweep.samples(seed), (0..=16).collect::<Vec<_>>());
            for count in 0..=16 {
                let base = (sweep.generate)(count, usize::from(seed));
                assert_eq!(base.value & 255, count as u128);
                assert!(!base.revert);
            }
        }
    }

    #[test]
    fn invalid_rewrites_are_reported_and_excluded_without_losing_valid_siblings() {
        let base = replies::dispatch(&[1], 31, 0, 31, true);
        let mut forms = BTreeMap::new();
        forms.insert("bad_result", base.source.replace("halt out;", "halt 0x02;"));
        forms.insert("bad_revert", base.source.replace("halt out;", "revert out;"));
        forms.insert("different_call", base.source.replace(
            &hex::encode(replies::SERVICE), "0000000000000000000000000000000000000004"));
        forms.insert("valid", bind_input(&base.source, false));
        let mut invalid = Vec::new();
        let point = measure_point(&Programs::default(), &base, &forms, 1, &mut invalid);
        let rejected: Vec<_> = invalid.iter().map(|v| v["form"].as_str().unwrap()).collect();
        assert_eq!(rejected, ["bad_result", "bad_revert", "different_call"]);
        assert_eq!(point.forms().collect::<Vec<_>>(), ["control", "original", "valid"]);
    }

    fn cost(execution: u64, tx: u64) -> Value {
        json!({"execution_gas": execution, "tx_gas": tx})
    }

    fn sample(size: usize, gas: u64, hand: u64) -> Point {
        Point {
            size, revert: false,
            costs: BTreeMap::from([("original", cost(gas, 100_000)), ("hand", cost(hand, 100_000))]),
        }
    }

    #[test]
    fn fastest_peer_is_selected_separately_for_execution_and_transaction_gas() {
        let mut point = sample(1, 400, 500);
        point.costs.insert("control", cost(100, 100_000));
        point.costs.insert("helper", cost(200, 25_000));
        let issues = assess(&[point]);
        assert_eq!(issues.len(), 3);
        for (metric, form, fastest) in [
            ("execution_gas", "original", "control"),
            ("tx_gas", "original", "helper"),
            ("tx_gas", "control", "helper"),
        ] {
            assert!(issues.iter().any(|v| v["kind"] == "equivalent" && v["form"] == form
                && v["against"] == fastest && v["metric"] == metric));
        }
    }

    #[test]
    fn standalone_control_has_its_own_budget_and_never_sets_dispatch_cost() {
        let mut point = sample(4, 1_000, 500);
        point.costs.insert("control_hand", cost(50, 30_000));
        point.costs.insert("control", cost(150, 90_000));
        assert!(assess(std::slice::from_ref(&point)).is_empty());
        point.costs.insert("control", cost(151, 90_001));
        let issues = assess(&[point]);
        assert_eq!(issues.len(), 2);
        assert!(issues.iter().all(|v| v["kind"] == "handwritten" && v["form"] == "control"
            && v["against"] == "control_hand"));
    }

    #[test]
    fn jumps_surface_inside_absolute_budgets_even_at_byte_boundaries() {
        for (left, right) in [(0, 1), (1, 2), (31, 32), (32, 33), (63, 64), (64, 65)] {
            let issues = assess(&[sample(left, 100, 200), sample(right, 301, 210)]);
            assert_eq!(issues.len(), 1);
            assert_eq!(issues[0]["kind"], "jump");
            assert_eq!(issues[0]["sizes"], json!([left, right]));
            assert_eq!(issues[0]["gas"], json!([100, 301]));
        }
    }

    #[test]
    fn matching_reference_jumps_do_not_blame_the_compiler() {
        assert!(assess(&[sample(1, 100, 50), sample(2, 900, 450)]).is_empty());
        assert!(assess(&[sample(1, 100, 100), sample(2, 300, 100)]).is_empty());
        let issues = assess(&[sample(1, 100, 1_000), sample(2, 2_000, 4_000)]);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0]["kind"], "jump");
    }

    #[test]
    fn skipped_sizes_or_exit_changes_break_growth_windows() {
        let mut points = [sample(1, 101, 100), sample(2, 104, 100), sample(4, 116, 100),
            sample(7, 149, 100), sample(8, 164, 100)];
        assert_eq!(assess(&points)[0]["kind"], "acceleration");
        points[3].revert = true;
        assert!(assess(&points).is_empty());
        points[3] = Point { size: 7, ..Point::default() };
        assert!(assess(&points).is_empty());
        points[3] = sample(7, 149, 100);
        points[3].costs.remove("original");
        assert!(assess(&points).is_empty());
        let mut failed = sample(32, 500, 200);
        failed.revert = true;
        assert!(assess(&[sample(31, 100, 200), failed]).is_empty());
    }

    #[test]
    fn missing_or_zero_gas_is_invalid_instead_of_a_free_program() {
        for metric in CLIFF_METRICS {
            let mut missing = cost(100, 21_100);
            missing["program"] = json!({});
            missing.as_object_mut().unwrap().remove(metric);
            assert!(attempt(|| compact_cost(missing.clone())).is_err());
            missing[metric] = json!(0);
            assert!(attempt(|| compact_cost(missing)).is_err());
        }
    }

    #[test]
    fn large_gas_values_do_not_overflow_ratio_comparisons() {
        let points = [sample(1, u64::MAX - 1, u64::MAX), sample(2, u64::MAX, u64::MAX)];
        assert!(assess(&points).is_empty());
        assert!(!exceeds(u64::MAX, u64::MAX / 3));
        assert!(exceeds(u64::MAX, u64::MAX / 3 - 1));
    }

    proptest! {
        #![proptest_config(Config {
            cases: 64, failure_persistence: None, ..Config::default()
        })]

        #[test]
        fn nested_runtime_axes_preserve_programs_and_emit_canonical_rows(
            seed in any::<u16>(), count in 0usize..=128, width in 0usize..=255,
        ) {
            let s = usize::from(seed);
            let row_case = (sweep_named("packing/four_tail_rows").generate)(count, s);
            let width_case = (sweep_named("packing/four_tail_width").generate)(width, s);
            prop_assert_eq!(&row_case.source, &width_case.source);
            prop_assert_eq!(&row_case.control, &width_case.control);
            prop_assert_eq!(&row_case.hand, &width_case.hand);
            check_four_tails(&row_case, count, 31 + s % 3, s);
            check_four_tails(&width_case, 8, width, s);
        }

        #[test]
        fn gas_exhaustion_is_invalid_per_form_and_fork_even_for_shared_limits(
            seed in any::<u16>(), prague in 0u8..16, cancun in 0u8..16,
        ) {
            let size = usize::from(seed) % 129;
            let mut capacity = Vec::new();
            let mut invalid = Vec::new();
            let mut exhausted = BTreeSet::new();
            let roles = ["hand", "original", "control", "input_helper"];
            for (fork, name, mask) in [(SpecId::PRAGUE, "Prague", prague), (SpecId::CANCUN, "Cancun", cancun)] {
                let mut outcomes = BTreeMap::from([("bad_result", Status::Invalid)]);
                for (bit, role) in roles.into_iter().enumerate() {
                    let status = if mask & (1 << bit) != 0 {
                        exhausted.insert((name, role));
                        Status::OutOfGas
                    } else {
                        Status::Completed
                    };
                    outcomes.insert(role, status);
                }
                let before = capacity.len();
                record_capacity(size, fork, &outcomes, &mut capacity, &mut invalid);
                prop_assert_eq!(capacity.len(), before + usize::from(mask != 0));
                if mask == 0 { continue; }
                let sample = &capacity[before];
                prop_assert_eq!(sample["size"].as_u64(), Some(size as u64));
                prop_assert_eq!(sample["fork"].as_str(), Some(name));
                prop_assert_eq!(sample["gas_limit"].as_u64(), Some(20_000_000));
                prop_assert_eq!(sample["outcomes"]["bad_result"].as_str(), Some("invalid"));
                for role in roles {
                    let label = if exhausted.contains(&(name, role)) { "out_of_gas" } else { "completed" };
                    prop_assert_eq!(sample["outcomes"][role].as_str(), Some(label));
                }
            }
            prop_assert_eq!(invalid.len(), exhausted.len());
            for failure in &invalid {
                prop_assert_eq!(failure["kind"].as_str(), Some("out_of_gas"));
                prop_assert_eq!(failure["size"].as_u64(), Some(size as u64));
                prop_assert_eq!(failure["gas_limit"].as_u64(), Some(20_000_000));
                let key = (failure["fork"].as_str().unwrap(), failure["form"].as_str().unwrap());
                prop_assert!(exhausted.remove(&key));
            }
            prop_assert!(exhausted.is_empty());
        }

        #[test]
        fn both_budgets_allow_exactly_triple_and_detect_one_gas_more(
            execution in 1u64..1_000_000, overhead in 21_000u64..1_000_000,
            extra_execution in any::<bool>(), extra_tx in any::<bool>(),
        ) {
            let tx = execution + overhead;
            let mut point = sample(1, 1, 1);
            point.costs.insert("hand", cost(execution, tx));
            point.costs.insert("original", cost(3*execution + u64::from(extra_execution),
                3*tx + u64::from(extra_tx)));
            let issues = assess(&[point]);
            for (metric, raised) in [("execution_gas", extra_execution), ("tx_gas", extra_tx)] {
                let detected = issues.iter().any(|v| v["kind"] == "handwritten" && v["metric"] == metric);
                prop_assert_eq!(detected, raised);
            }
        }

        #[test]
        fn affine_costs_with_fixed_overhead_do_not_trigger_cliffs(
            fixed in 1u64..1_000_000, per_item in 0u64..10_000, multiplier in 1u64..=3,
        ) {
            let points = [1, 2, 4, 8, 16, 32, 64].map(|n| {
                let reference = fixed + n as u64 * per_item;
                sample(n, reference * multiplier, reference)
            });
            prop_assert!(assess(&points).is_empty());
        }

        #[test]
        fn accelerating_marginal_cost_is_visible_under_large_startup_costs(
            start in 1usize..32, coefficient in 1u64..1_000,
        ) {
            let fixed = 100 * coefficient * (start as u64).pow(2);
            let points = [start, 2*start, 4*start, 8*start].map(|n| {
                let gas = fixed + coefficient * (n as u64).pow(2);
                sample(n, gas, fixed + coefficient * n as u64)
            });
            let issues = assess(&points);
            prop_assert_eq!(issues.len(), 1);
            prop_assert_eq!(issues[0]["kind"].as_str(), Some("acceleration"));
            let shared = points.map(|p| {
                let gas = p.gas("original", "execution_gas");
                sample(p.size, gas, gas)
            });
            prop_assert!(assess(&shared).is_empty());
        }

        #[test]
        fn isolated_hundredfold_regressions_identify_the_exact_form_and_size(
            index in 0usize..6, reference in 1u64..1_000_000, tx_only in any::<bool>(),
        ) {
            let mut points = [1, 2, 4, 8, 16, 32].map(|n| {
                let mut point = sample(n, reference, reference);
                point.costs.insert("rewrite", cost(reference, 100_000));
                point
            });
            let spike = if tx_only { cost(reference, 10_000_000) } else { cost(reference * 100, 100_000) };
            points[index].costs.insert("rewrite", spike);
            let metric = if tx_only { "tx_gas" } else { "execution_gas" };
            let issues = assess(&points);
            for kind in ["handwritten", "equivalent"] {
                let detected = issues.iter().filter(|v| v["kind"] == kind).collect::<Vec<_>>();
                prop_assert_eq!(detected.len(), 1);
                prop_assert_eq!(detected[0]["metric"].as_str(), Some(metric));
                prop_assert_eq!(detected[0]["form"].as_str(), Some("rewrite"));
                prop_assert_eq!(detected[0]["size"].as_u64(), Some(points[index].size as u64));
            }
        }
    }
}
