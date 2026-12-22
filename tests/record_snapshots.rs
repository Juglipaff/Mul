#[path = "common/ownership.rs"]
mod ownership;

use ownership::*;
use ethabi::{Token, encode};
use proptest::prelude::*;
use revm::primitives::{Address, hex};

#[derive(Clone)]
struct Entry {
    left: Vec<u8>,
    amount: u128,
    right: Vec<u8>,
}

impl Entry {
    fn layout(swapped: bool) -> &'static str {
        if swapped {
            "struct Entry {bytes right;uint amount;bytes left;}"
        } else {
            "struct Entry {bytes left;uint amount;bytes right;}"
        }
    }

    fn fields(&self, swapped: bool) -> (&[u8], &[u8]) {
        if swapped { (&self.right, &self.left) } else { (&self.left, &self.right) }
    }

    fn token(&self, swapped: bool) -> Token {
        let (first, last) = self.fields(swapped);
        Token::Tuple(vec![
            Token::Bytes(first.to_vec()), performance::num(self.amount), Token::Bytes(last.to_vec()),
        ])
    }

    fn native(&self, swapped: bool) -> Vec<u8> {
        let (first, last) = self.fields(swapped);
        frame(&[frame(first), word(self.amount), frame(last)].concat())
    }
}

fn table(rows: &[Entry], swapped: bool) -> Vec<u8> {
    sequence(&rows.iter().map(|row| row.native(swapped)).collect::<Vec<_>>())
}

fn order(saved: usize, reverse: bool) -> Vec<usize> {
    let mut versions = match saved {
        0 => vec![2],
        1 => vec![0, 2],
        2 => vec![0, 1, 2],
        _ => unreachable!(),
    };
    if reverse { versions.reverse(); }
    versions
}

fn result_fields(ty: &str, versions: &[usize]) -> (String, String) {
    let fields = versions.iter().map(|i| format!("{ty} version{i};")).collect::<String>();
    let arguments = versions.iter().map(|&i| ["initial", "middle", "live"][i])
        .collect::<Vec<_>>().join(",");
    (fields, arguments)
}

#[derive(Clone, Copy, Debug)]
enum Wire {
    Canonical,
    DirtyPadding,
    Truncated,
    TrailingWord,
}

#[derive(Clone, Copy, Debug)]
struct Revision {
    count: usize,
    saved: usize,
    swapped: bool,
    reverse: bool,
    helper: bool,
    revert: bool,
}

