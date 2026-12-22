#[path = "common/ownership.rs"]
mod ownership;

use ownership::*;
use proptest::prelude::*;
use revm::primitives::{Address, U256, hex};
use sha3::{Digest, Keccak256};

const SERVICE: [u8; 20] = [0x89; 20];
const WIDTHS: [u8; 8] = [0, 31, 32, 33, 63, 64, 65, 1];

#[derive(Clone, Copy, Debug)]
struct Input {
    rounds: u8,
    take: u8,
    width: u8,
    drift: u8,
    split: u8,
    fault: u8,
    seed: u32,
}

impl Input {
    fn value(self) -> u128 {
        let mut value = u128::from(self.seed);
        for field in [self.fault, self.split, self.drift, self.width, self.take, self.rounds] {
            value = (value << 8) | u128::from(field);
        }
        value
    }
}

const DENSE: Input = Input {
    rounds: 10, take: 8, width: 33, drift: 0, split: 5, fault: 0, seed: 991,
};

#[derive(Clone, Copy, Debug)]
enum Filter {
    Window,
    Residue,
    Scrambled,
}

impl Filter {
    fn selected(self, input: Input, i: u8) -> bool {
        let seed = u64::from(input.seed);
        let i = u64::from(i);
        let take = u64::from(input.take);
        match self {
            Self::Window => (i + seed) % 8 < take,
            Self::Residue => i % 7 == take,
            Self::Scrambled => (i ^ seed) % 11 < take,
        }
    }

