use super::*;

const RESPONDER: [u8; 20] = [0x73; 20];
const IDENTITY: &str = "0x0000000000000000000000000000000000000004";
const RETURN: u8 = 2;
const REVERT: u8 = 3;
const CALL: u8 = 5;
const DUP: u8 = 8;
const SWAP: u8 = 9;
const POP: u8 = 10;
const VALUE: u8 = 22;
const SHA3: u8 = 29;
const ADD: u8 = 30;
const SUB: u8 = 31;
const MUL: u8 = 32;
const MOD: u8 = 35;
const EQ: u8 = 40;
const LT: u8 = 43;
const AND: u8 = 46;
const SHR: u8 = 50;

fn pool() -> Vec<u8> {
    (0..256).map(|i| (i * 73 + 19) as u8).collect()
}

fn literal(bytes: &[u8]) -> String {
    assert_ne!(bytes.len(), 20);
    format!("0x{}", hex::encode(bytes))
}

fn request() -> String {
    format!("(bool ok,bytes response)=call(0x{},0,0xab);if(!ok){{revert response;}}",
        hex::encode(RESPONDER))
}

#[derive(Clone, Copy, Debug)]
enum Output {
    Return,
    Revert,
    Hash,
    Echo,
    Saved,
    Snapshot,
}