impl Revision {
    fn run(self, index: usize, width: usize, wire: Wire) {
        let mut rows: Vec<_> = (0..self.count).map(|i| Entry {
            left: vec![0x41 + i as u8; 1 + i],
            amount: 13 + 5 * i as u128,
            right: vec![0xa1 + i as u8; 2 + i],
        }).collect();
        let values = rows.iter().map(|row| row.token(self.swapped)).collect();
        let mut raw = encode(&[Token::Array(values)]);
        match wire {
            Wire::Canonical => (),
            Wire::DirtyPadding => *raw.last_mut().unwrap() = 1,
            Wire::Truncated => { raw.pop(); }
            Wire::TrailingWord => raw.extend(word(0)),
        }
        let bank: Vec<u8> = (0u8..65).map(|b| b ^ 0x73).collect();
        let value = index as u128 | (width as u128) << 8;
        let versions = order(self.saved, self.reverse);
        let (fields, outputs) = result_fields("Entry[]", &versions);
        let initial = if self.saved > 0 { "Entry[] initial=live;" } else { "" };
        let middle = if self.saved > 1 { "Entry[] middle=live;" } else { "" };
        let changes = "rows[k].left=concat(rows[k].right,patch);
            rows[k].amount=rows[k].amount+len(rows[k].left);
            rows[k].right=original[j].left;";
        let (helper, edit) = if self.helper {
            (format!("fn revise(Entry[] rows,Entry[] original,uint k,uint j,bytes patch)->Entry[]{{
                {changes}return rows;
            }}"), "live=revise(live,live,k,j,patch);".to_string())
        } else {
            (String::new(), format!("Entry[] original=live;Entry[] rows=live;{changes}live=rows;"))
        };
        let layout = Entry::layout(self.swapped);
        let exit = if self.revert { "revert" } else { "halt" };
        let source = format!("{layout}
            struct Ledger {{bytes detached;{fields}bytes echoed;}}
            {helper}
            (bool ok,bytes reply)=call(0x0000000000000000000000000000000000000004,0,0x{});
            if(!ok){{revert 'read';}}
            Entry[] live=(Entry[]).decode(reply);
            uint k=callvalue()&255;uint j=(k+1)%len(live);
            bytes patch=slice(0x{},0,callvalue()>>8);
            {initial}{edit}
            bytes detached=live[k].left;
            {middle}
            live[j]=live[k];live[j].left=bytes(callvalue());
            live[k].right=concat(live[k].right,0xab);
            (bool sent,bytes echo)=call(0x0000000000000000000000000000000000000004,0,detached);
            if(!sent){{revert 'send';}}
            {exit} Ledger(detached,{outputs},echo);", hex::encode(&raw), hex::encode(&bank));
        let address = Address::with_last_byte(4);
        let mut calls = vec![(address, raw)];
        let valid = matches!(wire, Wire::Canonical) && index < rows.len() && width <= bank.len();
        let expected = if valid {
            let initial = table(&rows, self.swapped);
            let j = (index + 1) % rows.len();
            let sibling = rows[j].left.clone();
            let detached = [rows[index].right.as_slice(), &bank[..width]].concat();
            rows[index].amount += detached.len() as u128;
            rows[index].left = detached.clone();
            rows[index].right = sibling;
            let middle = table(&rows, self.swapped);
            rows[j] = rows[index].clone();
            rows[j].left = word(value);
            rows[index].right.push(0xab);
            let states = [initial, middle, table(&rows, self.swapped)];
            let mut result = frame(&detached);
            for i in versions { result.extend_from_slice(&states[i]); }
            result.extend(frame(&detached));
            calls.push((address, detached));
            frame(&result)
        } else {
            Vec::new()
        };
        let label = format!("{self:?} {wire:?}");
        let input = case(&label, value, expected, self.revert || !valid, calls.len());
        let effects = behavior(&input, &compile(&source), &[]);
        performance::engine::trace(&effects, fixture().env.executor, &calls);
        assert!(effects.storage.is_empty() && effects.logs.is_empty());
    }
}

#[test]
fn reordered_multi_tail_tables_preserve_each_version_and_the_detached_call_payload() {
    for saved in 0..=2 {
        for (count, index, width, swapped, reverse, helper) in [
            (1, 0, 0, false, true, true), (2, 1, 31, true, false, false),
            (3, 0, 32, true, true, true), (4, 2, 33, false, false, false),
            (3, 2, 65, false, true, true),
        ] {
            Revision { count, saved, swapped, reverse, helper, revert: width == 33 }
                .run(index, width, Wire::Canonical);
        }
    }
}

#[test]
fn malformed_unread_or_overwritten_siblings_fail_before_a_second_call() {
    for swapped in [false, true] {
        let revision = Revision { count: 4, saved: 0, swapped, reverse: false, helper: true, revert: false };
        for wire in [Wire::DirtyPadding, Wire::Truncated, Wire::TrailingWord] {
            revision.run(0, 7, wire);
            revision.run(if swapped { 3 } else { 2 }, 7, wire);
        }
    }
}

#[test]
fn out_of_range_record_or_patch_reverts_before_forwarding_the_detached_child() {
    for helper in [false, true] {
        let revision = Revision { count: 2, saved: 2, swapped: true, reverse: true, helper, revert: false };
        revision.run(2, 1, Wire::Canonical);
        revision.run(1, 66, Wire::Canonical);
    }
}

#[derive(Clone)]
struct Page {
    strips: [Vec<u128>; 2],
    note: Vec<u8>,
}

fn words(values: &[u128]) -> Vec<u8> {
    sequence(&values.iter().copied().map(word).collect::<Vec<_>>())
}

fn pages(rows: &[Page]) -> Vec<u8> {
    sequence(&rows.iter().map(|row| {
        let strips = sequence(&row.strips.each_ref().map(|strip| words(strip)));
        frame(&[strips, frame(&row.note)].concat())
    }).collect::<Vec<_>>())
}

fn forked_pages(row: usize, col: usize, depth: usize, seed: u16) {
    let source = "struct Page {uint[][] strips;bytes note;}
        struct Archive {uint[] before;Page[] front;Page[] back;Page[] original;uint[] detached;}
        fn fork(Page[] first,Page[] second,uint i,uint j,uint k)->(Page[] a,Page[] b){
            first[i].strips[j][k]=callvalue()+1;
            push(first[i].strips[1-j],second[i].strips[j][k]);
            second[1-i]=first[i];
            second[1-i].strips[j]=second[i].strips[1-j];
            second[i].strips[1-j][k]=callvalue()+2;
            first[i].note=concat(first[i].note,0xcc);
            return (first,second);
        }
        uint i=callvalue()&3;uint j=(callvalue()>>2)&3;uint k=(callvalue()>>4)&3;
        uint[] base=[4,9];Page item=Page([base,base],0x5a);Page[] rows=[item,item];
        uint[] before=rows[i].strips[j];
        (Page[] front,Page[] back)=fork(rows,rows,i,j,k);
        uint[] detached=back[1-i].strips[j];
        pop(front[i].strips[1-j]);
        push(detached,callvalue()+3);
        rows[i]=Page([detached,detached],0x99);
        rows[i].strips[j][0]=callvalue()+4;
        halt Archive(before,front,back,rows,detached);";
    let value = (row | col << 2 | depth << 4) as u128 | u128::from(seed) << 6;
    if row >= 2 || col >= 2 || depth >= 2 {
        reject(source, value, vec![]);
        return;
    }
    let base = vec![4, 9];
    let item = Page { strips: [base.clone(), base.clone()], note: vec![0x5a] };
    let mut rows = vec![item; 2];
    let mut front = rows.clone();
    let mut back = rows.clone();
    front[row].strips[col][depth] = value + 1;
    front[row].strips[1-col].push(base[depth]);
    back[1-row] = front[row].clone();
    back[1-row].strips[col] = base.clone();
    back[row].strips[1-col][depth] = value + 2;
    front[row].note.push(0xcc);
    let mut detached = back[1-row].strips[col].clone();
    front[row].strips[1-col].pop();
    detached.push(value + 3);
    rows[row] = Page { strips: [detached.clone(), detached.clone()], note: vec![0x99] };
    rows[row].strips[col][0] = value + 4;
    check(source, value, frame(&[
        words(&base), pages(&front), pages(&back), pages(&rows), words(&detached),
    ].concat()));
}

#[test]
fn equal_arguments_tuple_returns_and_shared_siblings_detach_only_the_edited_path() {
    for i in 0..2 {
        for j in 0..2 {
            for k in 0..2 { forked_pages(i, j, k, 39); }
        }
    }
}

#[test]
fn invalid_nested_paths_revert_before_returning_partial_snapshots() {
    for (i, j, k) in [(2,0,0), (1,2,0), (1,1,2)] { forked_pages(i, j, k, 3); }
}

fn ticket(saved: usize, swapped: bool, reverse: bool) -> (String, Vec<u8>) {
    let versions = order(saved, reverse);
    let layout = Entry::layout(swapped);
    let (fields, outputs) = result_fields("Entry", &versions);
    let seed = if swapped { "0xff00,callvalue(),bytes(callvalue())" }
        else { "bytes(callvalue()),callvalue(),0xff00" };
    let initial = if saved > 0 { "Entry initial=live;" } else { "" };
    let middle = if saved > 1 { "Entry middle=live;" } else { "" };
    let source = format!("{layout}struct Tickets {{{fields}}}
        Entry live=Entry({seed});{initial}
        live.right=concat(live.left,0xcafe);live.amount=live.amount+7;
        {middle}live.left=bytes(live.amount);live.amount=live.amount+11;
        halt Tickets({outputs});");

    const DUP: u8 = 8;
    const VALUE: u8 = 22;
    const ADD: u8 = 30;
    let mut tape = Tape::default();
    tape.op(VALUE);
    for (base, increment) in [(0, 7), (32, 11)] {
        tape.range(DUP, base, 32);
        tape.number(increment);
        tape.op(ADD);
    }
    let size = |v: usize| 4u32 + 32 + (4 + 32) + (4 + if v == 0 { 2 } else { 34 });
    let total = versions.iter().copied().map(size).sum::<u32>();
    tape.push(&total.to_le_bytes());
    for version in versions {
        tape.push(&(size(version) - 4).to_le_bytes());
        for field in if swapped { [2, 1, 0] } else { [0, 1, 2] } {
            match field {
                0 => {
                    tape.push(&32u32.to_le_bytes());
                    tape.range(DUP, if version == 2 { 32 } else { 0 }, 32);
                }
                1 => tape.range(DUP, version as u32 * 32, 32),
                _ if version == 0 => tape.push(&frame(&[0xff, 0])),
                _ => {
                    tape.push(&34u32.to_le_bytes());
                    tape.range(DUP, 0, 32);
                    tape.push(&[0xca, 0xfe]);
                }
            }
        }
    }
    (source, tape.finish(96, 4 + total))
}

fn ticket_result(value: u128, saved: usize, swapped: bool, reverse: bool) -> Vec<u8> {
    let mut item = Entry { left: word(value), amount: value, right: vec![0xff, 0] };
    let initial = item.native(swapped);
    item.right = item.left.clone();
    item.right.extend([0xca, 0xfe]);
    item.amount += 7;
    let middle = item.native(swapped);
    item.left = word(item.amount);
    item.amount += 11;
    let versions = [initial, middle, item.native(swapped)];
    frame(&order(saved, reverse).into_iter().map(|i| versions[i].clone())
        .collect::<Vec<_>>().concat())
}

#[test]
fn runtime_versions_and_the_handwritten_reference_replay_across_word_carries() {
    for saved in 0..=2 {
        let (source, reference) = ticket(saved, true, false);
        let code = compile(&source);
        for value in [0, 249, 65529, u64::MAX as u128] {
            let expected = ticket_result(value, saved, true, false);
            let input = case("multi-tail versions", value, expected, false, 0);
            behavior(&input, &code, &[]);
            behavior(&input, &reference, &[]);
        }
    }
}

fn ticket_cost(saved: usize, swapped: bool, reverse: bool, value: u128) {
    let (source, reference) = ticket(saved, swapped, reverse);
    let label = format!("record snapshots={saved} swapped={swapped} reverse={reverse}");
    manual(&label, &source, &reference, value, ticket_result(value, saved, swapped, reverse));
}

#[test]
fn single_live_record_cost_tracks_handwritten_field_updates() {
    ticket_cost(0, false, false, 248);
}

#[test]
fn retained_record_cost_tracks_handwritten_field_updates() {
    ticket_cost(1, true, true, 249);
}

#[test]
fn two_saved_records_cost_tracks_handwritten_field_updates() {
    ticket_cost(2, false, true, 65529);
}

#[derive(Clone, Copy, Debug)]
struct Edits {
    count: usize,
    saved: usize,
    reverse: bool,
}

impl Edits {
    fn source(self, deferred: bool) -> String {
        let versions = order(self.saved, self.reverse);
        let (fields, outputs) = result_fields("Entry[]", &versions);
        let rows = vec!["item"; self.count].join(",");
        let initial = if self.saved > 0 { "Entry[] initial=live;" } else { "" };
        let middle = if self.saved > 1 { "Entry[] middle=live;" } else { "" };
        let (start, target, commit) = if deferred {
            ("uint running=proof;", "running", "live[slot].amount=running;")
        } else {
            ("", "live[slot].amount", "")
        };
        let snapshot = if self.saved > 1 {
            format!("if(i==(turns+1)/2){{{commit}middle=live;}}")
        } else { String::new() };
        format!("{}
            struct State {{uint proof;{fields}}}
            uint turns=callvalue()&255;uint slot=(callvalue()>>8)&255;
            Entry item=Entry(0x11,callvalue()>>16,0xff00);
            Entry[] live=[{rows}];{initial}{middle}
            uint proof=live[slot].amount;{start}
            uint i=0;while{{
                if(i==turns){{break;}}
                {target}={target}*3+i+1;
                proof=proof+{target};
                i=i+1;{snapshot}
            }}
            {commit}halt State(proof,{outputs});", Entry::layout(false))
    }

    fn input(self, turns: usize, slot: usize, seed: u16) -> Case {
        let value = turns as u128 | (slot as u128) << 8 | u128::from(seed) << 16;
        let label = format!("repeated edits {self:?}, turns={turns}, slot={slot}");
        if slot >= self.count { return case(&label, value, vec![], true, 0); }
        let entry = Entry { left: vec![0x11], amount: seed.into(), right: vec![0xff, 0] };
        let mut live = vec![entry; self.count];
        let initial = table(&live, false);
        let mut middle = initial.clone();
        let mut proof = live[slot].amount;
        for i in 1..=turns {
            live[slot].amount = 3 * live[slot].amount + i as u128;
            proof += live[slot].amount;
            if i == turns.div_ceil(2) { middle = table(&live, false); }
        }
        let states = [initial, middle, table(&live, false)];
        let mut data = word(proof);
        for version in order(self.saved, self.reverse) {
            data.extend_from_slice(&states[version]);
        }
        case(&label, value, frame(&data), false, 0)
    }

    fn gas(self, turns: usize, slot: usize) {
        let input = self.input(turns, slot, 31);
        compare(&input, &compile(&self.source(false)), &compile(&self.source(true)), &[]);
    }

    fn traffic(self) {
        let small = self.input(2, self.count / 2, 31);
        let large = self.input(22, self.count / 2, 31);
        assert_eq!(small.expected.len(), large.expected.len());
        let growth = |deferred| {
            let code = compile(&self.source(deferred));
            let low = cost(&small, &code, &[]);
            let high = cost(&large, &code, &[]);
            [high.copied.saturating_sub(low.copied), high.mcopy.saturating_sub(low.mcopy), high.peak]
        };
        let actual = growth(false);
        let reference = growth(true);
        for (i, metric) in ["additional DUP bytes", "additional MCOPY bytes", "peak frame"].iter().enumerate() {
            assert!(actual[i] <= 3 * reference[i],
                "{self:?} {metric} {} exceeds 3× matched {}", actual[i], reference[i]);
        }
    }
}

#[test]
fn repeated_writes_and_deferred_commits_observe_the_same_midpoint_and_latest_row() {
    for saved in 0..=2 {
        let edits = Edits { count: 5, saved, reverse: saved != 1 };
        for deferred in [false, true] {
            let code = compile(&edits.source(deferred));
            for (turns, slot) in [(0, 0), (1, 4), (2, 3), (7, 1), (12, 2), (0, 5), (5, 6)] {
                behavior(&edits.input(turns, slot, 127), &code, &[]);
            }
        }
    }
}

#[test]
fn private_table_writes_stay_close_to_a_single_final_commit() {
    Edits { count: 9, saved: 0, reverse: false }.gas(22, 4);
}

#[test]
fn writes_with_one_live_alias_stay_close_to_a_single_final_commit() {
    Edits { count: 9, saved: 1, reverse: true }.gas(22, 8);
}

#[test]
fn writes_with_multiple_live_aliases_stay_close_to_commits_at_observable_boundaries() {
    Edits { count: 9, saved: 2, reverse: false }.gas(22, 0);
}

#[test]
fn extra_mutations_of_a_private_table_copy_only_working_values() {
    Edits { count: 17, saved: 0, reverse: false }.traffic();
}

#[test]
fn a_retained_original_does_not_force_a_table_copy_for_every_write() {
    Edits { count: 17, saved: 1, reverse: false }.traffic();
}

#[test]
fn extra_mutations_between_captures_keep_copy_traffic_and_peak_bounded() {
    Edits { count: 17, saved: 2, reverse: true }.traffic();
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 16, failure_persistence: None, ..Default::default() })]

