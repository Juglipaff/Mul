#[path = "common/ownership.rs"]
mod ownership;

use ownership::*;
use proptest::prelude::*;
use revm::primitives::hex;

const PERIODS: [usize; 4] = [2, 3, 5, 17];

fn words(items: &[u128]) -> Vec<u8> {
    sequence(&items.iter().copied().map(word).collect::<Vec<_>>())
}

fn literals(items: &[u128]) -> String {
    items.iter().map(u128::to_string).collect::<Vec<_>>().join(",")
}

#[derive(Clone, Copy, Debug)]
struct Ring {
    width: usize,
    fixed: Option<usize>,
    skip: bool,
    snapshots: usize,
}

impl Ring {
    fn initial(self) -> Vec<u128> {
        (1..=self.width).map(|i| 11 * i as u128 + 3).collect()
    }

    fn source(self) -> String {
        let init = literals(&self.initial());
        let period = self.fixed.map_or_else(|| "(callvalue()>>8)&255".into(), |p| p.to_string());
        let skip = if self.skip { "if(i%3==0){i=i+1;continue;}" } else { "" };
        let (schema, save, capture, result) = match self.snapshots {
            0 => ("", "", "", "live"),
            1 => ("struct Seen{uint[] now;uint[] initial;}", "uint[] original=live;",
                "", "Seen(live,original)"),
            2 => ("struct Seen{uint[] now;uint[] initial;uint[] saved;}",
                "uint[] original=live;uint[] mid=live;", "if(i==n/2){mid=live;}",
                "Seen(live,original,mid)"),
            _ => unreachable!(),
        };
        format!("{schema}uint[] live=[{init}];{save}
            uint n=callvalue()&255;uint period={period};uint seed=callvalue()>>16;uint i=0;
            while{{if(i==n){{break;}}{capture}{skip}
                uint slot=(i+1)%period;live[slot]=live[slot]+seed+i;i=i+1;}}
            halt {result};")
    }

    fn input(self, n: usize, period: usize, seed: u16) -> Case {
        let value = n as u128 | (period as u128) << 8 | u128::from(seed) << 16;
        let label = format!("ring {self:?} rounds={n} period={period} seed={seed}");
        let period = self.fixed.unwrap_or(period);
        let initial = self.initial();
        let mut live = initial.clone();
        let mut saved = initial.clone();
        for i in 0..n {
            if i == n / 2 { saved = live.clone(); }
            if self.skip && i % 3 == 0 { continue; }
            let Some(index) = (i + 1).checked_rem(period).filter(|&k| k < live.len()) else {
                return case(&label, value, vec![], true, 0);
            };
            live[index] += u128::from(seed) + i as u128;
        }
        let out = match self.snapshots {
            0 => words(&live),
            1 => frame(&[words(&live), words(&initial)].concat()),
            2 => frame(&[words(&live), words(&initial), words(&saved)].concat()),
            _ => unreachable!(),
        };
        case(&label, value, out, false, 0)
    }

    fn replay(self, inputs: &[(usize, usize, u16)]) {
        let code = compile(&self.source());
        let hand = self.tape();
        for &(n, p, seed) in inputs {
            let input = self.input(n, p, seed);
            let expected = behavior(&input, &hand, &[]);
            assert_eq!(behavior(&input, &code, &[]), expected, "{}", input.name);
        }
    }

    fn gas(self, n: usize, period: usize, seed: u16) {
        let input = self.input(n, period, seed);
        compare(&input, &compile(&self.source()), &self.tape(), &[]);
    }

    fn tape(self) -> Vec<u8> {
        const DUP: u8 = 8;
        const SWAP: u8 = 9;
        const POP: u8 = 10;
        const VALUE: u8 = 22;
        const ADD: u8 = 30;
        const MUL: u8 = 32;
        const MOD: u8 = 35;
        const EQ: u8 = 40;
        const GT: u8 = 41;
        const AND: u8 = 46;
        const XOR: u8 = 48;
        const SHR: u8 = 50;
        const N: u32 = 0;
        const SEED: u32 = 32;
        const I: u32 = 64;
        const PERIOD: u32 = 96;
        let mut t = Tape::default();
        t.op(VALUE);
        t.number(255);
        t.op(AND);
        t.op(VALUE);
        t.number(16);
        t.op(SHR);
        t.number(0);
        let start = if self.fixed.is_none() {
            t.op(VALUE);
            t.number(8);
            t.op(SHR);
            t.number(255);
            t.op(AND);
            PERIOD + 32
        } else { PERIOD };
        let rows = words(&self.initial());
        let bytes = rows.len() as u32;
        let total = bytes * (self.snapshots as u32 + 1);
        let live = if self.snapshots > 0 {
            t.push(&total.to_le_bytes());
            start + 4
        } else { start };
        t.push(&rows);
        for _ in 0..self.snapshots { t.range(DUP, live, bytes); }
        let top = live + total;
        let head = t.0.len() as u32;
        t.range(DUP, I, 32);
        t.range(DUP, N, 32);
        t.op(EQ);
        let done = t.branch();
        if self.snapshots == 2 {
            t.range(DUP, N, 32);
            t.number(1);
            t.op(SHR);
            t.range(DUP, I, 32);
            t.op(XOR);
            t.number(0);
            t.op(GT);
            let no_capture = t.branch();
            t.range(DUP, live, bytes);
            t.range(SWAP, live + 2 * bytes, bytes);
            t.range(POP, top, bytes);
            t.mark(no_capture);
        }
        let skip = self.skip.then(|| {
            t.range(DUP, I, 32);
            t.number(3);
            t.op(MOD);
            t.number(0);
            t.op(EQ);
            t.branch()
        });
        let mut failures = vec![];
        if self.fixed.is_none() {
            t.range(DUP, PERIOD, 32);
            t.number(0);
            t.op(EQ);
            failures.push(t.branch());
        }
        t.range(DUP, I, 32);
        t.number(1);
        t.op(ADD);
        if let Some(period) = self.fixed { t.number(period as u128); }
        else { t.range(DUP, PERIOD, 32); }
        t.op(MOD);
        if self.fixed.is_none_or(|p| p > self.width) {
            t.range(DUP, top, 32);
            t.number((self.width - 1) as u128);
            t.op(GT);
            failures.push(t.branch());
        }
        t.number(32);
        t.op(MUL);
        t.number(u128::from(live + 4));
        t.op(ADD);
        t.range(DUP, top + 28, 4);
        t.push(&32u32.to_be_bytes());
        t.op(DUP);
        t.range(DUP, SEED, 32);
        t.op(ADD);
        t.range(DUP, I, 32);
        t.op(ADD);
        t.range(DUP, top + 28, 4);
        t.push(&32u32.to_be_bytes());
        t.op(SWAP);
        t.range(POP, top, 64);
        if let Some(skip) = skip { t.mark(skip); }
        t.range(DUP, I, 32);
        t.number(1);
        t.op(ADD);
        t.range(SWAP, I, 32);
        t.range(POP, top, 32);
        t.jump(head);
        for patch in failures {
            t.mark(patch);
            t.range(3, 0, 0);
        }
        t.mark(done);
        t.finish(start, top - start)
    }
}

#[test]
fn partial_and_wrapped_cycles_replay_against_the_same_runtime_program() {
    for p in PERIODS {
        for snapshots in 0..=2 {
            for fixed in [Some(p), None] {
                let ring = Ring { width: p, fixed, snapshots, skip: snapshots == 2 };
                ring.replay(&[(0,p,0), (p-1,p,1), (p,p,13), (p+1,p,7), (2*p+1,p,65535)]);
            }
        }
    }
}

#[test]
fn invalid_periods_and_missing_slots_only_fail_on_an_executed_access() {
    for skip in [false, true] {
        let ring = Ring { width: 3, fixed: None, snapshots: 2, skip };
        ring.replay(&[(0,0,7), (1,0,7), (2,0,7), (2,4,5), (3,4,5), (5,1,2), (7,2,3)]);
        Ring { width: 4, ..ring }.replay(&[(4,5,11), (5,5,13), (9,5,17)]);
    }
}

#[test]
fn fixed_period_updates_track_in_place_writes() {
    for p in PERIODS {
        for snapshots in 0..=2 {
            Ring { width: p, fixed: Some(p), snapshots, skip: false }.gas(2*p+1, p, 31);
        }
    }
}

#[test]
fn checked_runtime_periods_and_skipped_updates_track_in_place_writes() {
    for p in PERIODS {
        for snapshots in 0..=2 {
            Ring { width: p+2, fixed: None, snapshots, skip: true }.gas(2*p+3, p, 47);
        }
    }
}

#[derive(Clone)]
struct Parcel {
    memo: Vec<u8>,
    weight: u128,
    fee: u128,
}

impl Parcel {
    fn encode(&self) -> Vec<u8> {
        frame(&[frame(&self.memo), word(self.weight), word(self.fee)].concat())
    }
}

fn table(rows: &[Parcel]) -> Vec<u8> {
    sequence(&rows.iter().map(Parcel::encode).collect::<Vec<_>>())
}

fn parcels(size: usize) -> (String, Vec<Parcel>) {
    let rows = (0..size).map(|i| Parcel {
        memo: vec![0xc0 + i as u8; (i+1)%5],
        weight: 13 + 7*i as u128,
        fee: 9 + i as u128,
    }).collect::<Vec<_>>();
    let text = rows.iter().map(|r| format!("Parcel(0x{},{},{})",
        hex::encode(&r.memo), r.weight, r.fee)).collect::<Vec<_>>().join(",");
    (text, rows)
}

const PARCEL: &str = "struct Parcel{bytes memo;uint weight;uint fee;}";

fn overwrite(size: usize, period: usize, n: usize, seed: u8, take: usize, fixed: bool) {
    let (rows, mut live) = parcels(size);
    let stride = if fixed { period.to_string() } else { "(callvalue()>>8)&255".into() };
    let source = format!("{PARCEL}
        struct Report{{Parcel[] saved;Parcel item;Parcel[] latest;Parcel[] initial;}}
        fn detach(Parcel p)->Parcel{{p.memo=concat(p.memo,0xfe);return p;}}
        Parcel[] live=[{rows}];Parcel[] initial=live;Parcel[] saved=live;Parcel item=live[0];
        uint n=callvalue()&255;uint period={stride};uint seed=(callvalue()>>16)&255;
        uint capture=callvalue()>>24;uint i=0;
        while{{if(i==n){{break;}}i=i+1;if((i+seed)%4==0){{continue;}}
            uint k=(i+seed)%period;Parcel prior=live[k];
            live[k].weight=prior.weight+i;
            live[k].memo=slice(0x1122334455,0,(seed+i)%6);
            if(i==capture){{saved=live;item=detach(live[k]);}}
            if(i%2==1){{live[k]=Parcel(prior.memo,seed+i,prior.fee+1);}}
            else{{live[k].fee=prior.fee+i;}}
        }}halt Report(saved,item,live,initial);");
    let value = n as u128 | (period as u128) << 8 | u128::from(seed) << 16 | (take as u128) << 24;
    let initial = table(&live);
    let mut saved = initial.clone();
    let mut item = live[0].clone();
    let seed = usize::from(seed);
    for i in 1..=n {
        if (i+seed)%4 == 0 { continue; }
        let Some(k) = (i+seed).checked_rem(period).filter(|&k| k < size) else {
            return reject(&source, value, vec![]);
        };
        let prior = live[k].clone();
        live[k].weight += i as u128;
        live[k].memo = [17,34,51,68,85][..(seed+i)%6].to_vec();
        if i == take {
            saved = table(&live);
            item = live[k].clone();
            item.memo.push(254);
        }
        if i%2 == 1 {
            live[k] = Parcel { memo: prior.memo, weight: (seed+i) as u128, fee: prior.fee+1 };
        } else {
            live[k].fee += i as u128;
        }
    }
    check(&source, value, frame(&[saved, item.encode(), table(&live), initial].concat()));
}

#[test]
fn versions_escaping_between_two_writes_keep_their_original_nested_bytes() {
    for period in PERIODS {
        for fixed in [true, false] {
            overwrite(period, period, period+2, 2, 1, fixed);
            overwrite(period, period, period+1, 0, 2, fixed);
            overwrite(period, period, period+3, 3, 1, fixed);
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Column {
    Fee,
    Payload,
    Weighted,
}

impl Column {
    fn expression(self) -> &'static str {
        match self {
            Self::Fee => "part.fee",
            Self::Payload => "len(part.memo)",
            Self::Weighted => "part.weight*part.fee+len(part.memo)",
        }
    }

    fn term(self, item: &Parcel) -> u128 {
        match self {
            Self::Fee => item.fee,
            Self::Payload => item.memo.len() as u128,
            Self::Weighted => item.weight * item.fee + item.memo.len() as u128,
        }
    }
}

const COLUMNS: [Column; 3] = [Column::Fee, Column::Payload, Column::Weighted];

#[derive(Clone, Copy, Debug)]
enum Direction {
    Front,
    Back,
    Alternating,
}

const DIRECTIONS: [Direction; 3] = [Direction::Front, Direction::Back, Direction::Alternating];

#[derive(Clone, Copy, Debug)]
struct Drain {
    size: usize,
    column: Column,
    direction: Direction,
}

impl Drain {
    fn source(self) -> String {
        let (rows, _) = parcels(self.size);
        let term = self.column.expression();
        let front = match self.direction {
            Direction::Front => "true",
            Direction::Back => "false",
            Direction::Alternating => "i%2==1",
        };
        format!("{PARCEL}
            struct Receipt{{Parcel[] remaining;uint trace;Parcel carried;Parcel[] snapshot;uint sum;Parcel[] all;}}
            Parcel[] live=[{rows}];Parcel[] original=live;Parcel[] saved=live;Parcel carried=live[0];
            uint n=callvalue()&255;uint interval=(callvalue()>>8)&255;
            uint capture=(callvalue()>>16)&255;uint stop=(callvalue()>>24)&255;
            uint sum=callvalue()>>32;uint trace=17;uint i=0;
            while{{if(i==n){{break;}}
                if(i==stop){{revert Receipt(live,trace,carried,saved,sum,original);}}
                bool front={front};uint k=len(live)-1;if(front){{k=0;}}
                Parcel part=live[k];sum=sum+{term};trace=(trace*257+part.weight)&65535;
                if(front){{live=slice(live,1,len(live)-1);}}else{{pop(live);}}
                i=i+1;if(i==capture){{saved=live;carried=part;}}
                if(interval!=0&&i%interval==0){{
                    push(live,part);live[len(live)-1].fee=i+3;live[len(live)-1].memo=bytes(sum);
                }}
            }}
            if(len(live)>0){{live[0].weight=live[0].weight+sum;}}
            halt Receipt(live,trace,carried,saved,sum,original);")
    }

    fn input(self, n: usize, interval: usize, capture: usize, stop: usize, seed: u16) -> Case {
        let label = format!("drain {self:?} rounds={n} refill={interval} capture={capture} stop={stop}");
        let value = n as u128 | (interval as u128) << 8 | (capture as u128) << 16
            | (stop as u128) << 24 | u128::from(seed) << 32;
        let (_, mut live) = parcels(self.size);
        let original = table(&live);
        let mut saved = original.clone();
        let mut carried = live[0].clone();
        let mut sum = u128::from(seed);
        let mut trace = 17;
        for i in 0..n.min(stop) {
            if live.is_empty() { return case(&label, value, vec![], true, 0); }
            let front = match self.direction {
                Direction::Front => true,
                Direction::Back => false,
                Direction::Alternating => i%2 == 1,
            };
            let mut part = if front { live.remove(0) } else { live.pop().unwrap() };
            sum += self.column.term(&part);
            trace = (trace*257 + part.weight) & 65535;
            if i+1 == capture {
                saved = table(&live);
                carried = part.clone();
            }
            if interval != 0 && (i+1)%interval == 0 {
                part.fee = i as u128 + 4;
                part.memo = word(sum);
                live.push(part);
            }
        }
        let aborted = stop < n;
        if !aborted && let Some(first) = live.first_mut() { first.weight += sum; }
        let result = frame(&[table(&live),word(trace),carried.encode(),saved,word(sum),original].concat());
        case(&label, value, result, aborted, 0)
    }
}

#[test]
fn refilled_rows_are_independent_of_saved_slices_and_previously_removed_records() {
    for direction in DIRECTIONS {
        for column in COLUMNS {
            let drain = Drain { size: 4, direction, column };
            let code = compile(&drain.source());
            for (n, interval, capture) in [(0,0,1), (4,0,4), (9,1,3), (7,2,6), (5,3,3), (4,4,4)] {
                behavior(&drain.input(n, interval, capture, 255, 63), &code, &[]);
            }
        }
    }
}

#[test]
fn an_early_receipt_precedes_only_the_removals_it_actually_skips() {
    for direction in DIRECTIONS {
        let drain = Drain { size: 3, direction, column: Column::Weighted };
        let code = compile(&drain.source());
        for (n, interval, stop) in [(4,0,0), (4,0,3), (4,0,4), (6,2,5), (7,2,6), (4,1,4)] {
            behavior(&drain.input(n, interval, 2, stop, 191), &code, &[]);
        }
    }
}

#[test]
fn a_discarded_removed_value_does_not_discard_the_empty_pop_check() {
    let source = "uint[] a=[3,9];uint[] old=a;uint i=0;
        while{if(i==callvalue()){break;}pop(a);i=i+1;if(i==2){push(a,21);}}
        halt old;";
    let code = compile(source);
    for n in 0..=4 {
        let expected = if n <= 3 { words(&[3,9]) } else { vec![] };
        behavior(&case("discarded pops", n, expected, n > 3, 0), &code, &[]);
    }
}

fn scan_budget(size: usize, n: usize, seed: u16, column: Column, front: bool, keep: bool) {
    let (init, rows) = parcels(size);
    let term = column.expression();
    let program = |scan| {
        let steps = match (scan, front) {
            (false, false) => "Parcel part=live[len(live)-1];pop(live);",
            (false, true) => "Parcel part=live[0];live=slice(live,1,len(live)-1);",
            (true, false) => "Parcel part=live[len(live)-1-i];",
            (true, true) => "Parcel part=live[i];",
        };
        let trim = match (scan, front) {
            (true, false) => "live=slice(live,0,len(live)-n);",
            (true, true) => "live=slice(live,n,len(live)-n);",
            _ => "",
        };
        let (schema, save, output) = if keep {
            ("struct Output{Parcel[] original;uint trace;Parcel[] now;}",
                "Parcel[] original=live;", "halt Output(original,trace,live);")
        } else {
            ("struct Output{Parcel[] now;uint trace;}", "", "halt Output(live,trace);")
        };
        format!("{PARCEL}{schema}Parcel[] live=[{init}];{save}
            uint n=callvalue()&255;uint sum=callvalue()>>8;uint trace=0;uint i=0;
            while{{if(i==n){{break;}}{steps}
                sum=sum+{term};trace=(trace*31+part.fee)&65535;i=i+1;}}
            {trim}push(live,Parcel(bytes(sum),sum,trace));{output}")
    };
    let mut live = rows.clone();
    let mut sum = u128::from(seed);
    let mut trace = 0;
    for _ in 0..n {
        let part = if front { live.remove(0) } else { live.pop().unwrap() };
        sum += column.term(&part);
        trace = (trace*31+part.fee)&65535;
    }
    live.push(Parcel { memo: word(sum), weight: sum, fee: trace });
    let expected = if keep { frame(&[table(&rows),word(trace),table(&live)].concat()) }
        else { frame(&[table(&live),word(trace)].concat()) };
    let label = format!("scan and trim size={size} n={n} field={column:?} front={front} keep={keep}");
    budget(&label, &program(false), &program(true), n as u128 | u128::from(seed)<<8, expected);
}

#[test]
fn per_row_removal_and_refill_track_one_scan_and_one_trim() {
    for column in COLUMNS {
        for front in [true, false] {
            for keep in [true, false] { scan_budget(13, 11, 117, column, front, keep); }
        }
    }
}

fn width_costs(label: &str, narrow: [Stats; 2], wide: [Stats; 2], extra_slots: usize) {
    let [short, long] = narrow;
    let [short_wide, long_wide] = wide;
    let one_copy = 32 * extra_slots as u64;
    let detail = format!("{label}: narrow={narrow:?}, wide={wide:?}");
    assert!(long.peak <= short.peak + 256 && long_wide.peak <= short_wide.peak + 256,
        "unreachable versions accumulated: {detail}");
    assert!(long_wide.copied.saturating_sub(short_wide.copied)
        <= long.copied.saturating_sub(short.copied) + one_copy, "repeated full-width DUP: {detail}");
    assert!(long_wide.mcopy.saturating_sub(short_wide.mcopy)
        <= long.mcopy.saturating_sub(short.mcopy) + 2 * one_copy, "repeated full-width MCOPY: {detail}");
}

fn ring_workspace(period: usize, snapshots: usize, skip: bool) {
    let measure = |width| {
        let ring = Ring { width, fixed: None, snapshots, skip };
        let code = compile(&ring.source());
        [8, 32].map(|rounds| cost(&ring.input(rounds, period, 71), &code, &[]))
    };
    width_costs(&format!("ring period={period} snapshots={snapshots} skip={skip}"),
        measure(period), measure(period+32), 32);
}

#[test]
fn increasing_unused_ring_capacity_does_not_increase_per_write_copying() {
    for snapshots in 0..=2 { ring_workspace(5, snapshots, true); }
}

fn refill_workspace(retain: bool, delta: u16) {
    let measure = |width: usize| {
        let mut rows = (1..=width as u128).collect::<Vec<_>>();
        let init = literals(&rows);
        let (schema, save, finish) = if retain {
            ("struct Both{uint[] now;uint[] original;}", "uint[] original=rows;", "halt Both(rows,original);")
        } else { ("", "", "halt rows;") };
        let source = format!("{schema}uint[] rows=[{init}];{save}
            uint delta=callvalue()>>8;uint n=callvalue()&255;uint i=0;
            while{{if(i==n){{break;}}uint last=rows[len(rows)-1];pop(rows);
                push(rows,last+delta+i);i=i+1;}}{finish}");
        let code = compile(&source);
        let old = words(&rows);
        [4u128, 28].map(|n| {
            rows[width-1] = width as u128 + n*u128::from(delta) + n*(n-1)/2;
            let expected = if retain { frame(&[words(&rows),old.clone()].concat()) } else { words(&rows) };
            let input = case("pop and refill", n | u128::from(delta)<<8, expected, false, 0);
            cost(&input, &code, &[])
        })
    };
    width_costs(&format!("pop and refill retain={retain} delta={delta}"), measure(5), measure(37), 32);
}

#[test]
fn same_length_pop_and_refill_reuses_the_vacated_slot_without_copying_the_prefix() {
    for retain in [false, true] { refill_workspace(retain, 3); }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 18, max_shrink_iters: 24,
        failure_persistence: None, ..Default::default() })]

    #[test]
    fn runtime_cycles_match_indexed_value_semantics(
        width in 1usize..19, period in 0usize..22, rounds in 0usize..40,
        seed in any::<u16>(), skip in any::<bool>(), snapshots in 0usize..3,
    ) {
        Ring { width, fixed: None, snapshots, skip }.replay(&[(rounds, period, seed)]);
    }

    #[test]
    fn whole_record_overwrites_cannot_destroy_retained_versions(
        width in 1usize..11, p in 0usize..12, n in 0usize..17,
        seed in any::<u8>(), take in 0usize..17, literal in any::<bool>(),
    ) {
        overwrite(width, p, n, seed, take, literal && p != 0);
    }

    #[test]
    fn removal_refill_and_exit_order_match_a_deque_of_independent_records(
        size in 1usize..10, n in 0usize..14, refill in 0usize..6, capture in 0usize..14,
        stop in prop_oneof![Just(255usize), 0usize..14], seed in any::<u16>(),
        column in prop::sample::select(COLUMNS.to_vec()),
        direction in prop::sample::select(DIRECTIONS.to_vec()),
    ) {
        let drain = Drain { size, direction, column };
        behavior(&drain.input(n, refill, capture, stop, seed), &compile(&drain.source()), &[]);
    }

    #[test]
    fn period_and_retention_keep_runtime_gas_near_in_place_mutation(
        p in 1usize..19, spare in 0usize..6, n in 1usize..37, seed in any::<u16>(),
        skip in any::<bool>(), snapshots in 0usize..3, literal in any::<bool>(),
    ) {
        let ring = Ring { width: p+spare, fixed: literal.then_some(p), snapshots, skip };
        ring.gas(n, p, seed);
    }

    #[test]
    fn dynamic_removal_counts_track_an_immutable_scan(
        size in 2usize..13, count in 0usize..14, seed in any::<u16>(),
        column in prop::sample::select(COLUMNS.to_vec()), front in any::<bool>(), keep in any::<bool>(),
    ) {
        scan_budget(size, count%(size+1), seed, column, front, keep);
    }

    #[test]
    fn extra_capacity_is_independent_of_the_number_of_cycles_or_refills(
        period in 2usize..18, snapshots in 0usize..3, skip in any::<bool>(), delta in any::<u16>(),
    ) {
        ring_workspace(period, snapshots, skip);
        refill_workspace(snapshots > 0, delta);
    }
}