    fn wrap(self, body: &str) -> String {
        match self {
            Self::Window => format!("if(((i+seed)&7)<take){{{body}}}"),
            Self::Residue => format!("if(i%7!=take){{continue;}}{body}"),
            Self::Scrambled => format!("if(((i^seed)%11)>=take){{continue;}}{body}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Product {
    Rows,
    Stream,
    Digest,
    Lengths,
    Snapshot,
    History,
}

#[derive(Clone, Copy, Debug)]
enum Source {
    Local,
    Remote { skip_failures: bool },
}

#[derive(Clone, Copy, Debug)]
struct Builder {
    product: Product,
    filter: Filter,
    source: Source,
    seeded: bool,
}

const LOCAL: Builder = Builder {
    product: Product::Rows, filter: Filter::Window, source: Source::Local, seeded: false,
};

fn pool() -> Vec<u8> {
    (0..65).map(|i| (41 * i + 17) as u8).collect()
}

fn service(fail_at: u8) -> Vec<u8> {
    let mut code = vec![0x7f];
    code.extend(WIDTHS);
    code.extend([0; 24]);
    code.extend([0x5f, 0x54, 0x80, 0x60, 1, 0x01, 0x5f, 0x55, 0x60, 7, 0x16, 0x1a]);
    code.extend([0x5f, 0x35, 0x60, 255, 0x16, 0x60, fail_at, 0x14, 0x60, 0, 0x57]);
    let target = code.len() - 2;
    code.extend([0x80, 0x5f, 0x5f, 0x37, 0x5f, 0xf3]);
    code[target] = u8::try_from(code.len()).unwrap();
    code.extend([0x5b, 0x60, 0xe7, 0x5f, 0x53, 0x60, 1, 0x5f, 0xfd]);
    code
}

fn item(serial: u128, part: &[u8]) -> Vec<u8> {
    frame(&[frame(part), word(serial)].concat())
}

struct Model {
    input: Case,
    requests: Vec<(Address, Vec<u8>)>,
    successes: usize,
}

impl Builder {
    fn program(self, compact: bool) -> String {
        let init = if self.seeded {
            "Item[] rows=[Item(0xab,seed)];bytes data=0x7b;"
        } else {
            "Item[] rows=Item[]();bytes data=0x;"
        };
        let acquire = match self.source {
            Source::Local => String::from("bytes part=chunk;"),
            Source::Remote { skip_failures } => {
                let handle = if skip_failures { "continue;" } else { "revert concat(0xbd,part);" };
                format!("bytes request=concat(bytes((i<<248)|i),concat(bytes(seed+i),chunk));
                    (bool ok,bytes part)=call(0x{},0,request);if(!ok){{{handle}}}", hex::encode(SERVICE))
            }
        };
        let capture = match (self.product, compact) {
            (Product::Snapshot, true) => "if(i==split){rowCut=len(rows);cut=len(data);}",
            (Product::Snapshot, false) => "if(i==split){saved=rows;prefix=data;}",
            _ => "",
        };
        let append = match (self.product, compact) {
            (Product::Lengths, true) => "count=count+1;size=size+len(part);",
            (Product::Rows, _) => "push(rows,Item(part,seed+i));",
            (Product::Stream | Product::Digest, _) => "data=concat(data,part);",
            _ => "push(rows,Item(part,seed+i));data=concat(data,part);",
        };
        let retain = if self.product == Product::History {
            "if((i+seed)%(split+2)==1){push(versions,rows);push(streams,data);}"
        } else { "" };
        let action = self.filter.wrap(&format!("uint offset=0;if(i==fault){{offset=66;}}
            bytes chunk=slice(pool,offset,(width+drift*i)%66);{acquire}{append}{retain}"));
        let exit = match (self.product, compact) {
            (Product::Rows, _) => "halt rows;",
            (Product::Stream, _) => "halt data;",
            (Product::Digest, _) => "halt keccak(data);",
            (Product::Lengths, true) => "halt count*65536+size;",
            (Product::Lengths, false) => "halt len(rows)*65536+len(data);",
            (Product::Snapshot, false) => "halt Pair(data,saved,prefix,rows);",
            (Product::Snapshot, true) =>
                "halt Pair(data,slice(rows,0,rowCut),slice(data,0,cut),rows);",
            (Product::History, _) => "if(len(rows)>0){rows[0].serial=seed+1000;}
                halt Archive(streams,versions,rows,data);",
        };
        format!("struct Item {{bytes part;uint serial;}}
            struct Pair {{bytes data;Item[] saved;bytes prefix;Item[] rows;}}
            struct Archive {{bytes[] streams;Item[][] versions;Item[] rows;bytes data;}}
            uint n=callvalue()&255;uint take=(callvalue()>>8)&255;
            uint width=(callvalue()>>16)&255;uint drift=(callvalue()>>24)&255;
            uint split=(callvalue()>>32)&255;uint fault=(callvalue()>>40)&255;
            uint seed=callvalue()>>48;bytes pool=0x{};{init}
            Item[] saved=Item[]();bytes prefix=0x;Item[][] versions=Item[][]();bytes[] streams=bytes[]();
            uint count=len(rows);uint size=len(data);uint rowCut=0;uint cut=0;
            uint i=0;while{{if(i==n){{break;}}i=i+1;{capture}{action}}}{exit}", hex::encode(pool()))
    }

    fn model(self, input: Input, fail_at: u8) -> Model {
        let mut requests = vec![];
        let mut successes = 0;
        let mut rows = Vec::<(u128, Vec<u8>)>::new();
        let mut data = Vec::new();
        let seed = u128::from(input.seed);
        if self.seeded {
            rows.push((seed, vec![0xab]));
            data.push(0x7b);
        }
        let table = |rows: &[(u128, Vec<u8>)]| {
            sequence(&rows.iter().map(|(id, part)| item(*id, part)).collect::<Vec<_>>())
        };
        let mut saved = sequence(&[]);
        let mut prefix = frame(&[]);
        let mut streams = vec![];
        let mut versions = vec![];
        let pool = pool();
        let mut failure = None;
        for i in 1..=input.rounds {
            if i == input.split {
                saved = table(&rows);
                prefix = frame(&data);
            }
            if !self.filter.selected(input, i) { continue; }
            if i == input.fault {
                failure = Some(vec![]);
                break;
            }
            let width = (input.width as usize + input.drift as usize * i as usize) % 66;
            let mut part = pool[..width].to_vec();
            let id = seed + u128::from(i);
            if let Source::Remote { skip_failures } = self.source {
                let mut request = word(i.into());
                request[0] = i;
                request.extend(word(id));
                request.extend(&part);
                requests.push((Address::from(SERVICE), request.clone()));
                if i == fail_at {
                    if skip_failures { continue; }
                    failure = Some(frame(&[0xbd, 0xe7]));
                    break;
                }
                request.resize(usize::from(WIDTHS[successes % WIDTHS.len()]), 0);
                part = request;
                successes += 1;
            }
            data.extend(&part);
            rows.push((id, part));
            if self.product == Product::History && id % (u128::from(input.split) + 2) == 1 {
                streams.push(frame(&data));
                versions.push(table(&rows));
            }
        }
        let revert = failure.is_some();
        let output = failure.unwrap_or_else(|| match self.product {
            Product::Rows => table(&rows),
            Product::Stream => frame(&data),
            Product::Digest => frame(&Keccak256::digest(&data)),
            Product::Lengths => word(rows.len() as u128 * 65536 + data.len() as u128),
            Product::Snapshot => frame(&[frame(&data), saved, prefix, table(&rows)].concat()),
            Product::History => {
                if let Some(first) = rows.first_mut() { first.0 = seed + 1000; }
                frame(&[sequence(&streams), sequence(&versions), table(&rows), frame(&data)].concat())
            }
        });
        let label = format!("{self:?} {input:?} fail={fail_at}");
        let input = case(&label, input.value(), output, revert, requests.len());
        Model { input, requests, successes }
    }

    fn contracts(self, fail_at: u8) -> Vec<([u8; 20], Vec<u8>)> {
        match self.source {
            Source::Local => vec![],
            Source::Remote { .. } => vec![(SERVICE, service(fail_at))],
        }
    }

    fn verify(self, code: &[u8], input: Input, fail_at: u8) {
        let model = self.model(input, fail_at);
        let effects = behavior(&model.input, code, &self.contracts(fail_at));
        performance::engine::trace(&effects, fixture().env.executor, &model.requests);
        assert!(effects.logs.is_empty());
        if model.input.revert || model.successes == 0 {
            assert!(effects.storage.is_empty());
        } else {
            assert_eq!(effects.storage.len(), 1);
            assert_eq!(effects.storage[&(Address::from(SERVICE), U256::ZERO)], U256::from(model.successes));
        }
    }
}

#[test]
fn seeded_and_empty_collections_cross_capacity_and_chunk_boundaries() {
    for seeded in [false, true] {
        for product in [Product::Rows, Product::Stream, Product::Digest, Product::Lengths] {
            let builder = Builder { seeded, product, ..LOCAL };
            let code = compile(&builder.program(false));
            for (rounds, width) in [(0, 65), (1, 0), (2, 1), (3, 31), (4, 32), (5, 33),
                (7, 63), (8, 64), (9, 65), (15, 31), (16, 32), (17, 33)] {
                builder.verify(&code, Input { rounds, width, ..DENSE }, 0);
            }
        }
    }
}

#[test]
fn captures_before_filter_and_after_append_keep_their_own_contents() {
    for product in [Product::Snapshot, Product::History] {
        for filter in [Filter::Window, Filter::Residue, Filter::Scrambled] {
            let builder = Builder { product, filter, seeded: true, ..LOCAL };
            let code = compile(&builder.program(false));
            for (take, split) in [(0, 1), (1, 3), (4, 5), (8, 1), (8, 10), (8, 11)] {
                builder.verify(&code, Input { take, split, drift: 31, ..DENSE }, 0);
            }
        }
    }
}

#[test]
fn one_callee_changes_width_across_successive_selected_appends() {
    for product in [Product::Rows, Product::Stream, Product::Digest, Product::Lengths,
        Product::Snapshot, Product::History] {
        let builder = Builder { product, source: Source::Remote { skip_failures: false }, ..LOCAL };
        let code = compile(&builder.program(false));
        for (take, drift) in [(0, 0), (3, 7), (8, 19)] {
            builder.verify(&code, Input { take, drift, ..DENSE }, 0);
        }
    }
}

#[test]
fn skipping_a_failed_call_keeps_the_previous_prefix_and_rolls_back_just_that_call() {
    for product in [Product::Snapshot, Product::History, Product::Lengths] {
        for skip_failures in [true, false] {
            let builder = Builder { product, source: Source::Remote { skip_failures }, ..LOCAL };
            let code = compile(&builder.program(false));
            for fail in [1, 5, 10] {
                builder.verify(&code, DENSE, fail);
            }
        }
    }
}

#[test]
fn only_visited_rows_check_payload_bounds_and_submit_requests() {
    for product in [Product::Stream, Product::Lengths] {
        let builder = Builder { product, filter: Filter::Residue,
            source: Source::Remote { skip_failures: false }, ..LOCAL };
        let code = compile(&builder.program(false));
        for (rounds, take, fault, failed) in [(0, 1, 1, 1), (10, 7, 1, 1), (10, 1, 2, 3),
            (10, 1, 8, 8), (10, 1, 8, 1), (10, 1, 10, 8)] {
            builder.verify(&code, Input { rounds, take, fault, ..DENSE }, failed);
        }
    }
}

fn products() -> impl Strategy<Value = Product> {
    prop::sample::select(vec![Product::Rows, Product::Stream, Product::Digest,
        Product::Lengths, Product::Snapshot, Product::History])
}

fn filters() -> impl Strategy<Value = Filter> {
    prop::sample::select(vec![Filter::Window, Filter::Residue, Filter::Scrambled])
}

fn inputs() -> impl Strategy<Value = Input> {
    (0u8..=13, 0u8..=11, 0u8..=65, any::<u8>(), 0u8..=14, any::<u32>())
        .prop_map(|(rounds, take, width, drift, split, seed)| Input {
            rounds, take, width, drift, split, seed, fault: 0,
        })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 20, failure_persistence: None, ..Default::default() })]

    #[test]
    fn local_consumers_match_filtered_row_and_byte_models(
        input in inputs(), product in products(), filter in filters(), seeded in any::<bool>(),
    ) {
        let builder = Builder { product, filter, seeded, ..LOCAL };
        builder.verify(&compile(&builder.program(false)), input, 0);
    }

    #[test]
    fn selected_calls_preserve_order_and_the_first_failure(
        input in inputs(), product in products(), filter in filters(), seeded in any::<bool>(),
        skip_failures in any::<bool>(), fail_at in 0u8..=13, fault in 0u8..=13,
    ) {
        let builder = Builder { product, filter, seeded, source: Source::Remote { skip_failures } };
        builder.verify(&compile(&builder.program(false)), Input { fault, ..input }, fail_at);
    }
}

mod costs {
    use super::*;

    const DUP: u8 = 8;
    const SWAP: u8 = 9;
    const POP: u8 = 10;
    const VALUE: u8 = 22;
    const ADD: u8 = 30;
    const SUB: u8 = 31;
    const MUL: u8 = 32;
    const DIV: u8 = 33;
    const EQ: u8 = 40;
    const LT: u8 = 43;
    const AND: u8 = 46;
    const SHR: u8 = 50;
    const N: u32 = 0;
    const TAKE: u32 = 32;
    const SEED: u32 = 64;
    const INDEX: u32 = 96;
    const END: u32 = 128;
    const HEADER: u32 = 160;

    fn advance(t: &mut Tape, slot: u32, by: u128) {
        t.range(DUP, slot, 32);
        t.number(by);
        t.op(ADD);
        t.range(SWAP, slot, 32);
        t.range(DUP, END + 28, 4);
        t.push(&32u32.to_be_bytes());
        t.op(POP);
    }

    fn reference(product: Product) -> Vec<u8> {
        let mut t = Tape::default();
        let lengths = product == Product::Lengths;
        t.op(VALUE);
        t.number(255);
        t.op(AND);
        t.op(VALUE);
        t.number(8);
        t.op(SHR);
        t.number(255);
        t.op(AND);
        t.op(VALUE);
        t.number(16);
        t.op(SHR);
        t.number(0);
        t.number(u128::from(HEADER) + if lengths { 32 } else { 4 });
        t.push(&vec![0; if lengths { 32 } else { 4 }]);
        let head = t.0.len() as u32;
        t.range(DUP, INDEX, 32);
        t.range(DUP, N, 32);
        t.op(EQ);
        let done = t.branch();
        advance(&mut t, INDEX, 1);
        t.range(DUP, INDEX, 32);
        t.range(DUP, SEED, 32);
        t.op(ADD);
        t.number(7);
        t.op(AND);
        t.range(DUP, TAKE, 32);
        t.op(LT);
        let selected = t.branch();
        t.jump(head);
        t.mark(selected);
        if lengths {
            advance(&mut t, HEADER, 1);
        } else {
            t.range(DUP, INDEX, 32);
            t.range(DUP, SEED, 32);
            t.op(ADD);
            advance(&mut t, END, 32);
        }
        t.jump(head);
        t.mark(done);
        if lengths {
            t.range(DUP, HEADER, 32);
            t.number(65536 + 32);
            t.op(MUL);
            return t.finish(HEADER + 32, 32);
        }
        t.range(DUP, END, 32);
        t.number(u128::from(HEADER) + 4);
        t.op(SUB);
        if product == Product::Rows {
            t.number(32);
            t.op(DIV);
        }
        t.range(SWAP, INDEX, 32);
        for i in 0..4 { t.range(DUP, INDEX + 31 - i, 1); }
        t.range(SWAP, HEADER, 4);
        t.range(DUP, END, 32);
        t.number(HEADER.into());
        t.op(SUB);
        t.range(SWAP, N, 32);
        t.push(&HEADER.to_be_bytes());
        t.range(DUP, N + 28, 4);
        t.op(2);
        t.0
    }

    fn words(product: Product, n: u8, take: u8, seed: u32) -> Case {
        let value = u128::from(n) | (u128::from(take) << 8) | (u128::from(seed) << 16);
        let rows: Vec<_> = (1..=n).map(|i| u128::from(i) + u128::from(seed))
            .filter(|v| v % 8 < u128::from(take)).map(word).collect();
        let expected = match product {
            Product::Rows => sequence(&rows),
            Product::Stream => frame(&rows.concat()),
            Product::Lengths => word(rows.len() as u128 * (65536 + 32)),
            _ => unreachable!(),
        };
        case(&format!("filtered {product:?}"), value, expected, false, 0)
    }

    fn word_program(product: Product) -> String {
        let (append, exit) = match product {
            Product::Rows => ("push(rows,v);", "halt rows;"),
            Product::Stream => ("data=concat(data,bytes(v));", "halt data;"),
            Product::Lengths => ("push(rows,v);data=concat(data,bytes(v));",
                "halt len(rows)*65536+len(data);"),
            _ => unreachable!(),
        };
        format!("uint n=callvalue()&255;uint take=(callvalue()>>8)&255;uint seed=callvalue()>>16;
            uint[] rows=uint[]();bytes data=0x;uint i=0;
            while{{if(i>=n){{break;}}i=i+1;uint v=seed+i;
                if((v&7)>=take){{continue;}}{append}}}{exit}")
    }

    #[test]
    fn handwritten_and_language_builders_agree_at_filtered_capacity_edges() {
        for product in [Product::Rows, Product::Stream, Product::Lengths] {
            let hand = reference(product);
            let candidate = compile(&word_program(product));
            for (n, take) in [(0, 8), (9, 0), (15, 8), (16, 8), (17, 8), (31, 8),
                (32, 8), (33, 8), (63, 3), (64, 1), (65, 2)] {
                let input = words(product, n, take, 417);
                behavior(&input, &candidate, &[]);
                behavior(&input, &hand, &[]);
            }
        }
    }

    fn compare_words(product: Product, n: u8, take: u8, seed: u32) {
        let input = words(product, n, take, seed);
        compare(&input, &compile(&word_program(product)), &reference(product), &[]);
    }

    #[test]
    fn selected_words_track_a_runtime_handwritten_array_builder() {
        for take in [8, 3, 0] { compare_words(Product::Rows, 33, take, 915); }
    }

    #[test]
    fn selected_stream_tracks_a_runtime_handwritten_byte_builder() {
        for take in [8, 3, 0] { compare_words(Product::Stream, 33, take, 915); }
    }

    #[test]
    fn length_only_consumers_track_a_runtime_handwritten_counter() {
        for take in [8, 3, 0] { compare_words(Product::Lengths, 33, take, 915); }
    }

    #[test]
    fn measuring_reply_lengths_retains_all_calls_without_building_the_output() {
        for skip_failures in [false, true] {
            let builder = Builder { product: Product::Lengths, source: Source::Remote { skip_failures }, ..LOCAL };
            let candidate = compile(&builder.program(false));
            let direct = compile(&builder.program(true));
            for (take, failure) in [(8, 0), (5, 4), (0, 2)] {
                let input = Input { take, rounds: 16, drift: 27, ..DENSE };
                let model = builder.model(input, failure);
                compare(&model.input, &candidate, &direct, &builder.contracts(failure));
            }
        }
    }

    #[test]
    fn retaining_one_version_tracks_two_logical_prefixes() {
        let builder = Builder { product: Product::Snapshot, seeded: true, ..LOCAL };
        for (split, take) in [(1, 8), (7, 3), (11, 8), (13, 0)] {
            let input = Input { rounds: 12, split, take, drift: 11, ..DENSE };
            let model = builder.model(input, 0);
            budget(&model.input.name, &builder.program(false), &builder.program(true),
                input.value(), model.input.expected);
        }
    }

    fn growth(builder: Builder) {
        let code = compile(&builder.program(false));
        let [small, medium, large] = [8, 16, 32].map(|rounds| {
            let split = if builder.product == Product::History { rounds / 4 - 2 } else { rounds / 2 };
            let input = Input { rounds, width: 65, split, seed: 0, ..DENSE };
            let model = builder.model(input, 0);
            cost(&model.input, &code, &[])
        });
        for (metric, a, b, c, slack) in [
            ("peak", small.peak, medium.peak, large.peak, 4096),
            ("DUP", small.copied, medium.copied, large.copied, 1024),
            ("MCOPY", small.mcopy, medium.mcopy, large.mcopy, 1024),
        ] {
            let first = b.saturating_sub(a);
            let next = c.saturating_sub(b);
            assert!(2 * next <= 5 * first + 2 * slack,
                "{builder:?} {metric} grew faster than amortized doubling: {small:?} {medium:?} {large:?}");
        }
    }

    #[test]
    fn dynamic_row_storage_and_copying_scale_with_live_data() {
        growth(LOCAL);
    }

    #[test]
    fn stream_storage_and_copying_scale_with_emitted_bytes() {
        growth(Builder { product: Product::Stream, ..LOCAL });
    }

    #[test]
    fn captured_storage_and_copying_scale_with_both_versions() {
        growth(Builder { product: Product::Snapshot, ..LOCAL });
    }

    #[test]
    fn four_retained_versions_scale_with_their_combined_payload() {
        growth(Builder { product: Product::History, ..LOCAL });
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 12, failure_persistence: None, ..Default::default() })]

        #[test]
        fn runtime_predicate_density_and_output_form_track_the_same_handwritten_work(
            n in 15u8..=48, take in 0u8..=8, seed in any::<u32>(),
            product in prop::sample::select(vec![Product::Rows, Product::Stream, Product::Lengths]),
        ) {
            compare_words(product, n, take, seed);
        }
    }
}