    #[test]
    fn generated_alias_placements_and_schema_orders_preserve_native_replies(
        count in 1usize..=5, saved in 0usize..=2, swapped in any::<bool>(),
        reverse in any::<bool>(), helper in any::<bool>(), revert in any::<bool>(),
        index in 0usize..=5, width in 0usize..=67,
    ) {
        Revision { count, saved, swapped, reverse, helper, revert }.run(index, width, Wire::Canonical);
    }

    #[test]
    fn generated_invalid_tails_fail_even_when_the_last_entry_is_replaced(
        count in 2usize..=5, swapped in any::<bool>(), helper in any::<bool>(),
        width in 0usize..=65, wire in prop::sample::select(vec![Wire::DirtyPadding, Wire::Truncated, Wire::TrailingWord]),
    ) {
        let revision = Revision { count, saved: 0, reverse: false, swapped, helper, revert: false };
        revision.run(count - 2, width, wire);
    }

    #[test]
    fn generated_nested_edits_keep_returned_aliases_distinct(
        i in 0usize..2, j in 0usize..2, k in 0usize..2, seed in any::<u16>(),
    ) {
        forked_pages(i, j, k, seed);
    }

    #[test]
    fn generated_runtime_versions_follow_the_value_model_across_layouts(
        saved in 0usize..=2, swapped in any::<bool>(), reverse in any::<bool>(), value in any::<u64>(),
    ) {
        let (source, reference) = ticket(saved, swapped, reverse);
        let expected = ticket_result(value.into(), saved, swapped, reverse);
        let input = case("generated versions", value.into(), expected, false, 0);
        behavior(&input, &compile(&source), &[]);
        behavior(&input, &reference, &[]);
    }

    #[test]
    fn generated_repeated_edits_keep_readbacks_and_shared_rows_independent(
        count in 2usize..=9, saved in 0usize..=2, reverse in any::<bool>(), seed in any::<u16>(),
        turns in 0usize..=22, slot in 0usize..10,
    ) {
        let edits = Edits { count, saved, reverse };
        let input = edits.input(turns, slot, seed);
        for deferred in [false, true] {
            behavior(&input, &compile(&edits.source(deferred)), &[]);
        }
    }

    #[test]
    fn generated_multi_tail_record_cost_tracks_the_runtime_reference(
        saved in 0usize..=2, swapped in any::<bool>(), reverse in any::<bool>(), value in any::<u64>(),
    ) {
        ticket_cost(saved, swapped, reverse, value.into());
    }

    #[test]
    fn generated_edit_cost_tracks_the_same_logical_capture_points(
        count in 2usize..=11, saved in 0usize..=2, reverse in any::<bool>(),
        turns in 3usize..=22, slot in 0usize..11,
    ) {
        Edits { count, saved, reverse }.gas(turns, slot % count);
    }
}
