#[path = "common/ownership.rs"]
mod ownership;

use ownership::*;
use proptest::prelude::*;
use revm::primitives::hex;
use sha3::{Digest, Keccak256};

fn pool() -> Vec<u8> {
    (0..97).map(|i| (i * 39 + 11) as u8).collect()
}

fn digest(parts: &[&[u8]]) -> Vec<u8> {
    let mut hash = Keccak256::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize().to_vec()
}

#[derive(Clone, Copy, Debug)]
enum Exit {
    Break,
    Halt,
    Revert,
}

#[derive(Clone, Copy, Debug)]
enum Output {
    Table,
    Reversed,
    Detached,
    Digest,
    Lengths,
}

#[derive(Clone, Copy, Debug)]
struct History {
    slots: usize,
    copies: usize,
    period: usize,
    tagged: bool,
    before: bool,
    helper: bool,
    output: Output,
    exit: Exit,
}

#[derive(Clone, Copy, Debug)]
struct Input {
    rounds: usize,
    stop: usize,
    width: usize,
    capture: usize,
}

impl Input {
    fn value(self) -> u128 {
        let fields = [self.rounds, self.stop, self.width, self.capture];
        u32::from_le_bytes(fields.map(|n| u8::try_from(n).unwrap())) as u128
    }
}

#[derive(Clone)]
struct Cell {
    owner: [u8; 20],
    id: u128,
    memo: Vec<u8>,
    tag: Vec<u8>,
}

impl Cell {
    fn encode(&self, tagged: bool) -> Vec<u8> {
        let owner = self.owner.to_vec();
        let id = word(self.id);
        let memo = frame(&self.memo);
        if tagged {
            frame(&[memo, frame(&self.tag), id, owner].concat())
        } else {
            frame(&[owner, id, memo].concat())
        }
    }
}

