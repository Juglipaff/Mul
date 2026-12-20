#[allow(dead_code)]
mod benchmark {
    include!("../benches/performance/main.rs");

    use proptest::prelude::*;
    use std::sync::OnceLock;

    include!("common/runtime_fixture.rs");

    fn frame(data: &[u8]) -> Vec<u8> {
        [(data.len() as u32).to_le_bytes().to_vec(), data.to_vec()].concat()
    }

    fn row(amount: u128, memo: &[u8]) -> Vec<u8> {
        frame(&[word(amount), frame(memo)].concat())
    }

    mod measurement_contract {
        use super::{Case, Env, fixture};

        fn context() -> (&'static Env, &'static std::collections::BTreeMap<String,String>) {
            let f = fixture();
            (&f.0,&f.1)
        }

        include!("common/measurement_checks.rs");

        #[test]
        fn copied_volume_and_peak_workspace_are_distinct_from_input_size() {
            for width in [1u32,33,97,1] {
                let data = vec![0x5e;width as usize];
                let mut code = vec![0];
                code.extend(width.to_be_bytes());
                code.extend_from_slice(&data);
                for opcode in [8,2] {
                    code.extend([0,0,0,0,8,0,0,0,0]);
                    code.extend(width.to_be_bytes());
                    code.push(opcode);
                }
                let mut case = workload(0,false);
                case.source.clear();
                case.expected = data;
                let (row,_) = context().0.measure(&case,"Mul",Some(&code));
                let work = super::sample("shared label",&code,case.value,case.expected.clone());
                assert_eq!(work.copied,i64::from(width));
                assert_eq!(super::costs("shared label",&code,&case),(work.gas,work.peak));
                assert_eq!(row["execution_gas"],work.gas);
                assert_eq!(row["peak_frame_bytes"],work.peak);
                assert_eq!(row["copied_bytes"],work.copied);
            }
        }
    }

    fn costs(name: &str, code: &[u8], case: &Case) -> (i64, i64) {
        let (result, _) = fixture().0.measure(case, "Mul", Some(code));
        let gas = metrics::signed(&result, "execution_gas");
        let peak = metrics::signed(&result, "peak_frame_bytes");
        eprintln!("{name}: gas={gas} peak={peak}");
        (gas, peak)
    }

    #[test]
    fn batch_packing_stays_within_three_times_handwritten_gas() {
        compare_gas("pack/", record_layouts::cases, &["layout/pack/"], 177);
    }

    #[test]
    fn decoding_and_rejection_stay_within_three_times_handwritten_gas() {
        compare_gas("decode/", record_layouts::cases, &["layout/decode/", "layout/invalid/"], 269);
    }

    #[test]
    fn scratch_and_retention_stay_within_three_times_handwritten_gas() {
        compare_gas("scratch/", composite_controls::cases, &["retention/"], 27);
    }

    #[test]
    fn decoded_record_mutations_stay_within_three_times_handwritten_gas() {
        compare_gas("records/", |_| Vec::new(), &[], 52);
    }

    #[test]
    fn ragged_and_consecutive_frames_stay_within_three_times_handwritten_gas() {
        compare_gas("ragged/", |_| scalar_controls::frames(), &["runtime_frame/"], 28);
    }

