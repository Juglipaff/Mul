use super::*;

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

fn little(t: &mut Tape, reg: u32) {
    for i in 0..4 { t.range(DUP, reg + 31 - i, 1); }
}

fn low(t: &mut Tape, reg: u32) {
    t.range(DUP, reg + 28, 4);
}

fn require(t: &mut Tape) {
    let ok = t.branch();
    t.range(REVERT, 0, 0);
    t.mark(ok);
}

fn low_byte(t: &mut Tape) {
    t.op(VALUE);
    t.number(255);
    t.op(AND);
}

fn sequence(rows: &[Vec<u8>]) -> Vec<u8> {
    [(rows.len() as u32).to_le_bytes().to_vec(), rows.concat()].concat()
}

fn pool_bytes() -> Vec<u8> {
    (0..65).map(|k| (k * 73 + 29) as u8).collect()
}

fn seed_plus(t: &mut Tape, step: usize) {
    t.op(VALUE);
    t.number(step as u128);
    t.op(ADD);
}

fn digest_tape(steps: usize, data: &[u8]) -> Vec<u8> {
    let mut t = Tape::default();
    t.push(&(if steps == 0 { 0u32 } else { 32 }).to_le_bytes());
    let mut digest = 4;
    let mut previous = 0;
    for step in 1..=steps {
        seed_plus(&mut t, step);
        if !data.is_empty() { t.push(data); }
        let bytes = previous + 32 + data.len() as u32;
        t.range(SHA3, digest, bytes);
        digest += bytes;
        previous = 32;
    }
    if steps > 0 { t.range(DUP, 0, 4); t.range(DUP, digest, 32); }
    if steps == 0 { t.finish(0, 4) } else { t.finish(digest + 32, 36) }
}

#[derive(Debug, Clone, Copy)]
enum History {
    Digest,
    WithCopy,
    Reordered,
}

fn retained_tape(size: usize, steps: usize, pick: usize, address: [u8; 20], history: History) -> Vec<u8> {
    const WIDTH: u32 = 0;
    const ROW: u32 = 32;
    const COPY: u32 = 64;
    const EXTRA: u32 = 96;
    const SIZE: u32 = 128;
    const LEN: u32 = 160;
    const HASH: u32 = 192;
    const POOL: u32 = 224;
    let mut t = Tape::default();
    let pool = pool_bytes();
    let top = POOL + pool.len() as u32;
    t.op(VALUE);
    t.number(8);
    t.op(SHR);
    if steps > 0 {
        t.range(DUP, WIDTH, 32);
        t.number(pool.len() as u128 + 1);
        t.op(LT);
        require(&mut t);
    }
    for base in [56, 57, 1] {
        t.range(DUP, WIDTH, 32);
        t.number(base);
        t.op(ADD);
    }
    t.push(&[0; 96]);
    t.push(&pool);
    let mut live = vec![None; size];
    let mut saved = live.clone();
    let mut copy = None;
    for i in 1..=steps {
        let prefix = if i == 1 { 32 } else { 64 };
        t.range(DUP, WIDTH, 32);
        t.number(prefix);
        t.op(ADD);
        t.range(SWAP, LEN, 32);
        t.range(POP, top, 32);
        if i > 1 { t.range(DUP, HASH, 32); }
        seed_plus(&mut t, i);
        t.range(DUP, POOL, pool.len() as u32);
        t.push(&top.to_be_bytes());
        low(&mut t, LEN);
        t.op(SHA3);
        t.range(SWAP, HASH, 32);
        t.range(POP, top, prefix as u32 + pool.len() as u32 + 32);
        live[i % size] = Some(i);
        if i == pick { saved = live.clone(); }
        if i % 3 != 0 { copy = Some(i); }
    }
    let digest_len = if steps == 0 { 0u32 } else { 32 };
    let written = live.iter().chain(&saved).flatten().count();
    let fixed = 12 + digest_len + (2 * size + 1) as u32 * 61 - written as u32;
    t.range(DUP, WIDTH, 32);
    t.number((written + usize::from(copy.is_some())) as u128);
    t.op(MUL);
    t.number(u128::from(fixed));
    t.op(ADD);
    t.range(SWAP, SIZE, 32);
    t.range(POP, top, 32);
    t.range(DUP, SIZE, 32);
    t.number(4);
    t.op(ADD);
    t.range(SWAP, LEN, 32);
    t.range(POP, top, 32);
    let row = |t: &mut Tape, slot: usize, write: Option<usize>, extra: bool| {
        if let Some(i) = write {
            little(t, if extra { COPY } else { ROW });
            t.push(&address);
            seed_plus(t, i);
            little(t, if extra { EXTRA } else { WIDTH });
            t.push(&POOL.to_be_bytes());
            low(t, WIDTH);
            t.op(DUP);
            if extra { t.push(&[0xcd]); }
        } else {
            t.push(&57u32.to_le_bytes());
            t.push(&address);
            t.number(slot as u128);
            t.push(&frame(&[0xee]));
        }
    };
    let array = |t: &mut Tape, items: &[Option<usize>]| {
        t.push(&(size as u32).to_le_bytes());
        for (slot, &write) in items.iter().enumerate() { row(t, slot, write, false); }
    };
    let digest = |t: &mut Tape| {
        t.push(&digest_len.to_le_bytes());
        if digest_len != 0 { t.range(DUP, HASH, digest_len); }
    };
    little(&mut t, SIZE);
    if matches!(history, History::WithCopy) {
        array(&mut t, &live);
        array(&mut t, &saved);
        row(&mut t, 0, copy, true);
        digest(&mut t);
    } else {
        digest(&mut t);
        row(&mut t, 0, copy, true);
        array(&mut t, &saved);
        array(&mut t, &live);
    }
    t.push(&top.to_be_bytes());
    low(&mut t, LEN);
    t.op(RETURN);
    t.0
}