impl History {
    fn source(self) -> String {
        let fields = if self.tagged {
            "bytes memo;bytes tag;uint id;address owner;"
        } else {
            "address owner;uint id;bytes memo;"
        };
        let rows = (0..self.slots).map(|i| {
            let memo = hex::encode(vec![(i + 1) as u8; i % 4]);
            let owner = hex::encode([(i + 63) as u8; 20]);
            if self.tagged {
                format!("Cell(0x{memo},0x88,{i},0x{owner})")
            } else {
                format!("Cell(0x{owner},{i},0x{memo})")
            }
        }).collect::<Vec<_>>().join(",");
        let mut declarations = String::new();
        let mut save = String::new();
        let mut results = vec![("Cell[]", "live".to_string())];
        for index in 0..self.copies {
            declarations += &format!("Cell[] old{index}=live;");
            save += &format!("if(i==pick+{}){{old{index}=live;}}", 2 * index);
            results.push(("Cell[]", format!("old{index}")));
        }
        results.push(("Cell", "held".to_string()));
        results.push(("bytes", "hash".to_string()));
        if matches!(self.output, Output::Reversed) { results.reverse(); }
        let (layout, result) = match self.output {
            Output::Digest => (String::new(), "hash".to_string()),
            Output::Detached => (String::new(), "held".to_string()),
            Output::Lengths => (String::new(), "len(held.memo)+len(live[0].memo)+len(hash)".to_string()),
            Output::Table | Output::Reversed => {
                let mut layout = String::from("struct Report {");
                for (ty, name) in &results { layout += &format!("{ty} {name};"); }
                layout.push('}');
                let values = results.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>().join(",");
                (layout, format!("Report({values})"))
            }
        };
        let early = match self.exit {
            Exit::Break => "break;".to_string(),
            Exit::Halt => format!("halt {result};"),
            Exit::Revert => format!("revert {result};"),
        };
        let (function, detach) = if self.helper {
            ("fn detach(Cell item)->Cell{item.memo=concat(item.memo,0xfd);return item;}",
             "held=detach(live[slot]);")
        } else {
            ("", "held=live[slot];held.memo=concat(held.memo,0xfd);")
        };
        let new = if self.tagged { "Cell(tail,hash,id,owner)" } else { "Cell(owner,id,tail)" };
        let (pre, post) = if self.before { (save.as_str(), "") } else { ("", save.as_str()) };
        let data = hex::encode(pool());
        let period = self.period;
        format!("struct Cell {{{fields}}}{layout}{function}
            uint n=callvalue()&255;uint stop=(callvalue()>>8)&255;
            uint width=(callvalue()>>16)&255;uint pick=callvalue()>>24;
            bytes data=0x{data};Cell[] live=[{rows}];{declarations}
            Cell held=live[0];bytes hash=0xa1b2;uint i=0;
            while{{
                if(i==n){{break;}}if(i==stop){{{early}}}i=i+1;
                if(i%{period}==0){{continue;}}
                uint slot=(i+1)%len(live);uint id=callvalue()+i;
                bytes chunk=concat(bytes(id),slice(data,0,width));
                hash=keccak(concat(hash,chunk));bytes tail=slice(chunk,32,width);
                address owner=caller();if(i%2==0){{owner=self();}}
                {pre}live[slot]={new};{post}
                if(i%3==1){{{detach}}}
            }}halt {result};")
    }

    fn expected(self, input: Input) -> Case {
        let data = pool();
        let label = format!("{self:?} {input:?}");
        let mut live = (0..self.slots).map(|i| Cell {
            owner: [(i + 63) as u8; 20],
            id: i as u128,
            memo: vec![(i + 1) as u8; i % 4],
            tag: vec![0x88],
        }).collect::<Vec<_>>();
        let mut versions = vec![live.clone(); self.copies];
        let mut held = live[0].clone();
        let mut hash = vec![0xa1, 0xb2];
        for i in 1..=input.rounds.min(input.stop) {
            if i % self.period == 0 { continue; }
            let Some(tail) = data.get(..input.width) else {
                return case(&label, input.value(), vec![], true, 0);
            };
            let id = input.value() + i as u128;
            hash = digest(&[&hash, &word(id), tail]);
            let slot = (i + 1) % self.slots;
            let owner = if i % 2 == 0 { fixture().env.executor.into_array() } else { [0x22; 20] };
            let prior = live.clone();
            live[slot] = Cell { owner, id, memo: tail.to_vec(), tag: hash.clone() };
            for (j, version) in versions.iter_mut().enumerate() {
                if i == input.capture + 2*j {
                    *version = if self.before { prior.clone() } else { live.clone() };
                }
            }
            if i % 3 == 1 {
                held = live[slot].clone();
                held.memo.push(0xfd);
            }
        }
        let table = |v: &[Cell]| sequence(&v.iter().map(|c| c.encode(self.tagged)).collect::<Vec<_>>());
        let expected = match self.output {
            Output::Digest => frame(&hash),
            Output::Detached => held.encode(self.tagged),
            Output::Lengths => word((held.memo.len() + live[0].memo.len() + hash.len()) as u128),
            Output::Table | Output::Reversed => {
                let mut fields = vec![table(&live)];
                fields.extend(versions.iter().map(|v| table(v)));
                fields.push(held.encode(self.tagged));
                fields.push(frame(&hash));
                if matches!(self.output, Output::Reversed) { fields.reverse(); }
                frame(&fields.concat())
            }
        };
        let revert = input.stop < input.rounds && matches!(self.exit, Exit::Revert);
        case(&label, input.value(), expected, revert, 0)
    }

    fn run(self, inputs: &[Input]) {
        let code = compile(&self.source());
        for &input in inputs {
            behavior(&self.expected(input), &code, &[]);
        }
    }
}

const HISTORY: History = History {
    slots: 3, copies: 1, period: 4, tagged: false, before: false,
    helper: false, output: Output::Table, exit: Exit::Break,
};

#[test]
fn runtime_stop_and_width_keep_old_rows_detached_from_reused_buffers() {
    for (slots, copies, tagged, before) in [
        (1, 0, false, true), (2, 1, true, false), (3, 3, false, false),
        (5, 2, true, true), (17, 3, true, false),
    ] {
        let inputs = [0, 1, 31, 32, 33, 64, 97].map(|width|
            Input { rounds: 2 * slots + 7, stop: 2 * slots + 5, width, capture: 1 });
        for output in [Output::Table, Output::Reversed] {
            History { slots, copies, tagged, before, output, helper: tagged, ..HISTORY }.run(&inputs);
        }
    }
}

#[test]
fn early_return_and_revert_observe_only_the_completed_prefix() {
    let inputs = [0, 1, 2, 3, 4, 7, 12, 13, 14].map(|stop|
        Input { rounds: 13, stop, width: 33, capture: 2 });
    for exit in [Exit::Break, Exit::Halt, Exit::Revert] {
        for output in [Output::Reversed, Output::Digest, Output::Detached, Output::Lengths] {
            History { copies: 3, tagged: true, helper: true, output, exit, ..HISTORY }.run(&inputs);
        }
    }
}

#[test]
fn projection_never_drops_a_reachable_slice_check_or_executes_a_skipped_one() {
    for output in [Output::Digest, Output::Lengths, Output::Detached, Output::Table] {
        for period in [1, 3] {
            let inputs = [0, 1, 7].map(|stop| Input { rounds: 7, stop, width: 98, capture: 1 });
            History { output, period, exit: Exit::Revert, ..HISTORY }.run(&inputs);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 32, failure_persistence: None, ..Default::default() })]