    #[test]
    fn snapshots_require_canonical_rows_even_when_no_edits_run() {
        let env = &fixture().0;
        let check = |raw: &[u8], expected: Option<Vec<u8>>| {
            let source = format!("struct Item {{address owner;uint amount;bytes memo;}}
                (bool ok,bytes reply)=call(0x0000000000000000000000000000000000000004,0,0x{});
                if(!ok){{revert 'call';}} Item[] live=(Item[]).decode(reply);Item[] saved=live;
                uint i=0;while{{if(i==callvalue()){{break;}}
                    uint k=i%len(live);live[k].amount=live[k].amount+i;i=i+1;}}
                halt concat(saved,live);", hex::encode(raw));
            let code = mulc::compile(&source).unwrap();
            let case = Case {
                name: "decoded snapshot".into(), source, value: 0, calls: 1, revert: expected.is_none(),
                expected: expected.unwrap_or_default(), native: vec![], hand: vec![],
            };
            env.measure(&case, "snapshot", Some(&code));
        };
        for width in [0usize,1,32,33] {
            let memo = vec![0x39; width];
            let rows = [7u128,9].map(|n| Token::Tuple(vec![
                address(env.executor), num(n), Token::Bytes(memo.clone()),
            ]));
            let raw = encode(&[Token::Array(rows.to_vec())]);
            let values = [7u128,9].map(|n| frame(&[env.executor.as_slice().to_vec(),word(n),frame(&memo)].concat()));
            check(&raw, Some(table(&[values.clone(),values].concat())));
            let last = 128 + 128 + width.div_ceil(32)*32;
            for index in [0,31,32,63,64,95,96,127,128,223,224,255,last,last+95,last+96,last+127] {
                let mut invalid = raw.clone();
                invalid[index] ^= 1;
                check(&invalid, None);
            }
            if width%32 != 0 {
                let mut invalid = raw.clone();
                *invalid.last_mut().unwrap() = 1;
                check(&invalid, None);
            }
            check(&raw[..raw.len()-1], None);
            check(&[raw,vec![0;32]].concat(), None);
        }
    }

    #[test]
    fn retained_output_respects_the_seed_counter_filter_and_field_order() {
        let source = records::scratch_program(false);
        let owner = fixture().0.executor.as_slice();
        let row = |i, edited| {
            let memo = if edited { frame(&[255]) } else { frame(&[]) };
            frame(&[owner.to_vec(), word(i), memo].concat())
        };
        let pair = |even, odd| table(&[row(even, false), row(odd, false)]);
        let digest = |seed: &[u8], counters: &[u128]| {
            frame(&counters.iter().fold(seed.to_vec(), |prev, &i| {
                Keccak256::new().chain_update(prev).chain_update(word(i)).finalize().to_vec()
            }))
        };
        let regular = digest(&[], &[1,2,3,4]);
        for (from, to, fields) in [
            ("xs,saved,other", "saved,xs,other", [pair(2,1), pair(4,3), row(4,true), regular.clone()]),
            ("i%3==0", "i%3!=0", [pair(4,3), pair(2,1), row(3,true), regular]),
            ("i=i+1", "i=i+2", [pair(4,0), pair(2,0), row(4,true), digest(&[], &[2,4])]),
            ("digest=0x;", "digest=0x42;", [pair(4,3), pair(2,1), row(4,true), digest(&[66], &[1,2,3,4])]),
        ] {
            let code = mulc::compile(&source.replace(from, to)).unwrap();
            sample(to, &code, 4 | (2 << 8), frame(&fields.concat()));
        }
    }

    #[test]
    fn selected_requests_preserve_call_order_payloads_and_rollback() {
        let (env, imports) = fixture();
        let rows = |marker| encode(&[Token::Array(vec![Token::Tuple(vec![
            Token::Bytes(vec![marker; 33]), num(73), Token::Bytes(vec![marker; 7]),
        ])])]);
        let (default, first, second) = (rows(1), rows(2), rows(3));
        let trailing = [rows(4), vec![0; 32]].concat();
        let hex = |data: &[u8]| format!("0x{}", hex::encode(data));
        let selector = format!("bytes input={};
            if((callvalue() & 1)==1){{input={};}}
            if(callvalue()==3){{input={};}}
            if(callvalue()==5){{input={};}}",
            hex(&default), hex(&first), hex(&second), hex(&trailing));
        for n in [0, 1, 4, 31, 32, 65] {
            let tail = format!("(bool paid,bytes note)=call(0x0000000000000000000000000000000000000004,1,{});
                if(!paid){{revert 'pay';}}
                (bool ok,bytes reply)=call(0x0000000000000000000000000000000000000004,0,input);
                if(!ok){{revert 'echo';}}
                Row[] xs=((bytes,uint8,bytes)[]).decode(reply); halt xs[0].id;", hex(&vec![0xab;n]));
            let source = |init: &str| format!("struct Row {{ bytes first; uint id; bytes last; }}{init}{tail}");
            let selected = mulc::compile(&source(&selector)).unwrap();
            for (value, payload) in [(1, &first), (2, &default), (3, &second),
                (5, &trailing), ((1u128 << 96) + 3, &first)] {
                let reject = value == 5;
                let case = Case {
                    name: format!("selected reply {n}/{value}"), value, calls: 2, revert: reject,
                    expected: if reject { vec![] } else { word(73) },
                    source: source(&format!("bytes input={};",hex(payload))), native: vec![], hand: vec![],
                };
                let (_, actual) = env.measure(&case, "selected", Some(&selected));
                let (_, expected) = env.measure(&case, "direct", Some(&compile(&case,imports)));
                assert_eq!(actual, expected, "{}", case.name);
            }
        }
    }

    fn compare_gas(prefix: &str, pairs: fn(&Env) -> Vec<Comparison>, groups: &[&str], minimum: usize) {
        let (env, imports) = fixture();
        let mut programs = BTreeMap::new();
        let mut failures = Vec::new();
        let mut measured = std::collections::BTreeSet::new();
        let mut measure = |c: &Case| {
            let code = programs.entry(c.source.clone()).or_insert_with(|| compile(c, imports));
            let (mul, observed) = env.measure(c, "Mul", Some(code));
            let (hand, expected) = env.measure(c, "hand", Some(&c.hand));
            assert_eq!(observed, expected, "{} effects", c.name);
            for metric in ["execution_gas", "tx_gas"] {
                let gas = metrics::signed(&mul, metric);
                let reference = metrics::signed(&hand, metric);
                if gas > 3 * reference {
                    failures.push(format!("{} {metric} {gas} > 3 * {reference}", c.name));
                }
            }
            assert!(measured.insert(c.name.clone()), "duplicate workload {}", c.name);
        };
        for c in catalog(env).0.iter().filter(|c| c.name.starts_with(prefix)) {
            measure(c);
        }
        for pair in pairs(env).into_iter().filter(|c| groups.iter().any(|group| c.name.starts_with(group))) {
            let (hand, native, ..) = reference_programs(env, &pair);
            measure(&Case {
                name: pair.name, source: pair.source, value: pair.value, expected: pair.expected,
                calls: pair.calls, revert: pair.revert, hand, native,
            });
        }
        assert!(measured.len() >= minimum, "only {} {prefix} workloads", measured.len());
        assert!(failures.is_empty(), "{} over budget\n{}", failures.len(), failures.join("\n"));
    }

    #[test]
    fn native_framing_cost_tracks_returned_rows() {
        let (env, imports) = fixture();
        let cases = catalog(env).0;
        let get = |mode: &str, n| cases.iter().find(|c|
            c.name == format!("growth/direct/{mode}/{n}/129/1")).unwrap();
        let code = compile(get("length", 32), imports);
        for n in [32, 64] {
            let measure = |mode| {
                let c = get(mode, n);
                assert_eq!(compile(c, imports), code);
                costs(&c.name, &code, c).0
            };
            let delta = measure("return") - measure("length");
            assert!(delta <= 400_000 + 90_000 * (n + n/2), "{n} rows: {delta}");
        }
    }

    #[test]
    fn retained_snapshots_have_bounded_relocation_work() {
        let (env, imports) = fixture();
        let cases = catalog(env).0;
        let get = |mode: &str, n: usize| cases.iter().find(|c|
            c.name == format!("scratch/{mode}/{n}/256/3")).unwrap();
        let measure = |mode| {
            let code = compile(get(mode, 8), imports);
            [8, 40, 104].map(|n| {
                let c = get(mode, n);
                costs(&c.name, &code, c)
            })
        };
        let full = measure("mutate");
        let hash = measure("hash");
        for (i, rounds) in [(1, 32), (2, 96)] {
            let delta = full[i].0 - full[0].0 - (hash[i].0 - hash[0].0);
            assert!(delta <= rounds * 350_000, "{rounds} additional iterations: {delta}");
            assert!(full[i].1 <= full[0].1 + 4096 + 6*256, "{full:?}");
        }
    }

    #[test]
    fn fresh_headers_and_shared_headers_preserve_children_and_bounds() {
        let source = "struct Row {uint amount; bytes memo;}
            struct Output {Row[] saved; Row[] live; Row other; bytes memo;}
            Row[] xs=[Row(0,0xaa),Row(1,0xbb)];
            xs[callvalue()]=Row(2,0xcc);
            Row[] saved=xs;
            xs[callvalue()]=Row(3,0xdd);
            Row other=xs[callvalue()];
            bytes memo=other.memo; other.memo=0xee;
            halt Output(saved,xs,other,memo);";
        let mut case = Case { name: "header edits".into(), source: source.into(), value: 0,
            expected: vec![], native: vec![], hand: vec![], calls: 0, revert: false };
        let code = compile(&case, &fixture().1);
        for i in 0..2 {
            let mut rows = [row(0, &[0xaa]),row(1, &[0xbb])];
            rows[i] = row(2, &[0xcc]);
            let saved = rows.concat();
            rows[i] = row(3, &[0xdd]);
            let count = 2u32.to_le_bytes().to_vec();
            case.value = i as u128;
            case.expected = frame(&[count.clone(), saved, count, rows.concat(),
                row(3, &[0xee]), frame(&[0xdd])].concat());
            costs("edited", &code, &case);
        }
        case.value = 2;
        case.expected.clear();
        case.revert = true;
        costs("bounds", &code, &case);
    }

    fn replacing(rounds: usize, count: usize, snapshot: bool) -> (i64, i64) {
        let rows = vec!["Row(0,0xab)"; count].join(",");
        let save = if snapshot { "if(i==3){before=live;}if(i==9){after=live;}" } else { "" };
        let source = format!("struct Row {{uint amount;bytes memo;}}
            struct State {{Row[] before;Row[] after;Row[] live;Row child;}}
            Row[] live=[{rows}];Row[] before=live; Row[] after=live; Row child=live[0];
            uint i=0; while{{if(i==callvalue()){{break;}}
              uint slot=i%len(live); if(i==4){{child=live[slot];}}
              live[slot]=Row(i,bytes(i)); {save} i=i+1;
            }}halt State(before,after,live,child);");
        let mut live = vec![row(0, &[0xab]); count];
        let mut before = live.clone();
        let mut after = live.clone();
        let mut child = live[0].clone();
        for i in 0..rounds {
            if i == 4 { child = live[i%count].clone(); }
            live[i%count] = row(i as u128, &word(i as u128));
            if snapshot && i==3 { before = live.clone(); }
            if snapshot && i==9 { after = live.clone(); }
        }
        let table = |xs: Vec<Vec<u8>>| [(count as u32).to_le_bytes().to_vec(), xs.concat()].concat();
        let expected = frame(&[table(before),table(after),table(live),child].concat());
        let case = Case { name: "replace".into(), source, value: rounds as u128,
            expected, native: vec![], hand: vec![], calls: 0, revert: false };
        costs("replace", &compile(&case, &fixture().1), &case)
    }

    #[test]
    fn replacing_rows_does_not_duplicate_the_table_per_iteration() {
        let (start, _) = replacing(1, 8, false);
        let (end, _) = replacing(33, 8, false);
        assert!(end-start <= 32*190_000, "replacement cost {}", end-start);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(12))]
        #[test]
        fn replacing_rows_preserves_prior_and_mid_loop_aliases(
            rounds in 0usize..26, count in 1usize..6, snapshot in any::<bool>()
        ) {
            replacing(rounds, count, snapshot);
        }
    }

    fn snapshot(n: u128, pick: u128, width: usize) -> (i64, i64) {
        let pool = vec![0x71; 65];
        let source = format!("struct Row {{ uint amount; bytes memo; }}
            struct Result {{ Row[] live; Row[] saved; Row other; bytes child; }}
            bytes pool=0x{}; uint n=callvalue()&255; uint pick=(callvalue()>>8)&255;
            uint width=callvalue()>>16; Row[] live=[Row(0,0x),Row(1,0xab)];
            Row[] saved=live; Row other=live[0]; bytes child=0x; uint i=0;
            while{{if(i==n){{break;}} i=i+1;
              live[i%2]=Row(i,slice(pool,0,width));
              if(i==pick){{saved=live;child=live[i%2].memo;}}
              if(i%3==0){{continue;}}
              other=live[i%2]; other.memo=concat(other.memo,0xfe);
            }} halt Result(live,saved,other,child);", hex::encode(&pool));
        let mut live = [row(0, &[]), row(1, &[0xab])];
        let mut saved = live.clone();
        let mut other = live[0].clone();
        let mut child = frame(&[]);
        let memo = &pool[..width];
        for i in 1..=n {
            live[(i%2) as usize] = row(i, memo);
            if i == pick {
                saved = live.clone();
                child = frame(memo);
            }
            if i%3 != 0 {
                other = row(i, &[memo, &[0xfe]].concat());
            }
        }
        let count = 2u32.to_le_bytes().to_vec();
        let expected = frame(&[count.clone(), live.concat(), count, saved.concat(), other, child].concat());
        let case = Case { name: "snapshot".into(), source, value: n | pick<<8 | (width as u128)<<16,
            expected, native: vec![], hand: vec![], calls: 0, revert: false };
        costs("snapshot", &compile(&case, &fixture().1), &case)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(16))]
        #[test]
        fn row_and_child_snapshots_are_independent(n in 0u128..34, pick in 0u128..34, width in 0usize..66) {
            snapshot(n, pick, width);
        }
    }