fn scratch(size: usize, rounds: usize, stop: usize, width: usize, owner: u8, history: History) -> Variant {
    let pool = pool_bytes();
    let value = (width as u128) << 8 | u128::from(owner);
    let address = [owner; 20];
    let names = (0..size).map(|k| format!("Cell(0x{},{k},0xee)", hex::encode(address)))
        .collect::<Vec<_>>().join(",");
    let keep = !matches!(history, History::Digest);
    let decl = if keep {
        format!("Cell[] live=[{names}];Cell[] saved=live;Cell copy=live[0];")
    } else { String::new() };
    let (layout, exit) = match history {
        History::Digest => ("", "halt digest;"),
        History::WithCopy => ("struct Trace {Cell[] now;Cell[] old;Cell item;bytes hash;}",
            "halt Trace(live,saved,copy,digest);"),
        History::Reordered => ("struct Trace {bytes hash;Cell item;Cell[] old;Cell[] now;}",
            "halt Trace(digest,copy,saved,live);"),
    };
    let pick = rounds / 2;
    let source = |split: bool| {
        let hash = if split {
            "bytes tail=slice(data,0,width);digest=keccak(concat(concat(digest,bytes(id)),tail));"
        } else {
            "bytes chunk=concat(bytes(id),slice(data,0,width));digest=keccak(concat(digest,chunk));"
        };
        let bytes = if split { "tail" } else { "slice(chunk,32,width)" };
        let update = if keep {
            format!("live[i%{size}]=Cell(0x{},id,{bytes});if(i=={pick}){{saved=live;}}
                if(i%3!=0){{copy=live[i%{size}];copy.memo=concat(copy.memo,0xcd);}}",
                hex::encode(address))
        } else { String::new() };
        let len = if keep || width > pool.len() { "callvalue()>>8".into() } else { width.to_string() };
        format!("struct Cell {{address owner;uint id;bytes memo;}}{layout}
            bytes data=0x{};uint width={len};{decl}bytes digest=0x;uint i=0;
            while{{if(i=={rounds}){{break;}}i=i+1;if(i>{stop}){{break;}}
            uint id=callvalue()+i;{hash}{update}}}{exit}", hex::encode(&pool))
    };
    let make = |expected| Variant::new("scratch", format!("{history:?}/{size}/{rounds}/{stop}/{width}/{owner}"),
        source(false), source(true), value, expected);
    let steps = rounds.min(stop);
    if steps > 0 && width > pool.len() {
        return make(Vec::new()).hand(retained_tape(size, steps, pick, address, history)).reverting();
    }
    let cell = |id, memo: &[u8]| frame(&[address.to_vec(), word(id), frame(memo)].concat());
    let mut live = (0..size).map(|i| cell(i as u128, &[0xee])).collect::<Vec<_>>();
    let mut saved = live.clone();
    let mut copy = live[0].clone();
    let mut digest = Vec::new();
    for i in 1..=steps {
        let id = value + i as u128;
        let tail = &pool[..width];
        digest = Keccak256::digest([digest, word(id), tail.to_vec()].concat()).to_vec();
        live[i % size] = cell(id, tail);
        if i == pick { saved = live.clone(); }
        if i % 3 != 0 { copy = cell(id, &[tail, &[0xcd]].concat()); }
    }
    match history {
        History::Digest => make(frame(&digest)).hand(digest_tape(steps, &pool[..width.min(pool.len())])),
        History::WithCopy => make(frame(&[sequence(&live), sequence(&saved), copy, frame(&digest)].concat()))
            .hand(retained_tape(size, steps, pick, address, history)),
        History::Reordered => make(frame(&[frame(&digest), copy, sequence(&saved), sequence(&live)].concat()))
            .hand(retained_tape(size, steps, pick, address, history)),
    }
}

#[derive(Debug, Clone, Copy)]
enum Product {
    Rows,
    Saved,
    Stream,
    Lengths,
    TwoSnapshots,
}

fn growth_tape(rounds: usize, period: usize, phase: usize, bytes: &[u8]) -> Vec<u8> {
    let mut t = Tape::default();
    let n = (1..=rounds).filter(|i| i % period == phase).count() as u32;
    t.push(&n.to_le_bytes());
    let width = 36 + bytes.len() as u32;
    for i in 1..=rounds {
        if i % period != phase { continue; }
        t.push(&width.to_le_bytes());
        seed_plus(&mut t, i);
        t.push(&frame(bytes));
    }
    t.finish(0, 4 + n * (width + 4))
}

fn stream_tape(period: usize, phase: usize, width: usize, product: Product,
               callee: Option<[u8; 20]>) -> Vec<u8> {
    const DIV: u8 = 33;
    const N: u32 = 96;
    const TOP: u32 = 128;
    const COUNT: u32 = 160;
    const SAVED: u32 = 192;
    const EARLY: u32 = 224;
    const INDEX: u32 = 256;
    const WIDTH: u32 = 288;
    const HEADER: u32 = 320;
    const CURSOR: u32 = 352;
    const SAVED_BYTES: u32 = 384;
    const EARLY_BYTES: u32 = 416;
    const LIVE_BYTES: u32 = 448;
    const STREAM: u32 = 480;
    const STREAM_BYTES: u32 = 512;
    const TOTAL: u32 = 544;
    const ROWS: u32 = 576;

    let load = |t: &mut Tape, reg| t.range(DUP, reg, 32);
    let discard = |t: &mut Tape, n: u32| {
        low(t, TOP);
        t.push(&n.to_be_bytes());
        t.op(POP);
    };
    let save = |t: &mut Tape, reg| {
        t.range(SWAP, reg, 32);
        discard(t, 32);
    };
    let first = if phase == 0 { period } else { phase };
    let lengths = matches!(product, Product::Lengths);
    let two = matches!(product, Product::TwoSnapshots);
    let mut t = Tape::default();
    let pool = pool_bytes();
    let error = frame(b"reply");
    t.push(&pool);
    t.push(&error);
    t.push(&vec![0; N as usize - pool.len() - error.len()]);
    t.op(VALUE);
    t.number(8);
    t.op(SHR);
    t.number(ROWS.into());
    t.push(&[0; (ROWS - COUNT) as usize]);

    let selected = |t: &mut Tape, divisor, dst| {
        load(t, N);
        if divisor > 1 { t.number(divisor); t.op(DIV); }
        if first < period { t.number((period - first) as u128); t.op(ADD); }
        if period > 1 { t.number(period as u128); t.op(DIV); }
        save(t, dst);
    };
    selected(&mut t, 1, COUNT);
    if !matches!(product, Product::Rows) { selected(&mut t, 2, SAVED); }
    if two { selected(&mut t, 3, EARLY); }

    let head = t.0.len() as u32;
    load(&mut t, INDEX);
    load(&mut t, COUNT);
    t.op(EQ);
    let done = t.branch();
    load(&mut t, INDEX);
    if period > 1 { t.number(period as u128); t.op(MUL); }
    t.number(first as u128);
    t.op(ADD);
    t.op(VALUE);
    t.op(ADD);
    save(&mut t, CURSOR);
    load(&mut t, CURSOR);
    t.number((width + 1) as u128);
    t.op(MOD);
    save(&mut t, WIDTH);
    if let Some(address) = callee {
        if !lengths {
            load(&mut t, TOP);
            t.number(36);
            t.op(ADD);
            save(&mut t, HEADER);
            t.push(&[0; 4]);
            load(&mut t, CURSOR);
            t.push(&[0; 4]);
        }
        t.push(&0u32.to_be_bytes());
        low(&mut t, WIDTH);
        t.op(DUP);
        t.push(&address);
        t.number(0);
        low(&mut t, WIDTH);
        t.op(CALL);
        let ok = t.branch();
        t.range(REVERT, pool.len() as u32, error.len() as u32);
        t.mark(ok);
        t.range(SWAP, WIDTH + 28, 4);
        if lengths {
            load(&mut t, WIDTH);
            t.number(4);
            t.op(ADD);
            t.range(SWAP, HEADER, 32);
            low(&mut t, TOP);
            low(&mut t, HEADER);
            t.op(POP);
            discard(&mut t, 32);
        } else {
            little(&mut t, WIDTH);
            low(&mut t, HEADER);
            t.push(&4u32.to_be_bytes());
            t.op(SWAP);
            load(&mut t, WIDTH);
            t.number(36);
            t.op(ADD);
            t.range(SWAP, HEADER, 32);
            little(&mut t, HEADER);
            low(&mut t, TOP);
            t.push(&4u32.to_be_bytes());
            t.op(SWAP);
            load(&mut t, TOP);
            load(&mut t, HEADER);
            t.op(ADD);
            t.number(4);
            t.op(ADD);
            t.range(SWAP, TOP, 32);
            discard(&mut t, 4 + 4 + 32 + 4 + 32);
        }
    } else if !lengths {
        load(&mut t, WIDTH);
        t.number(36);
        t.op(ADD);
        save(&mut t, HEADER);
        little(&mut t, HEADER);
        load(&mut t, CURSOR);
        little(&mut t, WIDTH);
        t.push(&0u32.to_be_bytes());
        low(&mut t, WIDTH);
        t.op(DUP);
        load(&mut t, TOP);
        load(&mut t, HEADER);
        t.op(ADD);
        t.number(4);
        t.op(ADD);
        save(&mut t, TOP);
    }
    if lengths {
        load(&mut t, STREAM_BYTES);
        load(&mut t, WIDTH);
        t.op(ADD);
        save(&mut t, STREAM_BYTES);
    }
    load(&mut t, INDEX);
    t.number(1);
    t.op(ADD);
    save(&mut t, INDEX);
    let snapshot = |t: &mut Tape, count, bytes| {
        load(t, count);
        load(t, INDEX);
        t.op(EQ);
        let hit = t.branch();
        t.jump(head);
        t.mark(hit);
        load(t, TOP);
        t.number(ROWS.into());
        t.op(SUB);
        save(t, bytes);
    };
    if !matches!(product, Product::Rows | Product::Lengths) {
        if two {
            load(&mut t, INDEX);
            load(&mut t, EARLY);
            t.op(EQ);
            let capture = t.branch();
            let skip = t.0.len() as u32;
            snapshot(&mut t, SAVED, SAVED_BYTES);
            t.jump(head);
            t.mark(capture);
            load(&mut t, TOP);
            t.number(ROWS.into());
            t.op(SUB);
            save(&mut t, EARLY_BYTES);
            t.jump(skip);
        } else {
            snapshot(&mut t, SAVED, SAVED_BYTES);
        }
    }
    t.jump(head);
    t.mark(done);
    if lengths {
        load(&mut t, COUNT);
        load(&mut t, SAVED);
        t.op(ADD);
        load(&mut t, STREAM_BYTES);
        t.op(ADD);
        return t.finish(ROWS, 32);
    }
    load(&mut t, TOP);
    t.number(ROWS.into());
    t.op(SUB);
    save(&mut t, LIVE_BYTES);
    if matches!(product, Product::Stream | Product::TwoSnapshots) {
        load(&mut t, TOP);
        save(&mut t, STREAM);
        t.number(ROWS.into());
        save(&mut t, CURSOR);
        let read = t.0.len() as u32;
        load(&mut t, CURSOR);
        load(&mut t, STREAM);
        t.op(EQ);
        let end = t.branch();
        load(&mut t, CURSOR);
        t.number(36);
        t.op(ADD);
        save(&mut t, HEADER);
        low(&mut t, HEADER);
        t.push(&4u32.to_be_bytes());
        t.op(DUP);
        t.range(SWAP, WIDTH + 28, 4);
        little(&mut t, WIDTH);
        t.range(SWAP, WIDTH + 28, 4);
        discard(&mut t, 8);
        load(&mut t, HEADER);
        t.number(4);
        t.op(ADD);
        save(&mut t, HEADER);
        low(&mut t, HEADER);
        low(&mut t, WIDTH);
        t.op(DUP);
        load(&mut t, TOP);
        load(&mut t, WIDTH);
        t.op(ADD);
        save(&mut t, TOP);
        load(&mut t, HEADER);
        load(&mut t, WIDTH);
        t.op(ADD);
        save(&mut t, CURSOR);
        t.jump(read);
        t.mark(end);
        load(&mut t, TOP);
        load(&mut t, STREAM);
        t.op(SUB);
        save(&mut t, STREAM_BYTES);
    }
    let groups: &[(u32, u32)] = match product {
        Product::Rows => &[(COUNT, LIVE_BYTES)],
        Product::Saved => &[(SAVED, SAVED_BYTES), (COUNT, LIVE_BYTES)],
        Product::Stream => &[(COUNT, LIVE_BYTES), (SAVED, SAVED_BYTES), (STREAM_BYTES, STREAM_BYTES)],
        Product::TwoSnapshots => &[(STREAM_BYTES, STREAM_BYTES), (SAVED, SAVED_BYTES),
                                   (COUNT, LIVE_BYTES), (EARLY, EARLY_BYTES)],
        Product::Lengths => unreachable!(),
    };
    t.number((4 * groups.len()) as u128);
    for &(_, bytes) in groups {
        load(&mut t, bytes);
        t.op(ADD);
    }
    save(&mut t, TOTAL);
    if groups.len() > 1 {
        load(&mut t, TOTAL);
        t.number(4);
        t.op(ADD);
        save(&mut t, HEADER);
        little(&mut t, TOTAL);
    }
    for &(count, bytes) in groups {
        little(&mut t, count);
        if bytes == STREAM_BYTES { low(&mut t, STREAM); }
        else { t.push(&ROWS.to_be_bytes()); }
        low(&mut t, bytes);
        t.op(DUP);
    }
    low(&mut t, TOP);
    low(&mut t, if groups.len() > 1 { HEADER } else { TOTAL });
    t.op(RETURN);
    t.0
}

fn growth(rounds: usize, period: usize, phase: usize, width: usize, product: Product,
          response: Option<(usize, bool)>) -> Variant {
    let pool = pool_bytes();
    let target = [0x42; 20];
    let value = (rounds * 257 + 3) as u128;
    let fixed = matches!(product, Product::Rows) && response.is_none();
    let (schema, save, append, exit) = match product {
        Product::Rows => ("", "", "", "halt live;"),
        Product::Saved => ("struct Report {Row[] old;Row[] now;}", "if(i==n/2){saved=live;}", "",
            "halt Report(saved,live);"),
        Product::Stream => ("struct Report {Row[] now;Row[] old;bytes data;}", "if(i==n/2){saved=live;}",
            "stream=concat(stream,chunk);", "halt Report(live,saved,stream);"),
        Product::Lengths => ("", "if(i==n/2){saved=live;}", "stream=concat(stream,chunk);",
            "halt len(live)+len(saved)+len(stream);"),
        Product::TwoSnapshots => ("struct Report {bytes data;Row[] old;Row[] now;Row[] early;}",
            "if(i==n/3){early=live;}if(i==n/2){saved=live;}", "stream=concat(stream,chunk);",
            "halt Report(stream,saved,live,early);"),
    };
    let width_expr = if fixed { width.to_string() } else { format!("(callvalue()+i)%{}", width + 1) };
    let invoke = if response.is_some() {
        format!("(bool ok,bytes answer)=call(0x{},0,chunk);if(!ok){{revert 'reply';}}chunk=answer;",
            hex::encode(target))
    } else { String::new() };
    let make_source = |helper: bool| {
        let (decl, insert) = if helper {
            ("fn put(Row[] xs,uint id,bytes b)->Row[]{push(xs,Row(id,b));return xs;}",
             "live=put(live,callvalue()+i,chunk);")
        } else { ("", "push(live,Row(callvalue()+i,chunk));") };
        let action = format!("bytes chunk=slice(pool,0,{width_expr});{invoke}{insert}{append}");
        let filter = if helper {
            format!("if(i%{period}!={phase}){{continue;}}{action}")
        } else { format!("if(i%{period}=={phase}){{{action}}}") };
        let count = if fixed { rounds.to_string() } else { "callvalue()>>8".into() };
        format!("struct Row {{uint id;bytes data;}}{schema}{decl}uint n={count};
            bytes pool=0x{};Row[] live=Row[]();Row[] early=Row[]();Row[] saved=Row[]();
            bytes stream=0x;uint i=0;while{{if(i==n){{break;}}{save}i=i+1;{filter}}}{exit}",
            hex::encode(&pool))
    };
    let mut live = Vec::new();
    let mut saved = Vec::new();
    let mut early = Vec::new();
    let mut stream = Vec::new();
    let mut calls = Vec::new();
    let mut failed = false;
    for i in 1..=rounds {
        if i - 1 == rounds / 2 { saved = live.clone(); }
        if i - 1 == rounds / 3 { early = live.clone(); }
        if i % period != phase { continue; }
        let id = value + i as u128;
        let len = if fixed { width } else { id as usize % (width + 1) };
        let payload = match response {
            Some((reply_len, ok)) => {
                calls.push((target, 0, pool[..len].to_vec()));
                if !ok { failed = true; break; }
                vec![0xa9; reply_len]
            }
            None => pool[..len].to_vec(),
        };
        live.push(frame(&[word(id), frame(&payload)].concat()));
        stream.extend_from_slice(&payload);
    }
    let expected = if failed { frame(b"reply") } else {
        match product {
            Product::Rows => sequence(&live),
            Product::Saved => frame(&[sequence(&saved), sequence(&live)].concat()),
            Product::Stream => frame(&[sequence(&live), sequence(&saved), frame(&stream)].concat()),
            Product::Lengths => word((live.len() + saved.len() + stream.len()) as u128),
            Product::TwoSnapshots => frame(&[frame(&stream), sequence(&saved), sequence(&live), sequence(&early)].concat()),
        }
    };
    let reply = response.map_or_else(|| "local".into(), |(len,ok)| format!("reply-{len}-{ok}"));
    let label = format!("{product:?}/{rounds}/{period}/{phase}/{width}/{reply}");
    let mut row = Variant::new("growth", label, make_source(true), make_source(false), value, expected);
    if let Some((len,ok)) = response { row = row.reply(target, vec![0xa9; len], ok).trace(calls); }
    row = row.hand(if fixed { growth_tape(rounds, period, phase, &pool[..width]) }
        else { stream_tape(period, phase, width, product, response.map(|_| target)) });
    if failed { row.reverting() } else { row }
}

fn nested_row(id: u128, note: &[u8], data: &[u8]) -> Vec<u8> {
    let header = frame(&[word(id), frame(note)].concat());
    frame(&[header, frame(data)].concat())
}

fn snapshot_tape(n: usize, index: usize, reverse: bool, dynamic: bool) -> Vec<u8> {
    let mut t = Tape::default();
    let base = 4 + n as u32 * 51;
    let total = 3 * base + 34;
    let start = if dynamic { 96u32 } else { 0 };
    if dynamic {
        low_byte(&mut t);
        t.range(DUP, 0, 32);
        t.number(n as u128);
        t.op(LT);
        require(&mut t);
        t.number(51);
        t.op(MUL);
        t.number(4);
        t.op(ADD);
        t.range(DUP, 0, 32);
        t.number(u128::from(start + 51));
        t.op(ADD);
        t.number(u128::from(start + base));
        t.range(DUP, 32, 32);
        t.op(SUB);
    }
    t.push(&(n as u32).to_le_bytes());
    for i in 0..n {
        t.push(&nested_row(i as u128 + 1, &[0xaa], &[0xbb, 0xee]));
    }
    t.push(&total.to_le_bytes());
    for version in if reverse { [2, 1, 0] } else { [0, 1, 2] } {
        if version == 0 {
            t.range(DUP, start, base);
            continue;
        }
        let begin = 4 + index as u32 * 51;
        if dynamic {
            t.push(&start.to_be_bytes());
            t.range(DUP, 28, 4);
            t.op(DUP);
        } else { t.range(DUP, 0, begin); }
        t.push(&(if version == 1 { 49u32 } else { 79 }).to_le_bytes());
        t.push(&39u32.to_le_bytes());
        t.op(VALUE);
        t.push(&frame(&[0xaa, 0xca, 0xfe]));
        if version == 1 {
            t.push(&frame(&[0xbb, 0xee]));
        } else {
            t.push(&32u32.to_le_bytes());
            seed_plus(&mut t, 9);
        }
        if dynamic {
            t.range(DUP, 60, 4);
            t.range(DUP, 92, 4);
            t.op(DUP);
        } else if begin + 51 < base { t.range(DUP, begin + 51, base - begin - 51); }
    }
    t.finish(start + base, 4 + total)
}

fn snapshot(n: usize, index: usize, seed: u8, reverse: bool, dynamic: bool) -> Variant {
    let value = (u128::from(seed) << 8) + index as u128;
    let init = (1..=n).map(|id| format!("Item(Meta({id},0xaa),0xbbee)")).collect::<Vec<_>>().join(",");
    let pos = if dynamic { "callvalue()&255".into() } else { index.to_string() };
    let exit = if reverse { "History(live,middle,initial)" } else { "History(initial,middle,live)" };
    let make = |helper: bool| {
        let change = "rows[k].info.id=v;rows[k].info.note=concat(rows[k].info.note,0xcafe);";
        let (decl, edit) = if helper {
            (format!("fn revise(Item[] rows,uint k,uint v)->Item[]{{{change}return rows;}}"),
             "Item[] initial=live;live=revise(initial,pos,callvalue());".to_owned())
        } else {
            (String::new(), format!("Item[] initial=live;Item[] rows=live;uint k=pos;uint v=callvalue();
                {change}live=rows;"))
        };
        format!("struct Meta {{uint id;bytes note;}}struct Item {{Meta info;bytes payload;}}
            struct History {{Item[] a;Item[] b;Item[] c;}}{decl}
            Item[] live=[{init}];uint pos={pos};{edit}Item[] middle=live;
            live[pos].payload=bytes(callvalue()+9);halt {exit};")
    };
    let label = format!("{n}/{index}/{seed}/{reverse}/{dynamic}");
    let reference = snapshot_tape(n, index, reverse, dynamic);
    if index >= n {
        return Variant::new("snapshot", label, make(true), make(false), value, vec![]).hand(reference).reverting();
    }
    let mut entries = (1..=n).map(|i| nested_row(i as u128, &[0xaa], &[0xbb, 0xee])).collect::<Vec<_>>();
    let old = sequence(&entries);
    entries[index] = nested_row(value, &[0xaa, 0xca, 0xfe], &[0xbb, 0xee]);
    let middle = sequence(&entries);
    entries[index] = nested_row(value, &[0xaa, 0xca, 0xfe], &word(value + 9));
    let current = sequence(&entries);
    let mut versions = [old, middle, current];
    if reverse { versions.reverse(); }
    let row = Variant::new("snapshot", label, make(true), make(false), value, frame(&versions.concat()));
    row.hand(reference)
}

fn cyclic_tape(size: usize, rounds: usize, skip: bool, dynamic: bool) -> Vec<u8> {
    let mut t = Tape::default();
    let bytes = 4 + 64 * size as u32;
    let start = if dynamic { 32u32 } else { 0 };
    if dynamic {
        low_byte(&mut t);
        if rounds > 0 {
            t.number(0);
            t.range(DUP, 0, 32);
            t.op(LT);
            require(&mut t);
        }
    }
    t.push(&(2 * bytes).to_le_bytes());
    t.push(&(size as u32).to_le_bytes());
    for i in 1..=size {
        t.number(i as u128);
        t.number(0);
    }
    let mut cursor = start + 4 + bytes;
    for i in 0..=rounds {
        if i == rounds / 2 {
            t.range(DUP, start + 4, bytes);
            cursor += bytes;
        }
        if i == rounds || skip && i % 3 == 2 { continue; }
        if dynamic {
            t.number(i as u128);
            t.range(DUP, 0, 32);
            t.op(MOD);
            t.range(DUP, cursor, 32);
            t.number(size as u128);
            t.op(LT);
            require(&mut t);
            t.number(64);
            t.op(MUL);
            t.number(u128::from(start + 8));
            t.op(ADD);
            t.range(DUP, cursor + 28, 4);
            t.push(&64u32.to_be_bytes());
            t.op(DUP);
            t.number(1);
            t.op(ADD);
            seed_plus(&mut t, i);
            t.range(SWAP, cursor + 32, 32);
            t.range(POP, cursor + 96, 32);
            t.range(DUP, cursor + 28, 4);
            t.push(&64u32.to_be_bytes());
            t.op(SWAP);
            t.range(POP, cursor, 96);
            continue;
        }
        let offset = 8 + 64 * (i % size) as u32;
        seed_plus(&mut t, i);
        t.range(DUP, offset + 32, 32);
        t.number(1);
        t.op(ADD);
        t.range(SWAP, offset, 64);
        t.range(POP, cursor, 64);
    }
    t.finish(start, 4 + 2 * bytes)
}

fn cyclic(size: usize, period: usize, rounds: usize, skip: bool, dynamic: bool) -> Variant {
    let init = (1..=size).map(|i| format!("Point({i},0)")).collect::<Vec<_>>().join(",");
    let value = 0x300 + period as u128;
    let stride = if dynamic { "callvalue()&255".into() } else { period.to_string() };
    let make = |fields: bool| {
        let writes = if fields {
            "live[k].code=callvalue()+i;live[k].hits=live[k].hits+1;"
        } else {
            "Point old=live[k];live[k]=Point(callvalue()+i,old.hits+1);"
        };
        let update = format!("uint k=i%period;{writes}");
        let loop_body = if skip {
            format!("if(i%3!=2){{{update}}}")
        } else { update };
        format!("struct Point {{uint code;uint hits;}}struct View {{Point[] now;Point[] past;}}
            Point[] live=[{init}];Point[] saved=live;uint period={stride};uint i=0;
            while{{if(i=={rounds}){{break;}}if(i=={}){{saved=live;}}{loop_body}i=i+1;}}
            halt View(live,saved);", rounds / 2)
    };
    let label = format!("{size}/{period}/{rounds}/{skip}/{dynamic}");
    let reference = cyclic_tape(size, rounds, skip, dynamic);
    let mut live: Vec<_> = (1..=size).map(|id| (id as u128, 0u128)).collect();
    let mut saved = live.clone();
    for i in 0..rounds {
        if i == rounds / 2 { saved = live.clone(); }
        if skip && i % 3 == 2 { continue; }
        if period == 0 || i % period >= size {
            return Variant::new("cyclic", label, make(true), make(false), value, vec![]).hand(reference).reverting();
        }
        let slot = &mut live[i % period];
        slot.0 = value + i as u128;
        slot.1 += 1;
    }
    let points = |items: Vec<(u128, u128)>| {
        sequence(&items.into_iter().map(|(id,hits)| [word(id), word(hits)].concat()).collect::<Vec<_>>())
    };
    let expected = frame(&[points(live), points(saved)].concat());
    let row = Variant::new("cyclic", label, make(true), make(false), value, expected);
    row.hand(reference)
}

#[derive(Clone, Copy, Debug)]
enum Column {
    Amount,
    Width,
    Both,
}

fn reduction_tape(size: usize, column: Column, refill: bool, retain: bool) -> Vec<u8> {
    let mut t = Tape::default();
    low_byte(&mut t);
    let mut offsets = vec![0u32];
    let mut sum = 32;
    if refill || retain {
        t.push(&(size as u32).to_le_bytes());
        for i in 1..=size {
            let len = (i % 4) as u32;
            t.push(&(36 + len).to_le_bytes());
            seed_plus(&mut t, i);
            t.push(&frame(&vec![0xae; len as usize]));
            offsets.push(offsets[i - 1] + 40 + len);
        }
        sum += 4 + offsets[size];
    }
    t.number(0);
    let mut ends = Vec::new();
    for i in (1..=size).rev() {
        t.range(DUP, 0, 32);
        t.number((size - i) as u128);
        t.op(EQ);
        ends.push(t.branch());
        if matches!(column, Column::Amount | Column::Both) {
            seed_plus(&mut t, i);
            t.op(ADD);
        }
        if matches!(column, Column::Width | Column::Both) {
            t.number((i % 4) as u128);
            t.op(ADD);
        }
    }
    t.range(DUP, 0, 32);
    t.number(size as u128);
    t.op(EQ);
    ends.push(t.branch());
    t.range(REVERT, 0, 0);
    if !refill && !retain {
        for end in ends { t.mark(end); }
        return t.finish(sum, 32);
    }
    for (removed, end) in ends.into_iter().enumerate() {
        t.mark(end);
        let kept = size - removed;
        let current = 4 + offsets[kept] + if refill { 42 } else { 0 };
        let total = 32 + current + if retain { 4 + offsets[size] } else { 0 };
        t.push(&total.to_le_bytes());
        t.range(DUP, sum, 32);
        t.push(&(kept as u32 + u32::from(refill)).to_le_bytes());
        if kept > 0 { t.range(DUP, 36, offsets[kept]); }
        if refill {
            t.push(&38u32.to_le_bytes());
            t.range(DUP, sum, 32);
            t.push(&frame(&[0xab, 0xcd]));
        }
        if retain { t.range(DUP, 32, 4 + offsets[size]); }
        t.range(RETURN, sum + 32, 4 + total);
    }
    t.0
}

fn reduction(size: usize, removed: usize, column: Column, refill: bool, retain: bool) -> Variant {
    let value = 0x200 + removed as u128;
    let init = (1..=size).map(|i| format!("Row(callvalue()+{i},0x{})", "ae".repeat(i%4)))
        .collect::<Vec<_>>().join(",");
    let make = |pop: bool| {
        let term = match column {
            Column::Amount => "item.amount",
            Column::Width => "len(item.data)",
            Column::Both => "item.amount+len(item.data)",
        };
        let scan = if pop {
            format!("while{{if(i==limit){{break;}}Row item=live[len(live)-1];
                total=total+{term};pop(live);i=i+1;}}")
        } else {
            format!("if(limit>len(live)){{revert;}}uint start=len(live)-limit;
                while{{if(i==limit){{break;}}Row item=live[start+i];
                total=total+{term};i=i+1;}}live=slice(live,0,start);")
        };
        let (save,output,fields) = if retain {
            ("Row[] saved=live;", "halt Result(total,live,saved);", "Row[] old;")
        } else if refill { ("", "halt Result(total,live);", "") }
        else { ("", "halt total;", "") };
        let extra = if refill { "push(live,Row(total,0xabcd));" } else { "" };
        format!("struct Row {{uint amount;bytes data;}}struct Result {{uint sum;Row[] current;{fields}}}
            Row[] live=[{init}];{save}uint limit=callvalue()&255;uint total=0;uint i=0;
            {scan}{extra}{output}")
    };
    let label = format!("{size}/{removed}/{column:?}/{refill}/{retain}");
    let expected = if removed > size { vec![] } else {
        let first = size - removed;
        let mut rows = Vec::new();
        let mut sum = 0;
        for i in 1..=size {
            let amount = value + i as u128;
            let bytes = vec![0xae; i % 4];
            if i > first {
                sum += match column {
                    Column::Amount => amount,
                    Column::Width => bytes.len() as u128,
                    Column::Both => amount + bytes.len() as u128,
                };
            }
            rows.push(frame(&[word(amount), frame(&bytes)].concat()));
        }
        let saved = sequence(&rows);
        rows.truncate(first);
        if refill { rows.push(frame(&[word(sum), frame(&[0xab, 0xcd])].concat())); }
        match (retain, refill) {
            (true, _) => frame(&[word(sum), sequence(&rows), saved].concat()),
            (false, true) => frame(&[word(sum), sequence(&rows)].concat()),
            _ => word(sum),
        }
    };
    let row = Variant::new("array_reduction", label, make(true), make(false), value, expected)
        .hand(reduction_tape(size, column, refill, retain));
    if removed > size { row.reverting() } else { row }
}

pub(super) fn cases() -> Vec<Variant> {
    let mut rows = vec![
        scratch(2, 0, 0, 31, 0x13, History::Digest),
        scratch(2, 8, 8, 33, 0x44, History::Digest),
        scratch(3, 12, 8, 31, 0x56, History::WithCopy),
        scratch(5, 13, 13, 32, 0x78, History::WithCopy),
        scratch(3, 8, 1, 66, 0x22, History::WithCopy),
        scratch(2, 11, 9, 65, 0x25, History::Digest).held_out(),
        scratch(7, 9, 9, 1, 0x72, History::Reordered).held_out(),
        scratch(17, 19, 18, 0, 0x32, History::Reordered).held_out(),
        growth(0, 2, 0, 32, Product::Rows, None),
        growth(9, 2, 0, 33, Product::Rows, None),
        growth(15, 3, 1, 31, Product::Saved, None),
        growth(17, 5, 2, 32, Product::Lengths, None),
        growth(8, 1, 0, 65, Product::Stream, None),
        growth(13, 3, 2, 65, Product::Rows, None).held_out(),
        growth(17, 4, 3, 64, Product::TwoSnapshots, None).held_out(),
        growth(13, 2, 1, 33, Product::TwoSnapshots, Some((17, true))).held_out(),
        snapshot(3, 0, 3, false, false),
        snapshot(3, 1, 5, false, true),
        snapshot(5, 4, 7, false, true),
        snapshot(2, 2, 3, false, true),
        snapshot(7, 6, 17, true, false).held_out(),
        snapshot(5, 2, 19, true, true).held_out(),
        snapshot(5, 7, 4, true, true).held_out(),
        cyclic(5, 0, 3, true, true),
        cyclic(3, 4, 4, false, true),
        cyclic(17, 17, 18, true, false).held_out(),
        cyclic(17, 17, 16, false, true).held_out(),
        cyclic(7, 5, 13, true, true).held_out(),
        reduction(3, 0, Column::Amount, false, false),
        reduction(5, 2, Column::Width, false, false),
        reduction(5, 5, Column::Amount, false, false),
        reduction(5, 6, Column::Amount, false, false),
        reduction(7, 3, Column::Amount, true, false),
        reduction(3, 3, Column::Width, false, true),
        reduction(9, 4, Column::Both, false, false).held_out(),
        reduction(7, 7, Column::Both, true, true).held_out(),
        reduction(7, 8, Column::Both, true, true).held_out(),
    ];
    for (len, ok) in [(0, true), (1, true), (31, true), (32, true), (33, true), (5, false)] {
        rows.push(growth(9, 3, 1, 33, Product::Stream, Some((len, ok))));
    }
    for size in [2, 3, 5] {
        for rounds in [size - 1, size, size * 2 + 1] {
            rows.push(cyclic(size, size, rounds, false, false));
            rows.push(cyclic(size, size, rounds, true, true));
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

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
            check(&snapshot(n, if dynamic { pos } else { pos % n }, seed, reverse, dynamic));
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
