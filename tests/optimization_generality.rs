#[allow(dead_code)]
mod generality {
    include!("../benches/performance/generality.rs");

    use proptest::{prelude::any, prop_assert, prop_assert_eq, proptest};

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
}