    #[test]
    fn generated_histories_preserve_all_reachable_versions(
        slots in 1usize..9, copies in 0usize..4, period in 2usize..8,
        rounds in 0usize..22, stop in 0usize..24, capture in 0usize..23,
        width in 0usize..101, tagged in any::<bool>(), before in any::<bool>(),
        helper in any::<bool>(), reverse in any::<bool>(), revert in any::<bool>(),
    ) {
        let history = History {
            slots, copies, period, tagged, before, helper,
            output: if reverse { Output::Reversed } else { Output::Table },
            exit: if revert { Exit::Revert } else { Exit::Halt },
        };
        history.run(&[Input { rounds, stop, width, capture }, Input { rounds, stop: 255, width, capture }]);
    }
}

mod nested_loops {
    use super::*;

    const SOURCE: &str = "
        struct Chunk {bytes[] parts;bytes[] frozen;bytes tail;}
        struct Report {Chunk[] past;Chunk[] live;bytes picked;}
        fn build(uint key,uint count,uint stop)->Chunk {
            bytes[] parts=bytes[]();bytes[] frozen=parts;bytes tail=0xaa;uint j=0;
            while {
                if(j==count){break;}
                if(j==stop){return Chunk(parts,frozen,tail);}
                j=j+1;
                bytes scratch=concat(bytes(key),bytes(j));
                tail=slice(scratch,31,33);
                if(j%3==0){continue;}
                push(parts,tail);
                if(j==1){frozen=parts;}
                parts[len(parts)-1]=concat(tail,0xfe);
            }
            return Chunk(parts,frozen,tail);
        }
        Chunk empty=Chunk(bytes[](),bytes[](),0xaa);
        Chunk[] live=[empty,empty];Chunk[] past=live;bytes picked=0x;
        uint n=callvalue()&255;uint count=(callvalue()>>8)&255;
        uint stop=(callvalue()>>16)&255;uint capture=callvalue()>>24;
        uint i=0;
        while {
            if(i==n){break;}
            i=i+1;uint slot=i%2;
            live[slot]=build(i,count,stop);
            if(i==capture){past=live;picked=live[slot].tail;}
            if(slot==0){continue;}
            live[slot].tail=concat(live[slot].tail,0xbb);
        }
        halt Report(past,live,picked);";

    fn input(rounds: u8, count: u8, stop: u8, capture: u8) -> Case {
        let value = u32::from_le_bytes([rounds, count, stop, capture]) as u128;
        let empty = frame(&[sequence(&[]), sequence(&[]), frame(&[0xaa])].concat());
        let mut live = vec![empty; 2];
        let mut past = live.clone();
        let mut picked = vec![];
        for i in 1..=rounds {
            let mut parts = Vec::new();
            let mut frozen = Vec::new();
            let mut tail = vec![0xaa];
            for j in 1..=count.min(stop) {
                tail = [vec![i], word(j.into())].concat();
                if j == 1 { frozen.push(frame(&tail)); }
                if j % 3 != 0 {
                    let mut extended = tail.clone();
                    extended.push(0xfe);
                    parts.push(frame(&extended));
                }
            }
            let encode = |last: &[u8]| frame(&[sequence(&parts), sequence(&frozen), frame(last)].concat());
            let slot = usize::from(i % 2);
            live[slot] = encode(&tail);
            if i == capture {
                past = live.clone();
                picked = tail.clone();
            }
            if slot == 1 {
                tail.push(0xbb);
                live[slot] = encode(&tail);
            }
        }
        let expected = frame(&[sequence(&past), sequence(&live), frame(&picked)].concat());
        case("nested helper scratch", value, expected, false, 0)
    }