    #[test]
    fn snapshot_age_changes_neither_live_set_bound_nor_marginal_budget() {
        for width in [0,31,32,33,65] {
            let (base, peak) = snapshot(8, 7, width);
            for pick in [1,8,39,40,41] {
                let (gas, live) = snapshot(40, pick, width);
                assert!(live <= peak + 4096 + 6*width as i64, "width={width} pick={pick}: {peak} -> {live}");
                assert!(gas - base <= 32*410_000, "width={width} pick={pick}: {base} -> {gas}");
            }
        }
    }

    #[test]
    fn paired_builders_and_snapshots_preserve_effects_and_bounded_overhead() {
        let (env, imports) = fixture();
        let mut compiled = BTreeMap::new();
        let mut families = std::collections::BTreeSet::new();
        for pair in composite_controls::cases(env) {
            if pair.name.starts_with("reduction/") { continue; }
            assert_ne!(pair.source, pair.control, "{}", pair.name);
            let family = pair.name.split('/').nth(1).unwrap().to_owned();
            families.insert(family.clone());
            let mut run = |source: String| {
                let c = Case { name: pair.name.clone(), source, value: pair.value,
                    expected: pair.expected.clone(), revert: pair.revert, calls: pair.calls,
                    hand: vec![], native: vec![] };
                let code = compiled.entry(c.source.clone()).or_insert_with(|| compile(&c, imports));
                env.measure(&c, "pair", Some(code))
            };
            let (actual, observed) = run(pair.source);
            let (reference, expected) = run(pair.control);
            assert_eq!(observed, expected, "{}", pair.name);
            let extra = |key: &str| metrics::signed(&actual,key) - metrics::signed(&reference,key);
            let units = match family.as_str() {
                "helper_echo" => pair.calls as i64,
                "continue" => (pair.value & 255) as i64,
                _ => 1,
            };
            assert!(extra("execution_gas") <= 120_000 + 50_000*units, "{}: {actual} vs {reference}", pair.name);
            assert!(extra("peak_frame_bytes") <= 4096 + 64*units, "{}: {actual} vs {reference}", pair.name);
        }
        for family in ["helper_echo","continue","memo","element"] {
            assert!(families.contains(family));
        }
    }

