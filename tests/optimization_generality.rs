#[allow(dead_code)]
mod generality {
    include!("../benches/performance/generality.rs");

    use proptest::{prelude::any, prop_assert, prop_assert_eq, proptest};

    fn check(variant: &Variant) {
        measure(&Programs::default(), variant, SpecId::PRAGUE);
    }

    fn check_costs(programs: &Programs, variant: &Variant) {
        let key = variant.key();
        assert!(variant.hand.is_some(), "missing handwritten reference for {key}");
        measure(programs, variant, SpecId::PRAGUE);
        let (row, _) = measure(programs, variant, SpecId::CANCUN);
        let failures = budget_failures(&key, &row);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    fn replay(from: &Variant, to: &Variant) {
        assert_eq!(from.source, to.source);
        assert_eq!(from.control, to.control);
        assert!(from.hand.is_some());
        assert_eq!(from.hand, to.hand, "{}: reference changes with input", from.key());
        assert_eq!(from.control_hand, to.control_hand);
        let programs = Programs::default();
        measure(&programs, from, SpecId::PRAGUE);
        measure(&programs, to, SpecId::PRAGUE);
    }

    mod branch_shapes {
        use super::*;
        use mulc::lexer::{Token as T, lex};

        #[derive(Clone, Copy, Debug)]
        enum Form { Original, Inverted, Named, Rotated }

        fn rewrite(source: &str, form: Form) -> String {
            if matches!(form, Form::Original) { return source.to_owned(); }
            let tokens = lex(source).unwrap();
            let mut changes = Vec::new();
            let mut serial = 0;
            for (i, token) in tokens.iter().enumerate() {
                assert_ne!(token.value, T::Else, "expected one-sided input branches");
                if token.value != T::If { continue; }
                let open = (i + 2..tokens.len()).find(|&j| tokens[j].value == T::LBrace).unwrap();
                let condition = &source[tokens[i + 1].span.end..tokens[open - 1].span.start];
                let header = token.span.start..tokens[open].span.start;
                match form {
                    Form::Original => unreachable!(),
                    Form::Inverted => changes.push((header, format!("if(!({condition})){{}}else"))),
                    Form::Named => {
                        let name = format!("testCondition{serial}");
                        changes.push((header, format!("bool {name}={condition};if({name})")));
                        serial += 1;
                    }
                    Form::Rotated => {
                        if i < 2 || tokens[i - 2].value != T::While || tokens[i - 1].value != T::LBrace
                            || tokens[open + 1].value != T::Break || tokens[open + 3].value != T::RBrace
                        { continue; }
                        let body = tokens[open + 3].span.end;
                        let mut depth = 1;
                        let end = tokens[open + 4..].iter().find(|t| {
                            match t.value {
                                T::LBrace => depth += 1,
                                T::RBrace => depth -= 1,
                                _ => (),
                            }
                            depth == 0
                        }).unwrap().span.start;
                        assert!(!source[body..end].trim().is_empty());
                        changes.push((token.span.start..body, format!("if(!({condition})){{")));
                        changes.push((end..end, "}else{break;}".to_owned()));
                    }
                }
            }
            changes.sort_by_key(|(span, _)| span.start);
            let mut result = source.to_owned();
            for (span, text) in changes.into_iter().rev() {
                result.replace_range(span, &text);
            }
            result
        }

        fn exercise_form(form: Form, expected: usize) {
            let programs = Programs::default();
            let mut cases = array_checks::branch_cases();
            cases.extend(layout_checks::branch_cases());
            cases.extend(reply_checks::branch_cases());
            cases.extend(scalar_checks::branch_cases());
            let mut keys = BTreeSet::new();
            let mut errors = Vec::new();
            for mut variant in cases {
                let source = rewrite(&variant.source, form);
                if matches!(form, Form::Rotated) && source == variant.source { continue; }
                if !matches!(form, Form::Original) { assert_ne!(variant.source, source); }
                variant.source = source;
                let key = variant.key();
                assert!(keys.insert(key.clone()), "duplicate {key}");
                assert!(variant.hand.is_some(), "missing reference for {key}");
                for spec in [SpecId::PRAGUE, SpecId::CANCUN] {
                    match capture(&programs, &variant, spec) {
                        Err(message) => errors.push(format!("{spec:?} {message}")),
                        Ok(row) if spec == SpecId::CANCUN => errors.extend(budget_failures(&key, &row)),
                        Ok(_) => (),
                    }
                }
            }
            assert_eq!(keys.len(), expected);
            assert!(errors.is_empty(), "{form:?} branch failures:\n{}", errors.join("\n"));
        }

        #[test]
        fn original_branches_match_the_model_and_handwritten_budgets() {
            exercise_form(Form::Original, 118);
        }

        #[test]
        fn inverted_guards_preserve_effects_and_handwritten_budgets() {
            exercise_form(Form::Inverted, 118);
        }

        #[test]
        fn naming_conditions_preserves_effects_and_handwritten_budgets() {
            exercise_form(Form::Named, 118);
        }

        #[test]
        fn loop_body_before_exit_preserves_effects_and_handwritten_budgets() {
            exercise_form(Form::Rotated, 60);
        }

        #[test]
        fn a_guard_used_after_a_write_keeps_its_original_value() {
            for n in [0, 1] {
                let source = "uint x=callvalue();bool saved=x==0;
                    if(saved){x=1;}else{x=0;}halt uint(saved)*10+x;";
                let expected = if n == 0 { 11 } else { 0 };
                check(&Variant::new("branch", "reuse", source, format!("halt {expected};"), n, word(expected)));
            }
        }

        #[test]
        fn discarded_branches_still_evaluate_an_effectful_condition_once() {
            let target = [0x88; 20];
            let request = format!("call(0x{},0,0x1234)", hex::encode(target));
            let source = format!("fn enabled()->bool{{(bool ok,bytes reply)={request};return ok;}}
                bool active=enabled();if(active){{}}else{{}}halt 5;");
            let control = format!("(bool ok,bytes reply)={request};halt 5;");
            for success in [false, true] {
                let case = Variant::new("branch", "effect", &source, &control, 0, word(5))
                    .trace(vec![(target, 0, vec![0x12, 0x34])])
                    .reply(target, vec![], success);
                check(&case);
            }
        }

        #[test]
        fn loop_exit_in_the_first_arm_keeps_the_work_arm_scoped() {
            let source = "uint i=0;uint sum=0;while{if(i==callvalue()){break;}
                else{uint next=i+1;sum=sum+next;i=next;}}uint next=sum+9;halt next;";
            for n in [0, 1, 7] {
                let expected = n*(n+1)/2+9;
                check(&Variant::new("branch", "exit", source, format!("halt {expected};"), n, word(expected)));
            }
        }

        #[test]
        fn empty_arms_preserve_condition_evaluation_and_failure_order() {
            let source = "bool first=1/callvalue()==1;if(!first){}else{revert 7;}halt 9;";
            let control = "if(1/callvalue()==1){revert 7;}halt 9;";
            for (n, bytes) in [(0, vec![]), (1, word(7)), (2, word(9))] {
                let case = Variant::new("branch", "failure", source, control, n, bytes);
                check(&if n < 2 { case.reverting() } else { case });
            }
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config::with_cases(32))]

            #[test]
            fn nested_guards_keep_iteration_order_and_continue_targets(
                rows in 0u128..10, cols in 1u128..8, skip in 0u128..9,
            ) {
                let source = format!("uint i=0;uint sum=0;while{{
                    bool done=i==callvalue();if(!done){{
                        i=i+1;if(i=={skip}){{continue;}}
                        uint j=0;while{{if(j<{cols}){{
                            j=j+1;if(!(j==i)){{}}else{{continue;}}sum=sum+i*10+j;
                        }}else{{break;}}}}
                    }}else{{break;}}
                }}halt sum;");
                let total: u128 = (1..=rows).filter(|&i| i != skip)
                    .map(|i| (1..=cols).filter(|&j| j != i).map(|j| i*10+j).sum::<u128>()).sum();
                check(&Variant::new("branch", "nested", source, format!("halt {total};"), rows, word(total)));
            }
        }
    }

    fn exercise(family: &str, spec: SpecId) {
        let held_out = selected_set();
        let programs = Programs::default();
        let mut errors = Vec::new();
        let mut count = 0;
        let mut references = 0;
        for variant in inventory().iter().filter(|v| v.family == family && v.held_out == held_out) {
            count += 1;
            match capture(&programs, variant, spec) {
                Err(message) => errors.push(message),
                Ok(row) => {
                    if spec == SpecId::CANCUN {
                        references += usize::from(row.get("hand").is_some());
                        errors.extend(budget_failures(&variant.key(), &row));
                    }
                }
            }
        }
        assert!(count > 0, "missing {family}");
        assert!(errors.is_empty(), "{} violations in {family}:\n{}", errors.len(), errors.join("\n"));
        if spec == SpecId::CANCUN {
            assert_eq!(references, count, "missing handwritten comparisons in {family}");
        }
    }

    macro_rules! families {
        ($($family:ident),+ $(,)?) => {
            const REGISTERED: &[&str] = &[$(stringify!($family)),+];

            $(
                mod $family {
                    #[test]
                    fn output_failure_order_and_side_effects() {
                        super::exercise(stringify!($family), super::SpecId::PRAGUE);
                    }

                    #[test]
                    fn execution_and_transaction_gas_within_three_times_handwritten() {
                        super::exercise(stringify!($family), super::SpecId::CANCUN);
                    }
                }
            )+
        };
    }

    families! {
        opaque, staged, scratch, growth, packing, ragged, consecutive, snapshot, cyclic,
        deferred, projection, digest, scalar_bytes, addition, reduction, recursion,
        input_bits, dispatch, array_reduction,
    }

    #[test]
    fn both_sets_cover_every_family_with_distinct_programs_and_handwritten_baselines() {
        let names = REGISTERED.iter().copied().collect::<BTreeSet<_>>();
        assert_eq!(names.len(), REGISTERED.len());
        assert_eq!(names, FAMILIES.iter().copied().collect::<BTreeSet<_>>());
        for family in names {
            let rows: Vec<_> = inventory().iter().filter(|v| v.family == family).collect();
            let development: BTreeSet<_> = rows.iter().filter(|v| !v.held_out).map(|v| &v.source).collect();
            assert!(rows.iter().any(|v| v.held_out && !development.contains(&v.source)),
                "no independent held-out program for {family}");
            for held_out in [false,true] {
                assert!(rows.iter().any(|v| v.held_out == held_out && !v.revert && v.hand.is_some()),
                    "no successful reference for {family} held_out={held_out}");
            }
        }
    }

    #[test]
    fn runtime_inputs_do_not_choose_the_handwritten_program() {
        let mut combined = BTreeMap::new();
        let mut standalone = BTreeMap::new();
        for row in inventory().iter().filter(|r| r.held_out == selected_set()) {
            if !matches!(row.family, "staged" | "packing" | "consecutive" | "ragged"
                | "opaque" | "projection" | "growth") { continue; }
            let hand = row.hand.as_ref().expect("missing handwritten program");
            if let Some(previous) = combined.insert(&row.source, hand) {
                assert!(previous == hand, "{}: input-dependent reference", row.key());
            }
            if row.family == "staged" {
                let control = row.control_hand.as_ref().expect("missing standalone comparison");
                if let Some(previous) = standalone.insert(&row.control, control) {
                    assert!(previous == control, "{}: input-dependent standalone reference", row.key());
                }
            }
        }
    }

    #[test]
    fn phase_measurements_share_programs_and_keep_controls_independent() {
        let mut groups = BTreeMap::<_, BTreeMap<_, _>>::new();
        for variant in inventory() {
            if let Some((name, stage)) = &variant.stage {
                let phases = groups.entry((variant.held_out, name)).or_default();
                assert!(phases.insert(*stage, variant).is_none(), "duplicate {name}/{stage}");
            }
        }
        assert!(!groups.is_empty());
        for ((_, name), phases) in groups {
            if let Some(literal) = phases.get("literal") {
                let build = phases["construct"];
                let encode = phases["finalize"];
                assert_eq!(literal.source, build.source, "{name}");
                assert_eq!(build.source, encode.source, "{name}");
                assert_ne!(literal.control, build.control, "{name}");
                assert_ne!(build.control, encode.control, "{name}");
                assert_eq!(literal.expected, build.expected, "{name}");
            } else {
                let raw = phases["forward"];
                for stage in ["validate", "project", "memo", "two_reads", "iterate", "encode", "edit"] {
                    let other = phases[stage];
                    assert_eq!(raw.value, other.value, "{name}");
                    assert_eq!(raw.contracts, other.contracts, "{name}");
                    assert_eq!(raw.trace, other.trace, "{name}");
                }
                assert_eq!(raw.expected, phases["validate"].expected);
                assert_eq!(raw.expected, phases["encode"].expected);
            }
        }
    }

    #[test]
    fn staged_deltas_are_signed_and_do_not_mix_programs_or_unrelated_groups() {
        let metrics = |gas: i64| json!({
            "tx_gas": gas, "execution_gas": gas, "calldata_gas": 0, "calldata_bytes": 0,
            "refund": 0, "steps": 0, "peak_frame_bytes": 0
        });
        let mut rows = BTreeMap::new();
        for (key, phase, x, y) in [
            ("A","literal",55,21), ("A","construct",37,50), ("A","finalize",82,39),
            ("B","construct",20,42),
        ] {
            rows.insert(format!("{key}/{phase}"), json!({
                "stage": [key, phase],
                "candidate": metrics(x), "control": metrics(y)
            }));
        }
        let deltas = increments(&rows);
        assert_eq!(deltas["A"]["construct"]["candidate"]["execution_gas"], -18);
        assert_eq!(deltas["A"]["construct"]["control"]["tx_gas"], 29);
        assert_eq!(deltas["A"]["finalize"]["candidate"]["tx_gas"], 45);
        assert_eq!(deltas["A"]["finalize"]["control"]["execution_gas"], -11);
        assert!(deltas["B"].get("construct").is_none());
    }

    #[test]
    fn standalone_costs_are_compared_to_their_own_program() {
        let mut row = json!({
            "candidate": {"execution_gas": 300, "tx_gas": 63_300},
            "control": {"execution_gas": 60, "tx_gas": 63_060},
            "hand": {"execution_gas": 100, "tx_gas": 21_100},
            "control_hand": {"execution_gas": 20, "tx_gas": 21_020}
        });
        assert!(budget_failures("limits", &row).is_empty());
        row["control"]["execution_gas"] = json!(61);
        row["control"]["tx_gas"] = json!(63_061);
        let failures = budget_failures("limits", &row);
        assert_eq!(failures.len(), 2);
        assert!(failures.iter().all(|message| message.contains("/control ")));
    }

    proptest! {
        #[test]
        fn both_limits_are_inclusive_and_one_unit_above_fails(
            gas in 1u64..20_000_000, overhead in 21_000u64..1_000_000,
            control in any::<bool>(), execution in any::<bool>(),
        ) {
            let tx = gas + overhead;
            let cost = json!({"execution_gas": 3*gas, "tx_gas": 3*tx});
            let mut row = json!({
                "candidate": cost, "control": cost,
                "hand": {"execution_gas": gas,"tx_gas":tx}
            });
            prop_assert!(budget_failures("boundary",&row).is_empty());
            let role = if control { "control" } else { "candidate" };
            let key = if execution { "execution_gas" } else { "tx_gas" };
            row[role][key] = json!(3*row["hand"][key].as_u64().unwrap()+1);
            let failures = budget_failures("boundary",&row);
            prop_assert_eq!(failures.len(),1);
            prop_assert!(failures[0].contains(role));
            prop_assert!(failures[0].contains(key));
        }
    }

    mod array_checks {
        use super::*;
        use super::array_variants::*;
        use proptest::prelude::*;

        pub(super) fn branch_cases() -> Vec<Variant> {
            let mut rows = vec![
                scratch(4, 15, 10, 17, 0x36, History::WithCopy),
                scratch(6, 14, 13, 48, 0x37, History::Reordered),
                scratch(4, 16, 9, 62, 0x38, History::Digest),
                growth(19, 7, 4, 47, Product::TwoSnapshots, None),
                growth(12, 5, 3, 29, Product::Rows, None),
                growth(21, 6, 1, 51, Product::Stream, Some((37, true))),
                cyclic(8, 6, 19, true, true),
                cyclic(6, 6, 15, false, false),
                cyclic(8, 7, 17, false, true),
            ];
            for count in [1, 6, 11, 12] {
                for keep in [true, false] {
                    rows.push(reduction(11, count, Column::Both, keep, keep));
                }
            }
            rows
        }

        #[test]
        fn scratch_lifetimes_follow_executed_iterations() {
            for stop in [0, 1, 5, 12] {
                check(&scratch(3, 10, stop, 66, 0x62, History::WithCopy));
                check(&scratch(5, 10, stop, 65, 0x72, History::Reordered));
            }
        }

        #[test]
        fn selected_calls_use_the_returned_width_and_stop_on_failure() {
            let inputs = [(0, true), (31, true), (65, true), (1, false)];
            let programs = Programs::default();
            for response in inputs {
                let row = growth(9, 3, 1, 33, Product::Stream, Some(response));
                measure(&programs, &row, SpecId::PRAGUE);
            }
            check(&growth(2, 3, 0, 33, Product::Lengths, Some((1, false))));
        }

        #[test]
        fn growth_replays_local_shapes_for_different_runtime_counts() {
            for product in [Product::Saved, Product::Stream, Product::Lengths, Product::TwoSnapshots] {
                let base = growth(9, 3, 1, 65, product, None);
                for rounds in [0, 1, 6, 14] {
                    replay(&base, &growth(rounds, 3, 1, 65, product, None));
                }
            }
        }

        #[test]
        fn growth_replays_skipped_and_selected_calls_with_changing_replies() {
            for product in [Product::Rows, Product::Saved, Product::Stream, Product::Lengths, Product::TwoSnapshots] {
                let base = growth(9, 3, 0, 33, product, Some((31, true)));
                for (rounds, reply) in [(0, (1, true)), (2, (5, false)), (3, (0, true)),
                                        (8, (33, true)), (13, (65, true)), (10, (5, false))] {
                    replay(&base, &growth(rounds, 3, 0, 33, product, Some(reply)));
                }
            }
        }

        #[test]
        fn earlier_snapshots_survive_both_nested_and_outer_field_writes() {
            for index in [0, 2, 4, 5] {
                check(&snapshot(5, index, 27, true, true));
            }
        }

        fn development_snapshot(name: &str) -> &'static Variant {
            inventory().iter().find(|v| !v.held_out && v.family == "snapshot" && v.name == name)
                .unwrap_or_else(|| panic!("missing snapshot/{name} in development benchmarks"))
        }

        #[test]
        fn constant_snapshot_indices_revert_at_and_beyond_the_end() {
            let programs = Programs::default();
            for reverse in [false, true] {
                for index in [5, 6, 7, 255] {
                    let name = format!("6/{index}/22/{reverse}/false");
                    let original = development_snapshot(&name);
                    let helper = development_snapshot(&format!("{name}/input_helper"));
                    assert_ne!(original.source, helper.source);
                    assert_eq!(original.control, helper.control);
                    assert_eq!(original.hand, helper.hand);
                    for case in [original, helper] {
                        assert_eq!(case.value, (22 << 8) + index);
                        assert_eq!(case.revert, index >= 6);
                        assert_eq!(case.expected.is_empty(), index >= 6);
                        check_costs(&programs, case);
                    }
                }
            }
        }

        #[test]
        fn prior_call_and_first_failure_survive_an_invalid_snapshot_write() {
            let programs = Programs::default();
            let prior = development_snapshot("ordered/prior");
            let bounds = development_snapshot("ordered/bounds");
            assert_eq!(prior.source, bounds.source);
            assert_eq!(prior.control, bounds.control);
            assert_eq!(prior.hand, bounds.hand);
            assert_ne!(prior.value, bounds.value);
            assert_eq!(prior.expected, frame(b"first"));
            assert!(bounds.expected.is_empty());
            for case in [prior, bounds] {
                assert!(case.revert);
                assert_eq!(case.trace, Some(vec![([0x77; 20], 0, vec![0x12, 0x34])]));
                check_costs(&programs, case);
            }
        }

        #[test]
        fn runtime_snapshot_indices_use_the_same_program_across_the_boundary() {
            for reverse in [false, true] {
                let last = snapshot(6, 5, 22, reverse, true);
                for pos in [0, 6, 7, 255] {
                    replay(&last, &snapshot(6, pos, 22, reverse, true));
                }
            }
        }

        #[test]
        fn unexecuted_cyclic_writes_do_not_check_a_zero_divisor() {
            for rounds in [0, 1, 5] {
                check(&cyclic(3, 0, rounds, false, true));
            }
        }

        #[test]
        fn removing_exactly_the_remaining_rows_preserves_the_original_on_refill() {
            for removed in [0, 4, 5, 6] {
                check(&reduction(5, removed, Column::Both, true, true));
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(20))]

            #[test]
            fn rolling_hash_retains_only_the_requested_versions(
                size in 1usize..8, rounds in 0usize..16, stop in 0usize..17,
                width in 0usize..68, owner in any::<u8>(),
                mode in prop_oneof![Just(History::Digest), Just(History::WithCopy), Just(History::Reordered)],
            ) {
                check(&scratch(size, rounds, stop, width, owner, mode));
            }

            #[test]
            fn filtering_and_insertions_independently_determine_output_lengths(
                rounds in 0usize..18, period in 1usize..8, residue in 0usize..9, width in 0usize..66,
                form in prop_oneof![Just(Product::Rows), Just(Product::Saved), Just(Product::Stream),
                    Just(Product::Lengths), Just(Product::TwoSnapshots)],
                response in prop::option::of((0usize..68, any::<bool>())),
            ) {
                check(&growth(rounds, period, residue % period, width, form, response));
            }

            #[test]
            fn helper_edits_detach_nested_values_at_each_snapshot(
                n in 1usize..8, pos in 0usize..10, seed in any::<u8>(), reverse in any::<bool>(),
                dynamic in any::<bool>(),
            ) {
                check(&snapshot(n, pos, seed, reverse, dynamic));
            }

            #[test]
            fn cyclic_slot_ownership_survives_wraparound_and_skips(
                size in 1usize..10, period in 0usize..12, n in 0usize..19,
                skip in any::<bool>(), dynamic in any::<bool>(),
            ) {
                check(&cyclic(size, if dynamic { period } else { size }, n, skip, dynamic));
            }

            #[test]
            fn opposite_traversals_agree_on_tails_and_overremoval(
                n in 1usize..10, removed in 0usize..12, refill in any::<bool>(), retain in any::<bool>(),
                column in prop_oneof![Just(Column::Amount), Just(Column::Width), Just(Column::Both)],
            ) {
                check(&reduction(n, removed, column, refill, retain));
            }
        }
    }

    mod layout_checks {
        use super::*;
        use super::layout_variants::*;
        use proptest::prelude::*;

        pub(super) fn branch_cases() -> Vec<Variant> {
            let mut rows = Vec::new();
            for mode in [Switch::EarlyExit, Switch::Helper, Switch::Sparse] {
                rows.extend(measurements(mode, 6, 47, 19, 23));
            }
            for (tails, id, nested, separate) in [(3, 2, false, true), (2, 0, true, false), (4, 2, true, true)] {
                let plan = Packing { tails, id, nested, separate, external_width: false };
                for output in [Output::Return, Output::Hash, Output::Snapshot] {
                    rows.push(plan.case(6, 47, 22, output));
                }
            }
            for flag in [false, true] {
                rows.push(ragged(9, 14, 19, 5, flag, !flag, false, flag));
                rows.push(ragged(12, 16, 8, 7, !flag, flag, false, flag));
                rows.push(consecutive(14, 43, 13, 6, flag, true));
                rows.push(consecutive(6, 62, 17, 4, flag, false));
            }
            rows
        }

        #[test]
        fn selecting_a_literal_skips_invalid_work_but_discarding_built_rows_keeps_bounds_checks() {
            for form in [Switch::Shifted, Switch::EarlyExit] {
                for variant in measurements(form,3,2,255,0) {
                    check(&variant);
                }
            }
        }

        #[test]
        fn staged_programs_reuse_dispatch_and_read_runtime_payload_parameters() {
            for form in [Switch::Shifted, Switch::EarlyExit] {
                let original = measurements(form, 3, 31, 2, 3);
                for (n, width, start, trim) in [(0,0,0,0), (5,65,19,6), (7,32,255,0)] {
                    let outputs = measurements(form, n, width, start, trim);
                    for (index, (program, output)) in original.iter().zip(outputs).enumerate() {
                        assert_eq!(program.hand, original[0].hand);
                        assert!(program.control_hand.is_some());
                        let mut changed = program.clone();
                        changed.value = output.value;
                        changed.revert = output.revert;
                        if index >= 2 || output.revert {
                            changed.expected = output.expected;
                        }
                        replay(program, &changed);
                    }
                }
            }
        }

        #[test]
        fn equivalent_stage_exits_share_their_payload_and_keep_native_array_framing_distinct() {
            let programs = Programs::default();
            for n in [0,1,7,8,9] {
                let variants = measurements(Switch::Shifted,n,33,3,5);
                for variant in &variants {
                    assert_eq!(variant.source, variants[0].source);
                    assert_eq!(variant.hand, variants[0].hand);
                    if variant.stage.is_some() {
                        assert_eq!(variant.expected, variants[0].expected);
                    } else {
                        assert_eq!(&variant.expected[..4], &(n as u32).to_le_bytes());
                    }
                    measure(&programs, variant, SpecId::PRAGUE);
                }
            }
        }

        #[test]
        fn unchanged_references_follow_runtime_lengths_keys_and_replies() {
            let pair = Packing { tails: 2, id: 1, nested: false, separate: false, external_width: false };
            replay(&pair.case(7, 0, 31, Output::Return), &pair.case(9, 33, 63, Output::Return));
            let nested = Packing { tails: 3, nested: true, separate: true, ..pair };
            for output in [Output::Snapshot, Output::Saved, Output::Hash, Output::Revert, Output::Echo] {
                replay(&nested.case(0, 33, 63, output), &nested.case(4, 32, 31, output));
            }
            let remote = Packing { external_width: true, ..pair };
            replay(&remote.case(4, 252, 7, Output::Echo), &remote.case(4, 253, 7, Output::Echo));
            for extra in [true, false] {
                replay(&consecutive(7, 0, 9, 2, extra, false), &consecutive(9, 33, 14, 2, extra, false));
            }
            for hash in [false, true] {
                replay(&ragged(7, 8, 2, 2, true, false, false, hash),
                    &ragged(7, 4, 5, 2, true, false, false, hash));
                replay(&ragged(5, 6, 2, 3, false, true, false, hash),
                    &ragged(5, 6, 2, 3, false, true, true, hash));
            }
        }

        #[test]
        fn unchanged_references_handle_long_tables_and_same_size_bank_replacements() {
            replay(&consecutive(1, 0, 4, 1, false, false), &consecutive(32, 1, 9, 1, false, false));
            let original = ragged(5, 1, 0, 3, false, true, false, false);
            let changed = Variant::new("ragged", "replaced_bank", &original.source, &original.control,
                original.value, frame(&encode(&[Token::Array(vec![
                    Token::Tuple(vec![num(0), Token::Bytes(vec![0x99])]),
                ])])))
                .reply(RESPONDER, vec![0x99; 1 + 33 + 32 + 31], true)
                .trace(vec![(RESPONDER, 0, vec![0xab])])
                .hand(original.hand.clone().unwrap());
            replay(&original, &changed);
        }

        #[test]
        fn independent_contract_width_changes_padding_without_recompiling_or_changing_the_request() {
            let plan = Packing { tails: 3, id: 1, nested: true, separate: true, external_width: true };
            let programs = Programs::default();
            let first = plan.case(3,0,7,Output::Echo);
            for width in [0,1,31,32,33,253,254] {
                let variant = plan.case(3,width,7,Output::Echo);
                assert_eq!(variant.source, first.source);
                assert_eq!(variant.value, first.value);
                assert_eq!(variant.hand, first.hand);
                measure(&programs, &variant, SpecId::PRAGUE);
            }
            for (ok, response) in [(true, vec![0;31]), (true, vec![0;33]), (false, vec![0xaa,0x67])] {
                let expected = if ok { vec![] } else { frame(&response) };
                let bad = Variant::new("packing", "width_failure", &first.source, &first.control,
                    first.value, expected).reverting().reply(RESPONDER, response, ok)
                    .trace(vec![(RESPONDER, 0, vec![0xab])]).hand(first.hand.clone().unwrap());
                measure(&programs, &bad, SpecId::PRAGUE);
            }
        }

        #[test]
        fn only_selected_table_ranges_must_fit_in_the_returned_buffer() {
            let programs = Programs::default();
            for n in [0,1,4,5,6] {
                for truncated in [false,true] {
                    let variant = ragged(5,n,0,1,false,true,truncated,false);
                    assert_eq!(variant.revert, truncated && n >= 5);
                    measure(&programs, &variant, SpecId::PRAGUE);
                }
            }
        }

        #[test]
        fn empty_and_final_slices_distinguish_end_of_buffer_from_beyond_end() {
            for (n,width,seed) in [(0,80,257),(1,0,256),(1,0,257),(3,1,245),(3,2,245),(3,0,246),(3,0,247)] {
                check(&consecutive(n,width,seed,5,true,false));
            }
        }

        #[test]
        fn last_tail_failure_prevents_submission_and_valid_tails_keep_their_distinct_padding() {
            let plan = Packing { tails: 2, id: 1, nested: false, separate: true, external_width: false };
            for n in [7,8,9,15,16,17] {
                for right in [249-n,250-n] {
                    check(&plan.case(n,32,right,Output::Echo));
                }
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(24))]

            #[test]
            fn staged_selectors_match_independent_programs(
                early in any::<bool>(), n in 0usize..=8, width in 0usize..=98,
                start in prop_oneof![0usize..=16, 192usize..=255], trim in 0usize..=17,
            ) {
                let form = if early { Switch::EarlyExit } else { Switch::Shifted };
                let programs = Programs::default();
                for variant in measurements(form,n,width,start,trim) {
                    measure(&programs, &variant, SpecId::PRAGUE);
                }
            }

            #[test]
            fn padding_offsets_follow_tail_count_field_order_and_consumer(
                tails in 1usize..=4, id in 0usize..=4, separate in any::<bool>(), nested in any::<bool>(),
                n in 0usize..=10, a in 0usize..=255, b in 0usize..=255,
                operation in prop::sample::select(vec![Output::Return, Output::Revert, Output::Hash,
                    Output::Echo, Output::Saved, Output::Snapshot]),
            ) {
                let plan = Packing { tails, id: id.min(tails), separate, nested: nested && tails > 1 && tails < 4,
                    external_width: false };
                check(&plan.case(n,a,b,operation));
            }

            #[test]
            fn ragged_lookup_uses_selected_lengths_even_when_tables_wrap(
                size in prop::sample::select(vec![1usize,3,5,7,17]), n in 0usize..=12,
                salt in 0usize..=255, step in 1usize..=5, reversed in any::<bool>(),
                remote in any::<bool>(), truncate in any::<bool>(), hash in any::<bool>(),
            ) {
                check(&ragged(size,n,salt,step,reversed,remote,truncate,hash));
            }

            #[test]
            fn affine_slice_positions_do_not_depend_on_ids_or_counter_order(
                n in 0usize..=12, width in 0usize..=129, seed in 0usize..=257,
                stride in prop::sample::select(vec![1usize,2,4,5]), extra in any::<bool>(), rotate in any::<bool>(),
            ) {
                check(&consecutive(n,width,seed,stride,extra,rotate));
            }
        }
    }

    mod reply_checks {
        use super::*;
        use super::reply_variants::*;
        use proptest::prelude::*;

        fn nested_batches() -> [Batch; 3] {
            [
                Batch::new(Shape::FixedRows, &[97, 23], 33, false),
                Batch::new(Shape::FixedGroups, &[2, 47, 30, 95], 33, true),
                Batch::new(Shape::Groups, &[62, 99, 16, 127], 33, false),
            ]
        }

        pub(super) fn branch_cases() -> Vec<Variant> {
            let mut rows = Vec::new();
            let list = Batch::new(Shape::List, &[11, 34, 66, 96], 33, true);
            for batch in std::iter::once(list).chain(nested_batches()) {
                let shape = batch.shape;
                let family = if shape == Shape::List { "opaque" } else { "projection" };
                for known in [false, true] {
                    for action in [Action::Both, Action::Memo, Action::Iterate, Action::Encode, Action::Edit] {
                        rows.push(batch.variant(family, &format!("{shape:?}/{known}"), action, 1, known));
                    }
                }
                for fault in [0, 3, 4] {
                    rows.push(batch.invalid(&format!("broken/{shape:?}/{fault}"), Action::Both, fault));
                }
            }
            for key in [2, 8, 13, 27] {
                rows.push(dispatch(&[13, 8, 2, 13, 15, 12], key, 6, 31, true));
            }
            for failure in [None, Some(0), Some(2), Some(4)] {
                rows.push(delayed(4, word(1), failure, true));
            }
            rows
        }

        #[test]
        fn one_request_and_one_program_accept_different_canonical_replies() {
            let programs = Programs::default();
            for action in [Action::Forward,Action::Validate,Action::Field,Action::Memo,
                Action::Both,Action::Iterate,Action::Encode,Action::Edit] {
                let mut first = None;
                let mut reference = None;
                for (seed, widths) in [(0,vec![0]), (6,vec![1,31,32]), (123,vec![33,63,64,65])] {
                    let batch = Batch::new(Shape::List,&widths,seed,false);
                    let row = batch.variant("opaque","replay",action,0,false);
                    let code = programs.get(&row.source,"replay");
                    if let Some(ref previous) = first { assert!(Arc::ptr_eq(previous,&code)); }
                    if let Some(ref prior) = reference { assert_eq!(row.hand.as_ref(), Some(prior)); }
                    reference = row.hand.clone();
                    first = Some(code);
                    measure(&programs,&row,SpecId::PRAGUE);
                }
            }
        }

        #[test]
        fn failed_request_precedes_decoding_and_the_index_is_checked_at_runtime() {
            let batch = Batch::new(Shape::List,&[0,1],1,false);
            check(&batch.failed("opaque", "failure", Action::Field, vec![0xff]));
            let mut outside = batch.variant("opaque","index",Action::Field,1,false);
            outside.value = 2;
            outside.expected.clear();
            check(&outside.reverting());
        }

        #[test]
        fn reply_programs_reuse_validation_across_status_size_padding_and_index_changes() {
            for (shape, reversed) in [(Shape::List,false), (Shape::Fixed,true), (Shape::Groups,true)] {
                let first = Batch::new(shape,&[0,33],4,reversed);
                let second = Batch::new(shape,&[65,31],9,reversed);
                for action in [Action::Field,Action::Encode] {
                    let valid = second.variant("projection","valid",action,1,false);
                    let failed = first.failed("projection","failed",action,vec![0x03]);
                    replay(&failed,&valid);
                    for kind in 0..8 {
                        let bad = first.invalid("broken",action,kind);
                        assert_eq!(bad.hand, valid.hand);
                        check(&bad);
                    }
                }
                for action in [Action::Field,Action::Both,Action::Memo,Action::Edit] {
                    let fixed = |index| first.variant("projection","identity",action,index,true);
                    replay(&fixed(0),&fixed(1));
                }
            }
        }

        #[test]
        fn grouped_replies_follow_runtime_offsets_and_ignore_unselected_values_after_validation() {
            let batch = Batch::new(Shape::Groups, &[1,33], 4, true);
            let group = |id: u128, width: usize| Token::Array(vec![
                Token::Tuple(vec![Token::Bytes(vec![0xab; width]), num(id)])
            ]);
            for action in [Action::Iterate, Action::Both, Action::Memo, Action::Edit] {
                let original = batch.variant("projection", "groups", action, 0, false);
                let wire = |id| encode(&[Token::Array(vec![group(42, 33), group(id, 65), group(99, 1)])]);
                let mut changed = original.clone();
                changed.contracts.clear();
                changed.expected = match action {
                    Action::Iterate | Action::Both => word(72),
                    Action::Memo => frame(&[0xab; 65]),
                    Action::Edit => frame(&wire(8)),
                    _ => unreachable!(),
                };
                replay(&original, &changed.reply(SERVICE, wire(7), true));
            }
        }

        #[test]
        fn deferred_checks_commit_or_roll_back_transfers_storage_and_logs_together() {
            for failed in [None,Some(0),Some(1),Some(2)] {
                let case = delayed(2,word(1),failed,true);
                let (_,effects) = measure(&Programs::default(),&case,SpecId::PRAGUE);
                let committed = failed.is_none();
                assert_eq!(effects.logs.len(),if committed {2} else {0});
                assert_eq!(effects.storage.len(),if committed {2} else {0});
                for i in [1u8,2] {
                    let target = Address::from([AUDITOR[0]+i;20]);
                    assert_eq!(effects.storage.get(&(target,U256::ZERO)).copied(),
                        committed.then_some(U256::from(1)));
                    assert_eq!(effects.balances.get(&target).copied(),committed.then_some(U256::from(1)));
                }
            }
            check(&delayed(2,vec![0xff],Some(1),true));
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(24))]

            #[test]
            fn opaque_data_changes_without_changing_program_or_input(
                widths in prop::collection::vec(0usize..67,1..8), seed in any::<u8>(),
                bytes_first in any::<bool>(), mode in 0u8..6,
            ) {
                let programs = Programs::default();
                let action = [Action::Validate,Action::Memo,Action::Field,Action::Iterate,
                    Action::Encode,Action::Edit][mode as usize];
                let mut original = None;
                for salt in [seed,seed.wrapping_add(1)] {
                    let batch = Batch::new(Shape::List,&widths,salt,bytes_first);
                    let row = batch.variant("opaque","change",action,widths.len()/2,false);
                    if let Some(ref before) = original { prop_assert_eq!(&row.source,before); }
                    original = Some(row.source.clone());
                    measure(&programs,&row,SpecId::PRAGUE);
                }
            }

            #[test]
            fn nested_projections_reject_invalid_unselected_rows(
                shape in 0usize..5, first in any::<bool>(), width in 0usize..68, fault in 0usize..8,
                seed in any::<u8>(),
            ) {
                let kind = [Shape::List,Shape::Fixed,Shape::Groups,Shape::FixedGroups,Shape::FixedRows][shape];
                let batch = Batch::new(kind,&[width,33],seed,first);
                check(&batch.variant("projection","clean",Action::Both,0,false));
                check(&batch.invalid("dirty",Action::Both,fault));
            }

            #[test]
            fn deferred_status_precedes_word_validation(
                hops in 1usize..4, failed in 0usize..5, data in prop_oneof![
                    any::<u8>().prop_map(|b| word(u128::from(b))),
                    prop::collection::vec(any::<u8>(),0..35)
                ], branch in any::<bool>(),
            ) {
                check(&delayed(hops,data,(failed<=hops).then_some(failed),branch));
            }

            #[test]
            fn conditional_request_respects_last_matching_write_and_default(
                tags in prop::collection::vec(0u8..17,1..8), key in any::<u8>(),
                shift in 0u8..16, mask in prop::sample::select(vec![3u8,7,15,31,255]),
                echo in any::<bool>(),
            ) {
                check(&dispatch(&tags,key,shift,mask,echo));
            }
        }

        fn save_field(mut case: Variant, shape: Shape, amount: u16, swapped: bool) -> Variant {
            let field = format!("{}[index].id", shape.layout().1);
            let direct = format!("{field}={field}+1;");
            let sum = if swapped { format!("{amount}+prior") } else { format!("prior+{amount}") };
            let saved = format!("uint prior={field};{field}={sum};");
            assert!(case.source.contains(&direct));
            case.source = case.source.replace(&direct, &saved);
            if amount != 1 {
                case.control = case.control.replace(".id+1;", &format!(".id+{amount};"));
                case.hand = None;
            }
            case
        }

        #[test]
        fn nested_edits_with_a_saved_field_stay_within_handwritten_budgets() {
            let programs = Programs::default();
            for batch in nested_batches() {
                let shape = batch.shape;
                for known in [false, true] {
                    let name = format!("saved/{shape:?}/{known}");
                    let case = batch.variant("projection", &name, Action::Edit, 1, known);
                    check_costs(&programs, &save_field(case, shape, 1, true));
                }
            }
        }

        #[test]
        fn malformed_unselected_rows_and_failed_calls_precede_saved_edits() {
            let batch = Batch::new(Shape::Groups, &[3, 33], 7, true);
            for fault in 0..8 {
                let case = batch.invalid("unread", Action::Edit, fault);
                check(&save_field(case, batch.shape, 1, true));
            }
            let failed = batch.failed("projection", "failed", Action::Edit, vec![0x01]);
            check(&save_field(failed, batch.shape, 1, true));
            for known in [false, true] {
                let mut invalid = batch.variant("projection", "bounds", Action::Edit, 0, known);
                invalid.value = 2;
                invalid.expected.clear();
                check(&save_field(invalid.reverting(), batch.shape, 1, true));
            }
        }

        #[test]
        fn a_saved_value_from_another_row_is_not_an_increment_of_the_destination() {
            let batch = Batch::new(Shape::FixedGroups, &[1, 31, 65], 41, false);
            for known in [false, true] {
                let base = batch.variant("projection", "other_row", Action::Edit, 2, known);
                let mut case = save_field(base, batch.shape, 1, true);
                case.source = case.source.replace("prior=rows[1][index]", "prior=rows[1][0]");
                case.control = case.control.replace("=rows[1][callvalue()].id+1;", "=rows[1][0].id+1;");
                let mut rows = batch.rows.clone();
                rows[2].0 = rows[0].0 + 1;
                case.expected = frame(&batch.shape.wire(&rows, batch.bytes_first));
                case.hand = None;
                check(&case);
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(32))]

            #[test]
            fn saved_field_addition_preserves_other_cells_and_rejects_width_overflow(
                shape in 0usize..5, first in any::<bool>(), known in any::<bool>(),
                left in 0usize..68, right in 0usize..68, seed in any::<u8>(),
                pick in 0usize..2, amount in 1u16..=255, swapped in any::<bool>(),
            ) {
                let shape = [Shape::List, Shape::Fixed, Shape::Groups, Shape::FixedGroups, Shape::FixedRows][shape];
                let batch = Batch::new(shape, &[left, right], seed, first);
                let base = batch.variant("projection", "saved_edit", Action::Edit, pick, known);
                let mut case = save_field(base, shape, amount, swapped);
                let mut changed = batch.rows.clone();
                match u8::try_from(u16::from(changed[pick].0) + amount) {
                    Ok(id) => {
                        changed[pick].0 = id;
                        case.expected = frame(&shape.wire(&changed, first));
                    }
                    Err(_) => {
                        case.expected.clear();
                        case.revert = true;
                    }
                }
                check(&case);
            }
        }

        fn saved(batch: &Batch, mut case: Variant, statements: &str) -> Variant {
            let (_, base) = batch.shape.layout();
            let (setup, _) = case.source.rsplit_once("halt ").unwrap();
            case.source = format!("{setup}Item picked={base}[index];{statements}");
            case
        }

        const READ: &str = "halt len(picked.memo)+picked.id;";

        #[test]
        fn saved_rows_and_named_fields_share_read_budgets_across_reply_sources() {
            let programs = Programs::default();
            for batch in nested_batches() {
                let shape = batch.shape;
                for known in [false, true] {
                    for (form, statements) in [
                        ("row", READ),
                        ("fields", "uint key=picked.id;bytes note=picked.memo;halt key+len(note);"),
                    ] {
                        let label = format!("{shape:?}/{known}/{form}");
                        let direct = batch.variant("projection", &label, Action::Both, 1, known);
                        check_costs(&programs, &saved(&batch, direct, statements));
                    }
                }
            }
        }

        #[test]
        fn saved_values_survive_edits_and_unused_reads_still_check_bounds() {
            let batch = Batch::new(Shape::List, &[3, 69], 19, true);
            for known in [false, true] {
                let case = batch.variant("projection", "snapshot", Action::Both, 0, known);
                check(&saved(&batch, case.clone(),
                    "rows[index].id=99;rows[index].memo=0x;halt picked.id+len(picked.memo);"));
                let mut outside = saved(&batch, case, "Item unused=rows[callvalue()];halt picked.id+len(picked.memo);");
                outside.source = outside.source.replace("index=callvalue()", "index=0");
                outside.value = 2;
                outside.expected.clear();
                check(&outside.reverting());
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(24))]

            #[test]
            fn saved_fields_preserve_selection_validation_and_failure_order(
                layout in 0usize..5, first in any::<bool>(), known in any::<bool>(),
                width in 0usize..100, seed in any::<u8>(), pick in 0usize..3, fault in 0usize..8,
            ) {
                let shape = [Shape::List, Shape::Fixed, Shape::Groups, Shape::FixedGroups, Shape::FixedRows][layout];
                let batch = Batch::new(shape, &[width, 33], seed, first);
                let mut source = batch.variant("projection", "selection", Action::Both, pick % 2, known);
                if pick == 2 {
                    source.value = 2;
                    source.expected.clear();
                    source.revert = true;
                }
                check(&saved(&batch, source, READ));
                check(&saved(&batch, batch.invalid("invalid", Action::Both, fault), READ));
                check(&saved(&batch, batch.failed("projection", "status", Action::Both, vec![0xff]), READ));
            }
        }
    }

    mod scalar_checks {
        use super::*;
        use super::scalar_variants::*;
        use proptest::prelude::*;

        pub(super) fn branch_cases() -> Vec<Variant> {
            let mut rows = Vec::new();
            for n in [2, 12, 23] {
                rows.push(reduction("helper", n, 83, 2));
                rows.push(reduction("reverse", n, 91, 3));
                rows.push(recursion("unwind", n, 43));
                rows.push(recursion("mutual", n, 41));
            }
            rows
        }

        #[test]
        fn reassigned_operands_keep_old_and_new_values_across_wraparound() {
            for n in [1,2,3,11,25] {
                check(&addition("reassigned",n,0,31));
                check(&addition("temporary",n,1,31));
            }
            for value in 0..4 {
                check(&checked_additions(11,value));
            }
        }

        #[test]
        fn loop_seeds_and_increment_order_preserve_modular_totals() {
            for n in [0,1,2,31,255,256] {
                for fields in 1..=3 {
                    check(&reduction("reverse",n,120,fields));
                    check(&reduction("ascending",n,120,fields));
                }
            }
        }

        #[test]
        fn descending_calls_preserve_return_order_and_frame_arguments() {
            for n in [0,1,2,5,16] {
                for shape in ["helper","accumulator","inverted"] {
                    check(&recursion(shape,n,37));
                }
            }
        }

        #[test]
        fn named_unwind_results_preserve_order_and_handwritten_budgets() {
            let programs = Programs::default();
            for depth in [2, 12, 23] {
                for (form, body) in [
                    ("depth_last", "if(depth<1){return seed;}uint inner=build(seed,depth-1);return depth+3*inner;"),
                    ("staged", "if(1>depth){return seed;}else{uint x=build(seed,depth-1);uint y=x*3;return y+depth;}"),
                    ("inverted", "if(depth>=1){uint x=build(seed,depth-1);return 3*x+depth;}return seed;"),
                ] {
                    let mut case = recursion("unwind", depth, 43);
                    case.name = format!("bound/{form}/{depth}");
                    case.source = format!("fn build(uint seed,uint depth)->uint{{{body}}}halt build(43,callvalue());");
                    check_costs(&programs, &case);
                }
            }
        }

        #[test]
        fn recursive_calls_preserve_failures_before_later_operands() {
            let source = "fn build(uint n)->uint{if(n<1){revert 37;}
                uint inner=build(n-1);return 1/(n-1)+3*inner;}halt build(callvalue());";
            check(&Variant::new("recursion", "first_failure", source, "revert 37;", 5, word(37)).reverting());
        }

        #[test]
        fn extracted_fields_preserve_leading_zeroes_and_disjoint_origins() {
            for x in [0,1,255,256,u64::MAX,0x0180_003f_ff00_02fa] {
                for shape in ["mixed_words","reverse","mask_first"] {
                    check(&input_bits(shape,8,0,x));
                    check(&input_bits(shape,13,3,x));
                }
            }
        }

        #[test]
        fn empty_outer_slice_preserves_inner_failure_and_split_bounds() {
            for width in [0,1,135,136,137,189,190] {
                check(&digest("inner_bounds",3,width,0,70));
                check(&digest("split",3,width,width,70));
                check(&digest("split",3,width,width+1,70));
            }
        }

        #[test]
        fn checked_cast_keeps_both_source_bounds_and_exact_width() {
            for start in [0,4,5,6,31,32] {
                for n in [0,1,31,32,33] {
                    check(&scalar_bytes("checked",start,n,0x1234_ff));
                    check(&scalar_bytes("runtime",start,n,0x1234_ff));
                }
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(24))]

            #[test]
            fn generated_additions_follow_each_definition(
                shape in prop::sample::select(vec!["commuted","temporary","reassigned"]),
                count in 1usize..25, value in 0u128..256, bias in 0usize..512,
            ) {
                check(&addition(shape,count,value,bias));
                check(&checked_additions(count,value));
            }

            #[test]
            fn permuting_independent_reductions_preserves_iteration_values(
                shape in prop::sample::select(vec!["ascending","temporary","reverse"]),
                n in 0u128..81, seed in any::<u16>(), count in 1usize..=3,
            ) {
                check(&reduction(shape,n,seed,count));
            }

            #[test]
            fn equivalent_recursions_agree_with_an_iterative_model(
                shape in prop::sample::select(vec!["inverted","accumulator","helper"]),
                n in 0u128..25, seed in any::<u16>(),
            ) {
                check(&recursion(shape,n,seed));
            }

            #[test]
            fn named_unwind_steps_preserve_intermediate_values(
                n in 0u128..25, seed in any::<u16>(), factor in 2u128..14, salt in 1u128..128,
            ) {
                let source = format!("fn replay(uint s,uint k,uint a)->uint{{
                    if(k<1){{return s;}}uint x=replay(s,k-1,a);uint scaled=x*a;
                    return (scaled+k)^{salt};}}halt replay({seed},callvalue(),{factor});");
                let control = format!("uint x={seed};uint i=0;while{{if(i==callvalue()){{break;}}
                    i=i+1;x=(x*{factor}+i)^{salt};}}halt x;");
                let expected = (1..=n).fold(u128::from(seed), |x, i| (x*factor+i)^salt);
                check(&Variant::new("recursion", "named_steps", source, control, n, word(expected)));
            }

            #[test]
            fn different_base_ranges_and_changing_arguments_preserve_frame_values(
                n in 0u128..16, seed in 0u128..512, limit in 1u128..5,
            ) {
                let source = format!("fn descend(uint s,uint k)->uint{{
                    if(k<{limit}){{return s;}}uint x=descend(s+k,k-1);
                    return k+x*3;}}halt descend({seed},callvalue());");
                let sum: u128 = (limit..=n).sum();
                let expected = (limit..=n).fold(seed+sum, |x, k| k+x*3);
                check(&Variant::new("recursion", "live_seed", source, format!("halt {expected};"), n, word(expected)));
            }

            #[test]
            fn early_revert_on_unwind_precedes_later_frame_checks(
                n in 2u128..18, pick in 0u128..32, salt in 1u128..32,
            ) {
                let stop = pick%(n-1)+1;
                let source = format!("fn recur(uint n)->uint{{if(n==0){{return {salt};}}
                    uint x=recur(n-1);if(n>={stop}){{revert x;}}return x+n;}}
                    halt recur(callvalue());");
                let control = format!("uint x={salt};uint i=0;while{{if(i==callvalue()){{break;}}
                    i=i+1;if(i>={stop}){{revert x;}}x=x+i;}}halt x;");
                let expected = word(salt+stop*(stop-1)/2);
                check(&Variant::new("recursion","first_unwind_error",source,control,n,expected).reverting());
            }

            #[test]
            fn field_positions_and_widths_match_a_bit_model(
                shape in prop::sample::select(vec!["reverse","commute","mixed_words","mask_first"]),
                width in 1u8..=16, start in 0u8..=7, value in any::<u64>(),
            ) {
                check(&input_bits(shape,width,start,value));
            }

            #[test]
            fn hashing_nested_ranges_preserves_bounds_and_later_uses(
                shape in prop::sample::select(vec!["nested","split","reuse","inner_bounds"]),
                start in 0usize..50, len in 0usize..235, cut in 0usize..235, salt in any::<u8>(),
            ) {
                check(&digest(shape,start,len,cut,salt));
            }

            #[test]
            fn scalar_windows_across_segment_boundaries_match_flat_bytes(
                shape in prop::sample::select(vec!["short","long","runtime","checked"]),
                start in 0usize..=32, width in prop_oneof![Just(32usize),0usize..88],
                payload in any::<u32>(),
            ) {
                check(&scalar_bytes(shape,start,width,payload));
            }
        }
    }
}