    #[test]
    fn early_helper_returns_survive_reuse_by_the_outer_loop() {
        let code = compile(SOURCE);
        for (n, count, stop, capture) in [
            (0, 5, 0, 0), (1, 0, 1, 1), (3, 6, 0, 2), (4, 3, 1, 1),
            (6, 4, 3, 3), (7, 8, 8, 2), (8, 7, 9, 9),
        ] {
            behavior(&input(n, count, stop, capture), &code, &[]);
        }
    }

    #[test]
    fn returning_a_nested_value_does_not_pin_dead_helper_allocations() {
        let code = compile(SOURCE);
        for stop in [3, 5] {
            let [warm, end] = [6, 24].map(|n| cost(&input(n, 5, stop, 3), &code, &[]));
            assert!(end.peak <= warm.peak + 4 * 32, "stop={stop}, warm={warm:?}, end={end:?}");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 18, failure_persistence: None, ..Default::default() })]

        #[test]
        fn escaped_children_match_independent_values_after_break_continue_or_return(
            n in 0u8..10, count in 0u8..9, stop in 0u8..10, capture in 0u8..11,
        ) {
            behavior(&input(n, count, stop, capture), &compile(SOURCE), &[]);
        }
    }
}

fn workspace(history: History, width: usize) {
    let code = compile(&history.source());
    let sample = |rounds| {
        let input = Input { rounds, stop: 255, width, capture: 1 };
        cost(&history.expected(input), &code, &[])
    };
    let (warm, mid, end) = (sample(48), sample(72), sample(96));
    let details = format!("{history:?} width={width} 48={warm:?} 72={mid:?} 96={end:?}");
    assert!(mid.peak.max(end.peak) <= warm.peak + 4 * 32, "unbounded workspace: {details}");
    for (name, a, b, c) in [
        ("DUP bytes", warm.copied, mid.copied, end.copied),
        ("MCOPY bytes", warm.mcopy, mid.mcopy, end.mcopy),
    ] {
        let first = b.saturating_sub(a);
        let next = c.saturating_sub(b);
        assert!(next <= first * 11 / 10 + 4 * 32, "{name} per cycle grew: {details}");
    }
}

#[test]
fn rolling_hash_and_detached_record_reuse_iteration_space() {
    for output in [Output::Digest, Output::Detached] {
        workspace(History { output, copies: 0, ..HISTORY }, 33);
    }
}

#[test]
fn retaining_more_roots_does_not_retain_every_intermediate_table() {
    for (copies, output, tagged) in [
        (0, Output::Table, false), (1, Output::Reversed, true),
        (3, Output::Table, true), (3, Output::Reversed, false),
    ] {
        workspace(History { copies, output, tagged, helper: true, ..HISTORY }, 65);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 12, max_shrink_iters: 16, failure_persistence: None, ..Default::default() })]

    #[test]
    fn workspace_tracks_live_versions_across_payload_boundaries(
        width in prop::sample::select(vec![0usize, 1, 31, 32, 33, 63, 64, 65, 97]),
        copies in 0usize..4, before in any::<bool>(), tagged in any::<bool>(),
    ) {
        workspace(History { copies, before, tagged, output: Output::Reversed, ..HISTORY }, width);
    }
}

mod rolling_costs {
    use super::*;

    const DUP: u8 = 8;
    const SWAP: u8 = 9;
    const POP: u8 = 10;
    const CALLVALUE: u8 = 22;
    const SHA3: u8 = 29;
    const ADD: u8 = 30;
    const SUB: u8 = 31;
    const MUL: u8 = 32;
    const MOD: u8 = 35;
    const EQ: u8 = 40;

    #[derive(Clone, Copy, Debug)]
    enum Roots {
        Digest,
        Live,
        All { saved: usize, reverse: bool },
    }

    #[derive(Clone, Copy, Debug)]
    struct Chain {
        steps: usize,
        slots: usize,
        width: usize,
        roots: Roots,
    }