impl Output {
    fn consumer(self, expr: &str) -> String {
        match self {
            Self::Return => format!("halt {expr};"),
            Self::Revert => format!("revert {expr};"),
            Self::Hash => format!("halt uint(keccak({expr}));"),
            Self::Echo => format!("(bool sent,bytes received)=call({IDENTITY},0,{expr});
                if(!sent){{revert received;}}halt received;"),
            Self::Saved => format!("bytes saved={expr};if(len(saved)==0){{revert;}}halt saved;"),
            Self::Snapshot => format!("bytes saved={expr};
                if(n>0){{rows[n-1].part0=0xfdfc;}}halt concat(saved,{expr});"),
        }
    }
}

#[derive(Clone, Copy)]
enum Field {
    Number(usize),
    Span(usize, usize),
    Nested(usize, usize, usize),
}

impl Field {
    fn token(self, data: &[u8]) -> Token {
        let read = |start: usize, len: usize| Token::Bytes(data[start..start+len].to_vec());
        match self {
            Self::Number(value) => num(value as u128),
            Self::Span(start, len) => read(start, len),
            Self::Nested(id, start, len) => Token::Tuple(vec![num(id as u128), read(start, len)]),
        }
    }
}

type Rows = Vec<Vec<Field>>;

fn wire(data: &[u8], rows: &Rows) -> Vec<u8> {
    encode(&[Token::Array(rows.iter().map(|fields| {
        Token::Tuple(fields.iter().map(|field| field.token(data)).collect())
    }).collect())])
}

#[derive(Clone, Copy)]
enum InputSource {
    Literal,
    BankReply,
    WidthReply(usize),
}

#[derive(Clone, Copy)]
enum Layout<'a> {
    Packing(Packing),
    Consecutive { stride: usize, extra: bool },
    Ragged { starts: &'a [usize], widths: &'a [usize], step: usize, reordered: bool },
}

const COUNT: u32 = 0;
const LEFT: u32 = 32;
const RIGHT: u32 = 64;
const TOP: u32 = 96;
const BANK_END: u32 = 128;
const OUTPUT: u32 = 160;
const BODY: u32 = 192;
const TABLE: u32 = 224;
const NEXT: u32 = 256;
const INDEX: u32 = 288;
const ROW: u32 = 320;
const START: u32 = 352;
const LENGTH: u32 = 384;
const PADDING: u32 = 416;
const TEMP: u32 = 448;
const EDIT: u32 = 480;
const ZERO: u32 = 512;
const DATA: u32 = 544;

fn load(t: &mut Tape, slot: u32) {
    t.range(DUP, slot, 32);
}

fn low(t: &mut Tape, slot: u32) {
    t.range(DUP, slot + 28, 4);
}

fn discard(t: &mut Tape, size: u32) {
    low(t, TOP);
    t.push(&size.to_be_bytes());
    t.op(POP);
}

fn store(t: &mut Tape, slot: u32) {
    t.range(SWAP, slot, 32);
    discard(t, 32);
}

fn increment(t: &mut Tape, slot: u32, n: u32) {
    load(t, slot);
    t.number(n.into());
    t.op(ADD);
    store(t, slot);
}

fn exit_bytes(t: &mut Tape, op: u8) {
    for i in 0..4 { t.range(DUP, LENGTH + 31 - i, 1); }
    low(t, OUTPUT);
    t.push(&4u32.to_be_bytes());
    t.op(SWAP);
    load(t, LENGTH);
    t.number(4);
    t.op(ADD);
    t.range(SWAP, TEMP, 32);
    low(t, OUTPUT);
    low(t, TEMP);
    t.op(op);
}

fn query(t: &mut Tape, base: u32, width: bool) {
    t.push(&[0, 0, 0, 0, 0xab]);
    t.push(&RESPONDER);
    t.number(0);
    t.push(&1u32.to_be_bytes());
    t.op(CALL);
    let ok = t.branch();
    t.range(SWAP, LENGTH + 28, 4);
    t.number(base.into());
    t.range(SWAP, OUTPUT, 32);
    exit_bytes(t, REVERT);
    t.mark(ok);
    t.range(SWAP, LENGTH + 28, 4);
    if width {
        t.expect(LENGTH, 32);
        t.range(POP, base + 36, 4);
        t.range(SWAP, LEFT, 32);
        t.range(POP, base, 36);
    } else {
        load(t, LENGTH);
        t.number((base + 4).into());
        t.op(ADD);
        t.range(SWAP, BANK_END, 32);
        load(t, BANK_END);
        t.range(SWAP, TOP, 32);
        discard(t, 68);
    }
}

fn setup(t: &mut Tape, layout: Layout<'_>, bank: Option<&[u8]>, snapshot: bool) -> u32 {
    let mut data = vec![0; (DATA - OUTPUT) as usize];
    if snapshot { data.extend([0xfd, 0xfc]); }
    if let Layout::Ragged { starts, widths, .. } = layout {
        for (&start, &width) in starts.iter().zip(widths) {
            data.extend((start as u32).to_be_bytes());
            data.extend((width as u32).to_be_bytes());
        }
    }
    let base = OUTPUT + data.len() as u32;
    if let Some(bytes) = bank { data.extend(bytes); }
    let end = OUTPUT + data.len() as u32;
    t.op(VALUE);
    t.number(256);
    t.op(MOD);
    if matches!(layout, Layout::Ragged { .. } | Layout::Packing(Packing { external_width: true, .. })) {
        t.number(0);
    } else {
        t.op(VALUE);
        t.number(8);
        t.op(SHR);
        t.number(256);
        t.op(MOD);
    }
    t.op(VALUE);
    t.number(if matches!(layout, Layout::Ragged { .. }) { 8 } else { 16 });
    t.op(SHR);
    if matches!(layout, Layout::Packing(_)) {
        t.number(256);
        t.op(MOD);
    }
    t.number(end.into());
    t.number(end.into());
    t.push(&data);
    if bank.is_none() {
        query(t, base, false);
    } else if matches!(layout, Layout::Packing(Packing { external_width: true, .. })) {
        query(t, end, true);
    }
    base + if bank.is_none() { 4 } else { 0 }
}

fn reserve_offsets(t: &mut Tape) {
    t.number(32);
    load(t, COUNT);
    increment(t, TOP, 64);
    load(t, TOP);
    store(t, TABLE);
    load(t, TOP);
    store(t, NEXT);
    load(t, COUNT);
    t.number(32);
    t.op(MUL);
    store(t, TEMP);
    load(t, TEMP);
    load(t, TOP);
    t.op(LT);
    let bulk = t.branch();
    load(t, COUNT);
    store(t, INDEX);
    let repeat = t.0.len() as u32;
    load(t, INDEX);
    t.number(1);
    t.op(SUB);
    t.range(SWAP, INDEX, 32);
    load(t, INDEX);
    t.number(0);
    t.op(EQ);
    let ready = t.branch();
    t.jump(repeat);
    t.mark(bulk);
    t.push(&0u32.to_be_bytes());
    low(t, TEMP);
    t.op(DUP);
    t.mark(ready);
    load(t, TOP);
    load(t, TEMP);
    t.op(ADD);
    store(t, TOP);
}

fn write_offset(t: &mut Tape, base: u32, field: Option<usize>) {
    if let Some(index) = field {
        load(t, base);
        t.number((32 * index) as u128);
        t.op(ADD);
        store(t, TEMP);
    }
    load(t, TOP);
    load(t, base);
    t.op(SUB);
    low(t, if field.is_some() { TEMP } else { NEXT });
    t.push(&32u32.to_be_bytes());
    t.op(SWAP);
    discard(t, 32);
}

fn span(t: &mut Tape, limit: Option<u32>) {
    if let Some(end) = limit {
        load(t, LENGTH);
        t.number((end + 1).into());
        load(t, START);
        t.op(SUB);
        t.op(LT);
    } else {
        load(t, START);
        load(t, LENGTH);
        t.op(ADD);
        load(t, BANK_END);
        t.number(1);
        t.op(ADD);
        t.op(LT);
    }
    t.check();
    t.number(0);
    load(t, LENGTH);
    t.op(SUB);
    t.number(31);
    t.op(AND);
    store(t, PADDING);
    load(t, LENGTH);
    low(t, START);
    low(t, LENGTH);
    t.op(DUP);
    t.push(&ZERO.to_be_bytes());
    low(t, PADDING);
    t.op(DUP);
    load(t, TOP);
    t.number(32);
    t.op(ADD);
    t.range(DUP, LENGTH, 64);
    t.op(ADD);
    t.op(ADD);
    store(t, TOP);
}

fn packed_row(t: &mut Tape, base: u32, plan: Packing, snapshot: bool) {
    increment(t, INDEX, 1);
    if plan.tails > 1 {
        load(t, TOP);
        store(t, ROW);
    }
    let width = 32 * (1 + plan.tails as u32);
    for i in 0..=plan.tails {
        if i == plan.id {
            load(t, INDEX);
        } else {
            t.number(if i == usize::from(plan.id == 0) { width.into() } else { 0 });
        }
    }
    increment(t, TOP, width);
    for j in 0..plan.tails {
        let source = base + if plan.separate && j % 2 == 1 { 256 } else { 0 };
        if j != 0 {
            write_offset(t, ROW, Some(j + usize::from(j >= plan.id)));
        }
        match j {
            0 => {
                t.number(source.into());
                load(t, INDEX);
                t.op(ADD);
                load(t, LEFT);
            }
            1 => {
                t.number((source + 7).into());
                load(t, RIGHT);
                load(t, INDEX);
                t.op(ADD);
            }
            2 | 3 => {
                if j == 3 {
                    t.number((source + 1).into());
                    load(t, INDEX);
                    t.op(ADD);
                } else {
                    t.number(source.into());
                }
                load(t, if j == 2 { LEFT } else { RIGHT });
                load(t, INDEX);
                t.op(ADD);
                t.number(if j == 2 { 67 } else { 33 });
                t.op(MOD);
            }
            _ => unreachable!(),
        }
        t.range(SWAP, START, 64);
        discard(t, 64);
        if j == 0 && snapshot {
            load(t, EDIT);
            t.number(0);
            t.op(EQ);
            let original = t.branch();
            load(t, INDEX);
            load(t, COUNT);
            t.op(LT);
            let earlier = t.branch();
            t.number(DATA.into());
            t.number(2);
            t.range(SWAP, START, 64);
            discard(t, 64);
            t.mark(earlier);
            t.mark(original);
        }
        if plan.nested && j + 1 == plan.tails {
            load(t, INDEX);
            t.number(13);
            t.op(ADD);
            t.number(64);
            increment(t, TOP, 64);
        }
        span(t, Some(source + 256));
    }
}

fn sequence_row(t: &mut Tape, base: u32, stride: usize, extra: bool) {
    load(t, RIGHT);
    load(t, INDEX);
    if stride != 1 {
        t.number(stride as u128);
        t.op(MUL);
    }
    t.op(ADD);
    t.number(base.into());
    t.op(ADD);
    load(t, LEFT);
    t.range(SWAP, START, 64);
    discard(t, 64);
    if extra {
        load(t, INDEX);
        t.number(17);
        t.op(MUL);
        t.number(3);
        t.op(ADD);
        t.number(96);
        load(t, INDEX);
    } else {
        load(t, RIGHT);
        load(t, INDEX);
        t.op(ADD);
        t.number(64);
    }
    increment(t, TOP, if extra { 96 } else { 64 });
    span(t, None);
}

fn indexed_row(t: &mut Tape, base: u32, count: usize, step: usize, reordered: bool) {
    load(t, RIGHT);
    load(t, INDEX);
    if step != 1 {
        t.number(step as u128);
        t.op(MUL);
    }
    t.op(ADD);
    t.number(count as u128);
    t.op(MOD);
    t.number(8);
    t.op(MUL);
    t.number(DATA.into());
    t.op(ADD);
    store(t, TEMP);
    low(t, TEMP);
    t.push(&8u32.to_be_bytes());
    t.op(DUP);
    t.range(SWAP, TEMP + 24, 8);
    discard(t, 8);
    t.push(&[0; 28]);
    t.range(DUP, TEMP + 24, 4);
    t.number(base.into());
    t.op(ADD);
    t.push(&[0; 28]);
    low(t, TEMP);
    t.range(SWAP, START, 64);
    discard(t, 64);
    if reordered { t.number(64); }
    load(t, RIGHT);
    load(t, INDEX);
    t.op(ADD);
    if !reordered { t.number(64); }
    increment(t, TOP, 64);
    span(t, None);
}

fn reference(layout: Layout<'_>, bank: Option<&[u8]>, output: Output) -> Vec<u8> {
    let mut t = Tape::default();
    let snapshot = matches!(output, Output::Snapshot);
    let base = setup(&mut t, layout, bank, snapshot);
    load(&mut t, TOP);
    store(&mut t, OUTPUT);
    t.push(&[0; 4]);
    increment(&mut t, TOP, 4);
    load(&mut t, TOP);
    store(&mut t, BODY);
    let encode = t.0.len() as u32;
    reserve_offsets(&mut t);
    let head = t.0.len() as u32;
    load(&mut t, INDEX);
    load(&mut t, COUNT);
    t.op(EQ);
    let end = t.branch();
    write_offset(&mut t, TABLE, None);
    increment(&mut t, NEXT, 32);
    match layout {
        Layout::Packing(plan) => packed_row(&mut t, base, plan, snapshot),
        Layout::Consecutive { stride, extra } => sequence_row(&mut t, base, stride, extra),
        Layout::Ragged { starts, step, reordered, .. } => {
            indexed_row(&mut t, base, starts.len(), step, reordered);
        }
    }
    if !matches!(layout, Layout::Packing(_)) { increment(&mut t, INDEX, 1); }
    t.jump(head);
    t.mark(end);
    if snapshot {
        load(&mut t, EDIT);
        t.number(1);
        t.op(EQ);
        let done = t.branch();
        t.number(1);
        store(&mut t, EDIT);
        t.number(0);
        store(&mut t, INDEX);
        t.jump(encode);
        t.mark(done);
    }
    load(&mut t, TOP);
    load(&mut t, BODY);
    t.op(SUB);
    store(&mut t, LENGTH);
    match output {
        Output::Hash => {
            low(&mut t, BODY);
            low(&mut t, LENGTH);
            t.op(SHA3);
            low(&mut t, TOP);
            t.push(&32u32.to_be_bytes());
            t.op(RETURN);
        }
        Output::Revert => exit_bytes(&mut t, REVERT),
        Output::Echo => {
            let mut target = [0; 52];
            target[19] = 4;
            t.push(&target);
            low(&mut t, LENGTH);
            t.op(CALL);
            let ok = t.branch();
            t.range(SWAP, LENGTH + 28, 4);
            exit_bytes(&mut t, REVERT);
            t.mark(ok);
            t.range(SWAP, LENGTH + 28, 4);
            exit_bytes(&mut t, RETURN);
        }
        Output::Saved => {
            t.number(0);
            load(&mut t, LENGTH);
            t.op(LT);
            t.check();
            exit_bytes(&mut t, RETURN);
        }
        Output::Return | Output::Snapshot => exit_bytes(&mut t, RETURN),
    }
    t.0
}

struct Batch {
    family: &'static str,
    name: String,
    source: String,
    control: String,
    value: u128,
    output: Output,
    input: InputSource,
}

impl Batch {
    fn case(self, data: &[u8], rows: Option<Rows>, layout: Layout<'_>) -> Variant {
        let Self { family, name, source, control, value, output, input } = self;
        let mut trace = Vec::new();
        if !matches!(input, InputSource::Literal) { trace.push((RESPONDER, 0, vec![0xab])); }
        let create = |expected| {
            let variant = Variant::new(family, name, source, control, value, expected);
            match input {
                InputSource::Literal => variant,
                InputSource::BankReply => variant.reply(RESPONDER, data.to_vec(), true),
                InputSource::WidthReply(width) => variant.reply(RESPONDER, word(width as u128), true),
            }
        };
        let literal = (!matches!(input, InputSource::BankReply)).then_some(data);
        let code = reference(layout, literal, output);
        let Some(mut rows) = rows else {
            return create(vec![]).trace(trace).reverting().hand(code);
        };
        let raw = wire(data, &rows);
        if matches!(output, Output::Echo) {
            let mut address = [0; 20];
            address[19] = 4;
            trace.push((address, 0, raw.clone()));
        }
        let expected = match output {
            Output::Hash => Keccak256::digest(&raw).to_vec(),
            Output::Snapshot => {
                if let Some(last) = rows.last_mut() {
                    let first = last.iter_mut().find(|field| matches!(field, Field::Span(..))).unwrap();
                    *first = Field::Span(data.len(), 2);
                }
                let after = wire(&[data, &[0xfd, 0xfc]].concat(), &rows);
                frame(&[raw, after].concat())
            }
            _ => frame(&raw),
        };
        let mut case = create(expected).trace(trace);
        if matches!(output, Output::Revert) { case = case.reverting(); }
        case.hand(code)
    }
}

#[derive(Clone, Copy)]
struct Packing {
    tails: usize,
    id: usize,
    nested: bool,
    separate: bool,
    external_width: bool,
}

impl Packing {
    fn case(self, n: usize, a: usize, b: usize, output: Output) -> Variant {
        let Self { tails, id, nested, separate, external_width } = self;
        assert!((1..=4).contains(&tails) && id <= tails && (!nested || tails >= 2));
        let mut data = pool();
        let other = if separate {
            let second: Vec<_> = data.iter().rev().copied().collect();
            data.extend(&second);
            format!("bytes secondary={};", literal(&second))
        } else { String::new() };
        let secondary = if separate { "secondary" } else { "primary" };
        let mut types = Vec::new();
        let mut fields = Vec::new();
        let mut values = Vec::new();
        for j in 0..tails {
            let source = if j % 2 == 0 { "primary" } else { secondary };
            let (start, len) = [("k", "a"), ("7", "b+k"), ("0", "(a+k)%67"),
                ("k+1", "(b+k)%33")][j];
            let span = format!("slice({source},{start},{len})");
            if nested && j == tails - 1 {
                fields.push(format!("Detail part{j};"));
                types.push("(uint256,bytes)");
                values.push(format!("Detail(k+13,{span})"));
            } else {
                fields.push(format!("bytes part{j};"));
                types.push("bytes");
                values.push(span);
            }
        }
        fields.insert(id, "uint id;".to_string());
        types.insert(id, "uint8");
        values.insert(id, "k & 255".to_string());
        let schema = format!("struct Detail {{uint code;bytes payload;}}struct Item {{{}}}", fields.join(""));
        let encoding = format!("(({})[]).encode(rows)", types.join(","));
        let definition = if external_width {
            format!("{}uint a=uint(response);", request())
        } else {
            "uint a=(callvalue()>>8)&255;".into()
        };
        let init = format!("bytes primary={};{other}uint n=callvalue()&255;{definition}
            uint b=(callvalue()>>16)&255;Item[] rows=Item[]();uint i=0;", literal(&data[..256]));
        let write = format!("push(rows,Item({}));", values.join(","));
        let consume = output.consumer(&encoding);
        let control = format!("{schema}{init}while{{if(i==n){{break;}}i=i+1;uint k=i;{write}}}{consume}");
        let source = format!("{schema}fn serialize(Item[] rows)->bytes{{return {encoding};}}
            {init}while{{if(i>=n){{break;}}uint k=i+1;{write}i=k;}}{}",
            output.consumer("serialize(rows)"));
        let rows: Option<Rows> = (1..=n).map(|k| {
            let ranges = [(k,a), (7,b+k), (0,(a+k)%67), (k+1,(b+k)%33)];
            let mut row = Vec::new();
            for (j, &(start, len)) in ranges.iter().take(tails).enumerate() {
                if start + len > 256 { return None; }
                let offset = start + if j % 2 == 1 && separate { 256 } else { 0 };
                row.push(if nested && j == tails - 1 {
                    Field::Nested(k + 13, offset, len)
                } else {
                    Field::Span(offset, len)
                });
            }
            row.insert(id, Field::Number(k));
            Some(row)
        }).collect();
        let width = if external_width { 0 } else { a };
        Batch {
            family: "packing",
            name: format!("tails{tails}/id{id}/nested{nested}/separate{separate}/remote{external_width}/{output:?}/{n}/{a}/{b}"),
            source, control, value: (n | width << 8 | b << 16) as u128, output,
            input: if external_width { InputSource::WidthReply(a) } else { InputSource::Literal },
        }.case(&data, rows, Layout::Packing(self))
    }
}

fn consecutive(n: usize, width: usize, seed: usize, stride: usize, extra: bool, rotate: bool) -> Variant {
    let data = pool();
    let schema = if extra {
        "struct Entry {uint id;bytes body;uint sequence;}"
    } else {
        "struct Entry {uint id;bytes body;}"
    };
    let setup = format!("{schema}bytes bank={};uint n=callvalue()&255;
        uint width=(callvalue()>>8)&255;uint seed=callvalue()>>16;Entry[] rows=Entry[]();", literal(&data));
    let position = if stride == 1 { "seed+i".to_string() } else { format!("seed+i*{stride}") };
    let id = if extra { "i*17+3" } else { "seed+i" };
    let suffix = if extra { ",i" } else { "" };
    let insert = format!("push(rows,Entry({id},slice(bank,{position},width){suffix}));");
    let exit = "halt (Entry[]).encode(rows);";
    let control = format!("{setup}uint i=0;while{{if(i==n){{break;}}{insert}i=i+1;}}{exit}");
    let source = if rotate {
        format!("{setup}uint j=0;while{{if(j>=n){{break;}}j=j+1;uint i=j-1;{insert}}}{exit}")
    } else {
        format!("{setup}uint i=0;uint pos=seed;while{{if(i==n){{break;}}
            bytes chunk=slice(bank,pos,width);push(rows,Entry({id},chunk{suffix}));pos=pos+{stride};i=i+1;}}{exit}")
    };
    let rows: Option<Rows> = (0..n).map(|i| {
        let start = seed + stride * i;
        data.get(start..start+width)?;
        let key = if extra { i*17+3 } else { seed+i };
        let mut row = vec![Field::Number(key), Field::Span(start,width)];
        if extra { row.push(Field::Number(i)); }
        Some(row)
    }).collect();
    Batch {
        family: "consecutive",
        name: format!("step{stride}/extra{extra}/rotate{rotate}/{n}/{width}/{seed}"),
        source, control, value: (n | width << 8 | seed << 16) as u128, output: Output::Return, input: InputSource::Literal,
    }.case(&data, rows, Layout::Consecutive { stride, extra })
}

fn ragged(size: usize, n: usize, salt: usize, step: usize, reordered: bool, remote: bool,
          truncate: bool, hash: bool) -> Variant {
    let widths: Vec<usize> = [1, 0, 33, 32, 31, 65, 17, 64].into_iter().cycle().take(size).collect();
    let mut data = Vec::new();
    let mut starts = Vec::new();
    for (i, &width) in widths.iter().enumerate() {
        starts.push(data.len());
        data.extend((0..width).map(|j| (i*67+j*11) as u8));
    }
    if truncate { data.pop(); }
    let schema = if reordered { "struct Row {bytes body;uint id;}" } else { "struct Row {uint id;bytes body;}" };
    let input = if remote {
        format!("{}bytes bank=response;", request())
    } else { format!("bytes bank={};", literal(&data)) };
    let init = format!("{input}uint[] starts={starts:?};uint[] widths={widths:?};
        uint n=callvalue()&255;uint salt=callvalue()>>8;Row[] rows=Row[]();uint i=0;");
    let span = "slice(bank,starts[k],widths[k])";
    let args = if reordered { format!("{span},salt+i") } else { format!("salt+i,{span}") };
    let pos = if step == 1 { "i+salt".to_string() } else { format!("i*{step}+salt") };
    let output = if hash { Output::Hash } else { Output::Return };
    let end = output.consumer("(Row[]).encode(rows)");
    let control = format!("{schema}{init}while{{if(i==n){{break;}}uint k=({pos})%len(widths);
        push(rows,Row({args}));i=i+1;}}{end}");
    let source = format!("{schema}fn choose(uint offset,uint row,uint count)->uint{{
        return (offset+row*{step})%count;}}{init}while{{if(i>=n){{break;}}
        uint k=choose(salt,i,len(starts));Row next=Row({args});push(rows,next);i=i+1;}}{end}");
    let rows: Option<Rows> = (0..n).map(|i| {
        let k = (salt + i*step) % size;
        data.get(starts[k]..starts[k]+widths[k])?;
        let mut row = vec![Field::Number(salt+i), Field::Span(starts[k], widths[k])];
        if reordered { row.reverse(); }
        Some(row)
    }).collect();
    Batch {
        family: "ragged",
        name: format!("table{size}/step{step}/reordered{reordered}/remote{remote}/short{truncate}/{output:?}/{n}/{salt}"),
        source, control, value: (n | salt << 8) as u128, output,
        input: if remote { InputSource::BankReply } else { InputSource::Literal },
    }.case(&data, rows, Layout::Ragged { starts: &starts, widths: &widths, step, reordered })
}

#[derive(Clone, Copy, Debug)]
enum Switch {
    Shifted,
    EarlyExit,
    Sparse,
    Helper,
}

#[path = "staged_reference.rs"]
mod staged_reference;

fn measurements(form: Switch, n: usize, width: usize, start: usize, trim: usize) -> Vec<Variant> {
    let data = pool();
    let mut native = (n as u32).to_le_bytes().to_vec();
    let rows: Option<Rows> = (1..=n).map(|k| {
        let len = width - (trim * k) % (width + 1);
        let bytes = data.get(start..start+len)?;
        native.extend(frame(&[word(7 + k as u128), frame(bytes)].concat()));
        Some(vec![Field::Number(7+k), Field::Span(start,len)])
    }).collect();
    let payload = rows.as_ref().map(|items| wire(&data, items));
    let fallback = payload.clone().unwrap_or_else(|| vec![0x7e, 0x01]);
    let raw = literal(&fallback);
    let schema = "struct Item {uint id;bytes memo;}";
    let build = format!("uint n=callvalue()&255;uint width=(callvalue()>>8)&255;
        uint start=(callvalue()>>16)&255;uint trim=(callvalue()>>24)&255;
        uint seed=(callvalue()>>32)&255;bytes bank={};
        Item[] rows=Item[]();uint i=0;while{{if(i==n){{break;}}i=i+1;
        uint cut=(trim*i)%(width+1);uint amount=seed+i;
        push(rows,Item(amount,slice(bank,start,width-cut)));}}", literal(&data));
    let encoded = "(Item[]).encode(rows)";
    let (tags, source) = match form {
        Switch::Shifted => ([0, 1, 2, 3], format!("{schema}uint path=callvalue()>>48;
            if(path!=0){{{build}if(path==2){{halt {encoded};}}if(path==3){{halt rows;}}}}
            halt {raw};")),
        Switch::EarlyExit => ([0, 1, 2, 3], format!("{schema}uint path=callvalue()>>48;
            if(path==0){{halt {raw};}}{build}if(path==3){{halt rows;}}
            if(path==2){{halt {encoded};}}halt {raw};")),
        Switch::Sparse => ([0, 7, 21, 9], format!("{schema}uint mode=(callvalue()/281474976710656)&255;
            if(mode!=0){{{build}if(mode==9){{halt rows;}}if(mode==21){{halt {encoded};}}}}
            halt {raw};")),
        Switch::Helper => {
            let (first, last) = fallback.split_at(fallback.len()/2);
            ([0, 11, 17, 23], format!("{schema}fn encodeAll(Item[] xs)->bytes{{return (Item[]).encode(xs);}}
                fn choose(uint x)->uint{{return x>>48;}}uint mode=choose(callvalue());
                if(mode>0){{{build}if(mode==17){{halt encodeAll(rows);}}if(mode==23){{halt rows;}}}}
                halt concat({},{});", literal(first), literal(last)))
        }
    };
    let group = format!("{form:?}/{n}/{width}/{start}/{trim}");
    let value = (n | width<<8 | start<<16 | trim<<24) as u128 | (7u128 << 32);
    let combined = staged_reference::program(form, &data, &fallback);
    let mut cases = Vec::new();
    for (tag, stage) in tags.into_iter().zip(["literal", "construct", "finalize", "native"]) {
        let value = value | ((tag as u128) << 48);
        let control = match stage {
            "literal" => format!("halt {raw};"),
            "construct" => format!("{schema}{build}halt {raw};"),
            "finalize" => format!("{schema}{build}halt {encoded};"),
            "native" => format!("{schema}{build}halt rows;"),
            _ => unreachable!(),
        };
        let failed = stage != "literal" && rows.is_none();
        let expected = match stage {
            _ if failed => vec![],
            "native" => native.clone(),
            "finalize" => frame(payload.as_ref().unwrap()),
            _ => frame(&fallback),
        };
        let mut variant = Variant::new("staged", format!("{group}/{stage}"), source.clone(), control, value, expected);
        if stage != "native" { variant = variant.stage(group.clone(), stage); }
        if failed { variant = variant.reverting(); }
        variant.control_hand = Some(staged_reference::standalone(stage, &data, &fallback));
        cases.push(variant.hand(combined.clone()));
    }
    cases
}

pub(super) fn cases() -> Vec<Variant> {
    let mut out = Vec::new();
    for form in [Switch::Shifted, Switch::EarlyExit] {
        for (n, width) in [(0,0), (1,31), (7,32), (8,33), (9,65)] {
            out.extend(measurements(form, n, width, 3, 5));
        }
    }
    for form in [Switch::Sparse, Switch::Helper] {
        for (n, width) in [(3,1), (5,64), (11,97)] {
            out.extend(measurements(form,n,width,11,13).into_iter().map(Variant::held_out));
        }
    }
    let pair = Packing { tails: 2, id: 1, nested: false, separate: false, external_width: false };
    for count in [7,8,9,15,16,17] {
        for (width, right) in [(0,0), (31,32), (32,33), (33,31)] {
            out.push(pair.case(count,width,right,Output::Return));
        }
    }
    for (tails, id, nested, separate) in [(1,0,false,false), (2,2,false,true),
        (3,1,true,true), (4,3,false,true)] {
        let layout = Packing { tails, id, nested, separate, external_width: false };
        for output in [Output::Return, Output::Hash, Output::Revert, Output::Saved,
            Output::Echo, Output::Snapshot] {
            out.push(layout.case(3,33,63,output));
        }
    }
    let externally_sized = Packing { external_width: true, ..pair };
    for left in [0,31,32,33,252,253] {
        out.push(externally_sized.case(4,left,7,Output::Echo));
    }
    for n in [5,11] {
        for output in [Output::Return, Output::Hash, Output::Snapshot] {
            let layout = Packing { tails: 4, id: 0, nested: true, separate: true, external_width: false };
            out.push(layout.case(n,65,9,output).held_out());
        }
    }
    for (table, step, reversed, remote) in [(1,1,false,false),(3,1,false,false),
        (5,3,false,true),(7,2,true,false),(17,1,false,false)] {
        for hash in [false,true] {
            out.push(ragged(table,table+1,2,step,reversed,remote,false,hash));
        }
    }
    for hash in [false,true] {
        out.push(ragged(11,9,17,7,true,false,false,hash).held_out());
        out.push(ragged(13,7,1,3,true,true,false,hash).held_out());
    }
    for stride in [1,2,5] {
        for extra in [true,false] {
            for (count, width) in [(7,0), (8,32), (9,33), (17,65)] {
                out.push(consecutive(count,width,9,stride,extra,false));
            }
        }
    }
    for stride in [3,7] {
        out.push(consecutive(11,31,5,stride,false,true).held_out());
        out.push(consecutive(13,63,1,stride,true,true).held_out());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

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