    #[derive(Debug, Clone, Copy)]
    struct Work {
        gas: i64,
        copied: i64,
        peak: i64,
    }

    fn sample(label: &str, code: &[u8], value: u128, expected: Vec<u8>) -> Work {
        let case = Case { name: label.into(), source: String::new(), value, expected,
            revert: false, calls: 0, hand: vec![], native: vec![] };
        let (metrics, _) = fixture().0.measure(&case, "Mul", Some(code));
        eprintln!("{label} {value}: {metrics}");
        let work = Work {
            gas: metrics::signed(&metrics, "execution_gas"),
            copied: metrics::signed(&metrics, "copied_bytes"),
            peak: metrics::signed(&metrics, "peak_frame_bytes"),
        };
        assert!(work.copied > 0 && work.peak > 0);
        work
    }

    fn table(rows: &[Vec<u8>]) -> Vec<u8> {
        [(rows.len() as u32).to_le_bytes().to_vec(), rows.concat()].concat()
    }

    fn edited_literal(width: usize, index: Option<usize>, alias: bool, reverse: bool, reject: bool) {
        let pool: Vec<u8> = (0..97).map(|i| (31*i+5) as u8).collect();
        let mut rows = vec![row(20,&[0xaa]),row(30,&[]),row(40,&[0xba,0xbe])];
        let (ty,initial,update) = if let Some(i) = index {
            ("Row[]", "[Row(20,0xaa),Row(30,0x),Row(40,0xbabe)]",
                format!("live[{i}]=Row(91,next);"))
        } else {
            ("Row", "Row(20,0xaa)", "live.memo=next;".to_owned())
        };
        let edit = if alias { format!("{ty} saved=live;{update}") }
            else { format!("{update}{ty} saved={initial};") };
        let pair = if reverse { "live,saved" } else { "saved,live" };
        let exit = if reject { "revert" } else { "halt" };
        let source = format!("struct Row {{uint amount;bytes memo;}}
            struct State {{{ty} first;{ty} second;}}
            bytes next=slice(0x{},0,callvalue());{ty} live={initial};{edit}
            {exit} State({pair});", hex::encode(&pool));
        let invalid = width > pool.len() || index.is_some_and(|i| i >= rows.len());
        let expected = if invalid {
            Vec::new()
        } else {
            let encode = |rows: &[Vec<u8>]| if index.is_some() { table(rows) } else { rows[0].clone() };
            let saved = encode(&rows);
            rows[index.unwrap_or(0)] = row(if index.is_some() { 91 } else { 20 }, &pool[..width]);
            let live = encode(&rows);
            if reverse { frame(&[live,saved].concat()) } else { frame(&[saved,live].concat()) }
        };
        let case = Case { name: "edited literal".into(), source, value: width as u128, expected,
            revert: reject || invalid, calls: 0, hand: vec![], native: vec![] };
        let (gas,_) = costs("edited literal", &compile(&case,&fixture().1), &case);
        if !invalid { assert!(gas < 185_000, "{index:?} width={width} gas={gas}"); }
    }

    #[test]
    fn edited_literal_snapshots_frame_only_the_replaced_bytes() {
        for width in [0,1,31,32,33,65,97,98] {
            for index in [None,Some(0),Some(1),Some(2),Some(3)] {
                edited_literal(width,index,true,false,false);
                edited_literal(width,index,false,true,true);
            }
        }
    }

    #[test]
    fn edited_literal_nested_fields_update_all_parent_lengths_without_changing_counts() {
        let source = "struct Row {uint amount;bytes memo;}
            struct Portfolio {Row[] rows;bool enabled;}
            struct Pair {Portfolio old;Portfolio live;}
            bytes next=slice('abcdefgh',0,callvalue());
            Portfolio live=Portfolio([Row(1,0x),Row(2,0xaa)],true);
            Portfolio old=live;live.rows[1].memo=next;halt Pair(old,live);";
        let portfolio = |bytes: &[u8]| frame(&[table(&[row(1,&[]),row(2,bytes)]), vec![1]].concat());
        let code = mulc::compile(source).unwrap();
        for width in [0,1,5,8] {
            let expected = frame(&[portfolio(&[0xaa]),portfolio(&b"abcdefgh"[..width])].concat());
            let work = sample("nested edit",&code,width as u128,expected);
            assert!(work.gas < 185_000);
        }
    }

    #[test]
    fn edited_literal_replacement_cannot_erase_a_failing_initializer() {
        let source = "struct Row {uint amount;bytes memo;}
            struct Pair {Row old;Row live;}
            bytes next=bytes(callvalue());Row live=Row(1,slice(0xaa,callvalue(),1));
            live.memo=next;Row old=Row(2,0xbb);halt Pair(old,live);";
        let case = Case { name: "failing initializer".into(), source: source.into(), value: 1,
            expected: vec![], revert: true, calls: 0, hand: vec![], native: vec![] };
        costs("failing initializer", &compile(&case,&fixture().1), &case);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20))]
        #[test]
        fn edited_literal_snapshots_keep_independent_lengths(
            width in 0usize..100, index in proptest::option::of(0usize..4),
            alias in any::<bool>(), reverse in any::<bool>(), reject in any::<bool>(),
        ) {
            edited_literal(width,index,alias,reverse,reject);
        }
    }

    #[test]
    fn copied_work_scales_with_appends_and_removals_at_fixed_density() {
        let code = mulc::compile(&format!("struct Report {{uint[] live;uint[] saved;bytes stream;}}
            bytes pool=0x{};uint n=callvalue()&255;uint period=(callvalue()>>8)&255;
            uint width=(callvalue()>>16)&255;uint[] xs=uint[]();uint[] saved=uint[]();
            bytes stream=0x;uint i=0;while{{if(i==n){{break;}}i=i+1;
              if(i%period!=0){{continue;}}push(xs,i);bytes piece=slice(pool,0,width);
              stream=concat(stream,piece);
            }}saved=xs;
            if((callvalue()>>24)!=0){{while{{if(len(xs)==0){{break;}}pop(xs);}}}}
            halt Report(xs,saved,stream);", "69".repeat(129))).unwrap();
        for (period, width) in [(1usize,0usize),(1,129),(4,33)] {
            let mut previous = None;
            for n in [8usize,16,32,64,128] {
                let values: Vec<_> = (1..=n).filter(|i| i%period==0).map(|i| word(i as u128)).collect();
                let stream = frame(&vec![0x69;width*values.len()]);
                let run = |remove: bool| {
                    let live = if remove { table(&[]) } else { table(&values) };
                    let expected = frame(&[live, table(&values), stream.clone()].concat());
                    let value = n as u128 | (period as u128)<<8 | (width as u128)<<16 | (remove as u128)<<24;
                    let work = sample("grow and remove", &code, value, expected);
                    assert!(work.peak <= 24_576 + 8*(width+64) as i64*values.len() as i64, "{work:?}");
                    work.copied
                };
                let push = run(false);
                let pop = run(true) - push;
                if let Some((prior_push, prior_pop)) = previous {
                    assert!(push <= prior_push*5/2 + 4096, "{n} pushes: {push} after {prior_push}");
                    assert!(pop <= prior_pop*5/2 + 4096, "{n} removals: {pop} after {prior_pop}");
                }
                previous = Some((push, pop));
            }
        }
    }

    #[test]
    fn alias_cost_excludes_construction_and_preserves_both_generations() {
        for array in [false,true] {
            let (ty,initial,edit) = if array {
                ("Row[]", "[Row(1,old),Row(2,old)]", "live[0]=Row(1,next);")
            } else {
                ("Row", "Row(1,old)", "live.memo=next;")
            };
            let code = mulc::compile(&format!("struct Row {{uint amount;bytes memo;}}
                struct Output {{{ty} saved;{ty} live;bytes old;}}
                uint width=callvalue()>>2;bytes old=slice(0x{},0,width);bytes next=slice(0x{},0,width);
                {ty} live={initial}; {ty} spare={initial}; {ty} saved=spare;
                if((callvalue()&1)!=0){{saved=live;}}
                if((callvalue()&2)!=0){{{edit}}}
                halt Output(saved,live,old);","ab".repeat(129),"cd".repeat(129))).unwrap();
            for width in [0usize,1,31,32,33,129] {
                let old = vec![0xab;width];
                let part = |memo: &[u8]| if array {
                    table(&[row(1,memo),row(2,&old)])
                } else { row(1,memo) };
                let measure = |shared: bool, edited: bool| {
                    let next = vec![if edited {0xcd} else {0xab};width];
                    let expected = frame(&[part(&old),part(&next),frame(&old)].concat());
                    let value = (width as u128)<<2 | (edited as u128)<<1 | shared as u128;
                    sample("edit", &code, value, expected)
                };
                let incremental = |shared| {
                    let control = measure(shared,false);
                    let edit = measure(shared,true);
                    (edit.gas-control.gas, edit.copied-control.copied)
                };
                let unique = incremental(false);
                let shared = incremental(true);
                eprintln!("array={array} width={width} unique={unique:?} shared={shared:?}");
                assert!(unique.0 <= 120_000 && shared.0 <= unique.0 + 80_000);
                assert!(unique.1 <= 1536 && shared.1 <= unique.1 + 1024);
            }
        }
    }

    #[test]
    fn movable_and_preexisting_roots_share_identical_scratch_and_output() {
        let code = mulc::compile(&format!("struct Row {{uint amount;bytes memo;}}
            struct Output {{Row[] rows;bytes digest;}}
            uint n=callvalue()&255;uint width=(callvalue()>>8)&511;
            bytes pool=0x{};bytes memo=slice(pool,0,width);
            Row[] stable=[Row(1,memo),Row(2,memo)];Row[] live=stable;bytes digest=0x;uint i=0;
            while{{if(i==n){{break;}}i=i+1;
                if(i==1){{Row[] copy=[Row(1,memo),Row(2,memo)];
                    if((callvalue()>>17)!=0){{live=copy;}}else{{live=stable;}}}}
                digest=keccak(concat(digest,bytes(i)));
            }}halt Output(live,digest);","8c".repeat(256))).unwrap();
        for width in [0usize,33,256] {
            let memo = vec![0x8c;width];
            let rows = table(&[row(1,&memo),row(2,&memo)]);
            let pair = |rounds: u128| {
                let digest = (1..=rounds).fold(Vec::new(), |digest,i|
                    Keccak256::digest([digest,word(i)].concat()).to_vec());
                let expected = frame(&[rows.clone(),frame(&digest)].concat());
                [false,true].map(|movable| {
                    let value = rounds | (width as u128)<<8 | (movable as u128)<<17;
                    sample("stable versus movable", &code, value, expected.clone())
                })
            };
            let [base, assigned] = pair(1);
            for n in [7u128,8,9,16,32,64,96] {
                let [stable, moved] = pair(n);
                let gas = (moved.gas-stable.gas) - (assigned.gas-base.gas);
                let copies = (moved.copied-stable.copied) - (assigned.copied-base.copied);
                eprintln!("{n} rounds {width} bytes: relocation gas {gas}, extra copies {copies}");
                assert!(moved.peak <= assigned.peak + 8192 + 6*width as i64);
                assert!(stable.peak <= base.peak + 8192);
                assert!(gas <= n as i64*42_000+20_000);
                assert!(copies <= n as i64*512+1024);
            }
        }
    }

    #[test]
    fn snapshots_survive_continue_and_relocation_boundaries() {
        for n in [7,8,9,16,17,32] {
            snapshot(n, n.min(8), 33);
        }
    }
}