    impl Chain {
        fn source(self) -> String {
            let mut declarations = String::new();
            let mut capture = String::new();
            let mut layout = String::new();
            let mut writes = String::new();
            if !matches!(self.roots, Roots::Digest) {
                let initial = vec!["hash"; self.slots].join(",");
                declarations = format!("bytes[] live=[{initial}];");
                writes = "live[(i-1)%len(live)]=hash;".into();
            }
            let result = match self.roots {
                Roots::Digest => "hash".into(),
                Roots::Live => "live".into(),
                Roots::All { saved, reverse } => {
                    let mut fields = vec!["bytes hash;".to_string(), "bytes[] live;".to_string()];
                    let mut names = vec!["hash".to_string(), "live".to_string()];
                    for j in 0..saved {
                        declarations += &format!("bytes[] past{j}=live;");
                        capture += &format!("if(i=={}){{past{j}=live;}}", 2*j+1);
                        fields.push(format!("bytes[] past{j};"));
                        names.push(format!("past{j}"));
                    }
                    if reverse {
                        names.reverse();
                        fields.reverse();
                    }
                    layout = format!("struct Archive {{{}}}", fields.concat());
                    format!("Archive({})", names.join(","))
                }
            };
            let data = hex::encode(&pool()[..self.width]);
            format!("{layout}bytes data=0x{data};bytes hash=bytes(callvalue());{declarations}
                uint i=0;while{{if(i=={}){{break;}}i=i+1;
                bytes chunk=concat(bytes(callvalue()+i),data);
                hash=keccak(concat(hash,chunk));{writes}{capture}}}halt {result};", self.steps)
        }

        fn expected(self, seed: u128) -> Vec<u8> {
            let data = pool();
            let mut hash = word(seed);
            let mut live = vec![hash.clone(); self.slots];
            let mut old = Vec::new();
            if let Roots::All { saved, .. } = self.roots {
                old = vec![live.clone(); saved];
            }
            for i in 1..=self.steps {
                hash = digest(&[&hash, &word(seed + i as u128), &data[..self.width]]);
                live[(i-1) % self.slots] = hash.clone();
                if i % 2 == 1 && i/2 < old.len() { old[i/2] = live.clone(); }
            }
            let table = |rows: &[Vec<u8>]| sequence(&rows.iter().map(|v| frame(v)).collect::<Vec<_>>());
            match self.roots {
                Roots::Digest => frame(&hash),
                Roots::Live => table(&live),
                Roots::All { reverse, .. } => {
                    let mut fields = vec![frame(&hash), table(&live)];
                    fields.extend(old.iter().map(|v| table(v)));
                    if reverse { fields.reverse(); }
                    frame(&fields.concat())
                }
            }
        }

        fn reference(self) -> Vec<u8> {
            let mut tape = Tape::default();
            let data = pool();
            let stride = 64 + self.width as u32;
            let table = 68;
            let table_size = 4 + self.slots as u32 * 36;
            let copies = match self.roots {
                Roots::Digest => 0,
                Roots::Live => 1,
                Roots::All { saved, .. } => saved as u32 + 1,
            };
            let top = table + copies * table_size;
            tape.number(0);
            tape.push(&32u32.to_le_bytes());
            tape.op(CALLVALUE);
            if copies > 0 {
                tape.push(&(self.slots as u32).to_le_bytes());
                for _ in 0..self.slots { tape.range(DUP, 32, 36); }
                for _ in 1..copies { tape.range(DUP, table, table_size); }
            }
            let head = tape.0.len() as u32;
            tape.range(DUP, 0, 32);
            tape.number(self.steps as u128);
            tape.op(EQ);
            let done = tape.branch();
            tape.range(DUP, 0, 32);
            tape.number(1);
            tape.op(ADD);
            tape.range(SWAP, 0, 32);
            tape.range(POP, top, 32);
            if copies > 0 { tape.range(DUP, 36, 32); }
            tape.op(CALLVALUE);
            tape.range(DUP, 0, 32);
            tape.op(ADD);
            if self.width != 0 { tape.push(&data[..self.width]); }
            tape.range(SHA3, if copies > 0 { top } else { 36 }, stride);
            tape.range(SWAP, 36, 32);
            tape.range(POP, top, if copies > 0 { stride + 32 } else { stride });
            if copies > 0 {
                tape.range(DUP, 0, 32);
                tape.number(1);
                tape.op(SUB);
                tape.number(self.slots as u128);
                tape.op(MOD);
                tape.number(36);
                tape.op(MUL);
                tape.number(u128::from(table + 8));
                tape.op(ADD);
                tape.range(DUP, 36, 32);
                tape.range(DUP, top + 28, 4);
                tape.push(&32u32.to_be_bytes());
                tape.op(SWAP);
                tape.range(POP, top, 64);
            }
            for index in 1..copies {
                tape.range(DUP, 0, 32);
                tape.number(u128::from(2 * index - 1));
                tape.op(SUB);
                tape.number(0);
                tape.op(41);
                let skip = tape.branch();
                tape.range(DUP, table, table_size);
                tape.range(SWAP, table + index * table_size, table_size);
                tape.range(POP, top, table_size);
                tape.mark(skip);
            }
            tape.jump(head);
            tape.mark(done);
            match self.roots {
                Roots::Digest => tape.finish(32, 36),
                Roots::Live => tape.finish(table, table_size),
                Roots::All { reverse, .. } => {
                    let payload = 36 + copies * table_size;
                    tape.push(&payload.to_le_bytes());
                    if reverse {
                        for index in (0..copies).rev() {
                            tape.range(DUP, table + index * table_size, table_size);
                        }
                        tape.range(DUP, 32, 36);
                    } else {
                        tape.range(DUP, 32, payload);
                    }
                    tape.finish(top, payload + 4)
                }
            }
        }

        fn compare(self, seeds: &[u128]) {
            let code = compile(&self.source());
            let reference = self.reference();
            for &seed in seeds {
                let input = case(&format!("{self:?}"), seed, self.expected(seed), false, 0);
                compare(&input, &code, &reference, &[]);
            }
        }
    }

