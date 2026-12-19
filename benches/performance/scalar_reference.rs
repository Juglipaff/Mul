fn runtime_entries(value: u128) -> (Vec<u8>, Vec<u8>) {
    let data = records::pool();
    let count = value as u8 as u32;
    let width = (value >> 8) as u8 as u32;
    let padded = width.next_multiple_of(32);
    let size = 64 + count * (128 + padded);
    let mut t = Tape::default();
    t.number(0);
    t.push(&data);
    let base = 32 + data.len() as u32;
    t.push(&size.to_le_bytes());
    t.number(32);
    t.number(count.into());
    for i in 0..count {
        t.number((32 * count + i * (96 + padded)).into());
    }
    let mut pos = base + 4 + 64 + count * 32;
    for i in 0..count {
        t.op(VALUE);
        t.number(16);
        t.op(SHR);
        t.number(i.into());
        t.op(ADD);
        t.number(64);
        t.number(width.into());
        if width > 0 {
            t.range(DUP, pos, 32);
            t.number(32);
            t.op(ADD);
            t.pointer(pos + 96);
            t.push(&width.to_be_bytes());
            t.op(DUP);
            if padded > width { t.push(&vec![0; (padded - width) as usize]); }
        }
        pos += 96 + padded;
    }
    (t.finish(base, size + 4), abi("frameEntries(bytes)", &[Token::Bytes(data)]))
}

pub(super) fn variable_entries() -> Vec<u8> {
    let mut t = Tape::default();
    let table = STREAM + 68;
    t.push(&records::pool());
    t.op(VALUE);
    t.number(table.into());
    t.push(&[0; (STREAM - INDEX) as usize]);
    t.push(&[0; 4]);
    t.number(32);
    t.byte_word(287);
    t.byte_word(287);
    t.assign(COUNT);
    t.byte_word(286);
    t.assign(WIDTH);
    t.load(256);
    t.number(16);
    t.op(SHR);
    t.assign(CURSOR);
    layout_padding(&mut t, WIDTH);
    t.load(WIDTH);
    t.load(TEMP);
    t.op(ADD);
    t.number(96);
    t.op(ADD);
    t.assign(SAVED);
    t.load(COUNT);
    t.number(32);
    t.op(MUL);
    t.assign(OUTPUT);
    let offsets = t.0.len() as u32;
    t.load(INDEX);
    t.load(COUNT);
    t.op(EQ);
    let ready = t.branch();
    t.load(OUTPUT);
    layout_advance(&mut t, TOP, 32);
    t.load(OUTPUT);
    t.load(SAVED);
    t.op(ADD);
    t.assign(OUTPUT);
    layout_advance(&mut t, INDEX, 1);
    t.jump(offsets);
    t.mark(ready);
    let emit = t.0.len() as u32;
    t.load(INDEX);
    t.number(0);
    t.op(EQ);
    let done = t.branch();
    t.load(CURSOR);
    t.load(WIDTH);
    t.op(ADD);
    t.number(257);
    t.op(LT);
    t.check();
    t.load(CURSOR);
    t.number(64);
    t.load(WIDTH);
    t.low(CURSOR);
    t.low(WIDTH);
    t.op(DUP);
    t.push(&PREFIX.to_be_bytes());
    t.low(TEMP);
    t.op(DUP);
    t.load(TOP);
    t.load(SAVED);
    t.op(ADD);
    t.assign(TOP);
    layout_advance(&mut t, CURSOR, 1);
    t.load(INDEX);
    t.number(1);
    t.op(SUB);
    t.assign(INDEX);
    t.jump(emit);
    t.mark(done);
    t.load(TOP);
    t.number((STREAM + 4).into());
    t.op(SUB);
    t.assign(TEMP);
    t.little(TEMP);
    t.range(SWAP, STREAM, 4);
    t.low(TOP);
    t.push(&4u32.to_be_bytes());
    t.op(POP);
    layout_advance(&mut t, TEMP, 4);
    t.push(&STREAM.to_be_bytes());
    t.low(TEMP);
    t.op(RETURN);
    t.0
}

fn checked_input(env: &Env) -> (Vec<u8>, Vec<u8>) {
    let mut t = Tape::default();
    t.push(&selector("transfer(address,uint256)"));
    t.address(CALLER);
    t.number(1);
    t.invoke(env.asset,68,0,32);
    t.number(1);
    t.op(EQ);
    t.check();
    t.op(VALUE);
    t.number(1);
    t.op(EQ);
    let fail = t.branch();
    t.op(VALUE);
    t.number(32);
    t.op(EQ);
    t.check();
    t.op(VALUE);
    t.number(3);
    t.op(MUL);
    t.number(7);
    t.op(ADD);
    t.range(RETURN,0,32);
    t.mark(fail);
    t.number(55);
    t.range(REVERT,0,32);
    (t.0,abi("checkedInput(address)", &[address(env.asset)]))
}

pub(super) fn scalar_reference(env: &Env, pair: &Comparison) -> Option<(Vec<u8>, Vec<u8>)> {
    let fields: Vec<_> = pair.name.split('/').collect();
    let mut t = Tape::default();
    let native = match fields.as_slice() {
        ["checked_input", ..] => return Some(checked_input(env)),
        ["runtime_frame", ..] => return Some(runtime_entries(pair.value)),
        ["lifetime", rounds, width] => {
            let count = rounds.parse::<u128>().ok()? * width.parse::<u128>().ok()?;
            t.number(0);
            for i in 0..count {
                t.op(VALUE);
                t.number(i);
                t.op(ADD);
                t.range(DUP, 32, 32);
                t.op(MUL);
                t.op(ADD);
            }
            abi("squaresOfBindings(uint256)", &[num(count)])
        }
        ["validation", "join", checks, _] => {
            let count = checks.parse::<u128>().ok()?;
            t.number(0);
            t.op(VALUE);
            t.op(LT);
            t.check();
            t.number(300);
            t.op(VALUE);
            t.op(DIV);
            t.number(count);
            t.op(MUL);
            abi("dividedTerms(uint256)", &[num(count)])
        }
        ["transfer_cost", kind, count, _] => {
            let count = count.parse::<u128>().ok()?;
            let distinct = *kind == "constants";
            t.op(VALUE);
            t.number(7);
            if distinct {
                t.push(&[0; 31]);
                t.number(0);
                t.op(VALUE);
                t.op(LT);
                t.op(ADD);
            }
            t.number(count);
            t.op(MUL);
            t.op(ADD);
            abi("repeatedBranch(uint256,bool)", &[num(count), Token::Bool(distinct)])
        }
        _ => return None,
    };
    Some((t.finish(0, 32), native))
}