    #[test]
    fn runtime_digest_reference_tracks_empty_partial_and_overwritten_tables() {
        for roots in [
            Roots::Digest,
            Roots::Live,
            Roots::All { saved: 0, reverse: false },
            Roots::All { saved: 1, reverse: true },
            Roots::All { saved: 3, reverse: false },
            Roots::All { saved: 3, reverse: true },
        ] {
            for (steps, slots, width) in [(0, 3, 0), (2, 5, 31), (7, 3, 32), (11, 2, 33)] {
                let chain = Chain { steps, slots, width, roots };
                let code = compile(&chain.source());
                let hand = chain.reference();
                for seed in [0u128, 257, u64::MAX as u128] {
                    let input = case(&format!("{chain:?}"), seed, chain.expected(seed), false, 0);
                    assert_eq!(
                        behavior(&input, &code, &[]),
                        behavior(&input, &hand, &[]),
                        "{}", input.name
                    );
                }
            }
        }
    }

    #[test]
    fn digest_cost_does_not_depend_on_a_live_table() {
        for (steps, width) in [(1, 0), (8, 31), (17, 65)] {
            Chain { steps, slots: 3, width, roots: Roots::Digest }.compare(&[0, 12345]);
        }
    }

    #[test]
    fn live_table_keeps_only_the_last_digest_written_to_each_slot() {
        for (steps, slots, width) in [(2, 5, 1), (9, 3, 32), (17, 5, 33)] {
            Chain { steps, slots, width, roots: Roots::Live }.compare(&[13, 257]);
        }
    }

    #[test]
    fn output_order_and_history_count_preserve_the_rolling_cost_budget() {
        for saved in [0, 1, 3] {
            for reverse in [false, true] {
                Chain { steps: 13, slots: 3, width: 33, roots: Roots::All { saved, reverse } }
                    .compare(&[3, 511]);
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 16, max_shrink_iters: 12, failure_persistence: None, ..Default::default() })]

        #[test]
        fn generated_history_costs_follow_the_same_runtime_hashes(
            steps in 1usize..19, slots in 1usize..7, width in 0usize..68,
            saved in 0usize..4, reverse in any::<bool>(), seed in any::<u64>()
        ) {
            Chain { steps, slots, width, roots: Roots::All { saved, reverse } }.compare(&[seed.into()]);
        }
    }
}
