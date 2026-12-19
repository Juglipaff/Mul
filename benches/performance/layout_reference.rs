fn layout_size(width: u32) -> u32 {
    32 + width.next_multiple_of(32)
}

fn layout_pack(count: u32, left: u32, right: u32, mode: u32) -> Vec<u8> {
    let mut t = Tape::default();
    let pool = records::pool();
    t.push(&pool);
    t.op(VALUE);
    t.expect(256, count | (left << 8) | (right << 16));
    let mut offset = count * 32;
    let offsets: Vec<_> = (1..=count).map(|i| {
        let start = offset;
        offset += 96 + layout_size(left) + layout_size(right + i);
        start
    }).collect();
    let len = 64 + offset;
    let framed = if mode == 7 { 2 * len } else { len };
    t.push(&framed.to_le_bytes());
    t.number(32);
    t.byte_word(287);
    for offset in offsets { t.number(offset.into()); }
    let scanned = if mode == 4 { 2 * count } else { count };
    for i in 1..=scanned {
        let skip = (mode == 4).then(|| {
            t.number(i.into());
            t.number(2);
            t.op(MOD);
            t.number(1);
            t.op(EQ);
            t.branch()
        });
        let k = if mode == 4 { i.div_ceil(2) } else { i };
        t.number(96);
        t.number(k.into());
        t.number((96 + layout_size(left)).into());
        for (src, width, slot) in [(k, left, 286), (7, right + k, 285)] {
            t.byte_word(slot);
            if slot == 285 {
                t.number(k.into());
                t.op(ADD);
            }
            if width > 0 { t.range(DUP, src, width); }
            let pad = width.next_multiple_of(32) - width;
            if pad != 0 { t.push(&vec![0;pad as usize]); }
        }
        if let Some(jump) = skip { t.mark(jump); }
    }
    if mode == 3 {
        t.invoke(Address::with_last_byte(4), len, 292, len);
    }
    if mode == 6 {
        t.number(0);
        t.push(&[0;28]);
        t.range(DUP,288,4);
        t.op(LT);
        t.check();
    }
    if mode == 7 {
        t.range(DUP,292,len);
        t.number(250);
        t.range(SWAP,292 + len + 64 + count*32 + 32,32);
        t.range(POP,292 + framed,32);
    }
    consume(t, Address::ZERO, 292, framed, if mode <= 2 { mode as u8 } else { 0 })
}

fn layout_payment(t: &mut Tape) {
    t.op(CALLER);
    t.number(1);
    t.push(&0u32.to_be_bytes());
    t.op(CALL);
    t.check();
    t.range(POP,0,4);
}

fn layout_read(raw: &[u8], shape: u32, width: u32, count: u32, mode: u32) -> Vec<u8> {
    let mut t = Tape::default();
    if mode == 7 { layout_payment(&mut t); }
    let len = raw.len() as u32;
    let expected = match shape { 1 => 32, 2 => 192, _ => 64 }
        + (0..count).map(|i| 128 + layout_size(width) + layout_size(i+3)).sum::<u32>();
    let top = 36 + len;
    t.number(0);
    t.push(&len.to_le_bytes());
    t.push(raw);
    t.push(&[Address::with_last_byte(4).as_slice(), &[0;32], &len.to_be_bytes()].concat());
    t.op(CALL);
    t.check();
    t.push(&[0;28]);
    t.range(DUP,top,4);
    t.number(expected.into());
    t.op(EQ);
    t.check();
    t.range(POP,top,4);
    t.expect(36,32);
    let table = match shape {
        0 => { t.expect(68,count); 100 }
        1 => 68,
        2 => {
            t.expect(68,2);
            t.expect(100,64);
            t.expect(132,96);
            t.expect(164,0);
            t.expect(196,count);
            228
        }
        _ => unreachable!(),
    };
    let mut pos = table + 32*count;
    let mut data = (0,0);
    if mode == 4 { t.number(0); }
    for i in 0..count {
        t.expect(table + i*32,pos - table);
        t.expect(pos,96);
        t.range(DUP,pos+32,32);
        t.number(8);
        t.op(SHR);
        t.number(0);
        t.op(EQ);
        t.check();
        t.expect(pos+64,96+layout_size(width));
        let second = t.check_tail(pos+96,width);
        if mode == 4 {
            for field in [pos+32,pos+96,second] {
                t.range(DUP,field,32);
                t.op(ADD);
            }
        }
        if i == count/2 {
            data = if mode == 5 { (pos+128,width) } else { (second+32,i+3) };
        }
        pos = t.check_tail(second,i+3);
    }
    assert_eq!(pos,36+expected);
    if mode == 4 { return t.finish(top,32); }
    if mode == 5 || mode == 6 {
        t.op(VALUE);
        t.number(8);
        t.op(SHR);
        t.number((count/2).into());
        t.op(EQ);
        t.check();
        t.push(&data.1.to_le_bytes());
        if data.1 > 0 { t.range(DUP,data.0,data.1); }
        return t.finish(top,data.1+4);
    }
    if mode == 2 || mode == 7 {
        t.op(VALUE);
        t.number(8);
        t.op(SHR);
        t.range(DUP,top,32);
        t.number(count.into());
        t.op(LT);
        t.check();
        t.number(32);
        t.op(MUL);
        t.number(table.into());
        t.op(ADD);
        t.pointer(top);
        t.push(&32u32.to_be_bytes());
        t.op(DUP);
        t.number((table+32).into());
        t.op(ADD);
        t.pointer(top);
        t.push(&32u32.to_be_bytes());
        t.op(RETURN);
        return t.0;
    }
    t.finish(32,len+4)
}

pub(super) fn layout_reference(pair: &Comparison) -> Option<(Vec<u8>,Vec<u8>)> {
    let parts = pair.name.split('/').collect::<Vec<_>>();
    match parts.as_slice() {
        ["layout","pack",action,n,a,b] => {
            let mode = match *action {
                "return" => 0,
                "revert" => 1,
                "hash" => 2,
                "call" => 3,
                "filtered" => 4,
                "helper" => 5,
                "reuse" => 6,
                "snapshot" => 7,
                _ => return None,
            };
            let count: u32 = n.parse().ok()?;
            let left: u32 = a.parse().ok()?;
            let right: u32 = b.parse().ok()?;
            if mode == 7 && count == 0 { return None; }
            if count > 255 || left > 255 || right > 255 || count+left > 256 || count+right+7 > 256 {
                return None;
            }
            let code = layout_pack(count,left,right,mode);
            let input = abi("packLayout(bytes,uint256)",&[Token::Bytes(records::pool()),num(mode.into())]);
            Some((code,input))
        }
        ["layout","invalid",kind,fault] => {
            let shape = match *kind { "dynamic" => 0, "fixed" => 1, "nested" => 2, _ => return None };
            let (_,raw) = record_layouts::validation_inputs(kind).into_iter()
                .find(|(name,_)| name == fault)?;
            let code = layout_read(&raw,shape,33,5,7);
            let input = abi("readLayout(bytes,uint256,uint256)",&[Token::Bytes(raw),num(shape.into()),num(7)]);
            Some((code,input))
        }
        ["layout","decode",kind,action,size] => {
            let mode = match *action {
                "validate" => 1,
                "first" | "middle" | "last" => 2,
                "reencode" => 3,
                "iterate" => 4,
                "field_first" => 5,
                "field_last" => 6,
                _ => return None,
            };
            let width: usize = size.parse().ok()?;
            if width > 251 { return None; }
            let pool = records::pool();
            let count = match width { 1 => 1, 65 => 8, _ => 5 };
            let rows = (1..=count).map(|i| Token::Tuple(vec![
                Token::Bytes(pool[i..i+width].to_vec()), num(i as u128),
                Token::Bytes(pool[7..9+i].to_vec()),
            ])).collect();
            let (shape, token) = match *kind {
                "dynamic" => (0,Token::Array(rows)),
                "fixed" => (1,Token::FixedArray(rows)),
                "nested" => (2,Token::Array(vec![Token::Array(vec![]),Token::Array(rows)])),
                _ => return None,
            };
            let raw = encode(&[token]);
            let code = layout_read(&raw,shape,width as u32,count as u32,mode);
            let input = abi("readLayout(bytes,uint256,uint256)",
                &[Token::Bytes(raw),num(shape.into()),num(mode.into())]);
            Some((code,input))
        }
        _ => None,
    }
}

fn layout_limit(t: &mut Tape, slot: u32, bytes: u32) {
    t.load(slot);
    t.number(bytes.into());
    t.op(ADD);
    t.load(TOP);
    t.number(1);
    t.op(ADD);
    t.op(LT);
    t.check();
}

fn layout_word(t: &mut Tape, slot: u32, delta: u32) {
    if delta == 0 {
        t.low(slot);
    } else {
        t.load(slot);
        t.number(delta.into());
        t.op(ADD);
        t.assign(TEMP);
        t.low(TEMP);
    }
    t.push(&32u32.to_be_bytes());
    t.op(DUP);
}

fn runtime_decode_layout(shape: &str, action: &str) -> Vec<u8> {
    const ROW: u32 = STREAM;
    const DATA: u32 = ROW + 32;
    let mut t = Tape::default();
    let paid = action == "paid";
    let inputs: Vec<_> = if paid {
        layout_payment(&mut t);
        record_layouts::validation_inputs(shape).into_iter().map(|(_,raw)| raw).collect()
    } else {
        record_layouts::frames(shape).into_iter().map(|(_,_,raw)| raw).collect()
    };
    t.push(&[0;256]);
    t.op(VALUE);
    let mut ready = Vec::new();
    for (i,raw) in inputs.into_iter().enumerate() {
        t.byte_word(287);
        t.number(i as u128 + u128::from(paid));
        t.op(EQ);
        let selected = t.branch();
        t.push(&[1]);
        let skip = t.branch();
        t.mark(selected);
        let length = raw.len() as u32;
        t.number((DATA+length).into());
        t.push(&[0;(DATA-INDEX) as usize]);
        t.push(&raw);
        t.push(&[1]);
        ready.push(t.branch());
        t.mark(skip);
    }
    t.range(REVERT,0,0);
    for patch in ready { t.mark(patch); }
    t.load(TOP);
    t.number(DATA.into());
    t.op(SUB);
    t.assign(SAVED);
    t.push(&[Address::with_last_byte(4).as_slice(), &[0;32]].concat());
    t.low(SAVED);
    t.op(CALL);
    t.check();
    t.push(&[0;28]);
    t.low(TOP);
    t.push(&4u32.to_be_bytes());
    t.op(DUP);
    t.load(SAVED);
    t.op(EQ);
    t.check();
    t.low(TOP);
    t.push(&4u32.to_be_bytes());
    t.op(POP);
    t.expect(DATA,32);
    let table = match shape {
        "fixed" => {
            t.number(5);
            t.assign(COUNT);
            DATA+32
        }
        "nested" => {
            t.expect(DATA+32,2);
            t.expect(DATA+64,64);
            t.expect(DATA+96,96);
            t.expect(DATA+128,0);
            t.load(DATA+160);
            t.assign(COUNT);
            DATA+192
        }
        _ => {
            t.load(DATA+32);
            t.assign(COUNT);
            DATA+64
        }
    };
    t.load(COUNT);
    t.number(1u128<<32);
    t.op(LT);
    t.check();
    t.number(table.into());
    t.load(COUNT);
    t.number(32);
    t.op(MUL);
    t.op(ADD);
    t.assign(CURSOR);
    layout_limit(&mut t,CURSOR,0);
    let project = paid || matches!(action,"first"|"middle"|"last"|"field_first"|"field_last");
    if project {
        t.op(VALUE);
        t.number(8);
        t.op(SHR);
        t.load(COUNT);
        t.op(LT);
        t.check();
    }
    let head = t.0.len() as u32;
    t.load(INDEX);
    t.load(COUNT);
    t.op(EQ);
    let end = t.branch();
    layout_limit(&mut t,CURSOR,96);
    t.load(CURSOR);
    t.assign(ROW);
    t.load(INDEX);
    t.number(32);
    t.op(MUL);
    t.number(table.into());
    t.op(ADD);
    t.assign(TEMP);
    layout_word(&mut t,TEMP,0);
    t.load(ROW);
    t.number(table.into());
    t.op(SUB);
    t.op(EQ);
    t.check();
    layout_word(&mut t,ROW,32);
    t.number(256);
    t.op(LT);
    t.check();
    if action == "iterate" {
        layout_word(&mut t,ROW,32);
        t.load(PREFIX);
        t.op(ADD);
        t.assign(PREFIX);
    }
    if project {
        t.op(VALUE);
        t.number(8);
        t.op(SHR);
        t.load(INDEX);
        t.op(EQ);
        let selected = t.branch();
        t.push(&[1]);
        let skip = t.branch();
        t.mark(selected);
        t.load(ROW);
        t.assign(OUTPUT);
        t.mark(skip);
    }
    layout_advance(&mut t,CURSOR,96);
    for offset in [0,64] {
        layout_word(&mut t,ROW,offset);
        t.load(CURSOR);
        t.load(ROW);
        t.op(SUB);
        t.op(EQ);
        t.check();
        layout_limit(&mut t,CURSOR,32);
        layout_word(&mut t,CURSOR,0);
        t.assign(WIDTH);
        t.load(WIDTH);
        t.number(1u128<<32);
        t.op(LT);
        t.check();
        if action == "iterate" {
            t.load(PREFIX);
            t.load(WIDTH);
            t.op(ADD);
            t.assign(PREFIX);
        }
        layout_padding(&mut t,WIDTH);
        t.load(CURSOR);
        t.number(32);
        t.op(ADD);
        t.load(WIDTH);
        t.op(ADD);
        t.load(TEMP);
        t.op(ADD);
        t.assign(CURSOR);
        layout_limit(&mut t,CURSOR,0);
        t.load(CURSOR);
        t.number(32);
        t.op(SUB);
        t.assign(TEMP);
        layout_word(&mut t,TEMP,0);
        t.load(WIDTH);
        t.number(1);
        t.op(SUB);
        t.number(32);
        t.op(MOD);
        t.number(1);
        t.op(ADD);
        t.number(8);
        t.op(MUL);
        t.op(SHL);
        t.number(0);
        t.op(EQ);
        t.check();
    }
    layout_advance(&mut t,INDEX,1);
    t.jump(head);
    t.mark(end);
    t.load(CURSOR);
    t.load(TOP);
    t.op(EQ);
    t.check();
    if action == "iterate" { return t.finish(PREFIX,32); }
    if project && !action.starts_with("field_") {
        layout_advance(&mut t,OUTPUT,32);
        t.low(OUTPUT);
        t.push(&32u32.to_be_bytes());
        t.op(RETURN);
        return t.0;
    }
    if project {
        layout_word(&mut t,OUTPUT,if action == "field_first" { 0 } else { 64 });
        t.load(OUTPUT);
        t.op(ADD);
        t.assign(OUTPUT);
        layout_word(&mut t,OUTPUT,0);
        t.assign(SAVED);
        layout_advance(&mut t,OUTPUT,32);
    } else {
        t.number(DATA.into());
        t.assign(OUTPUT);
    }
    t.load(SAVED);
    t.assign(WIDTH);
    layout_advance(&mut t,SAVED,4);
    t.little(WIDTH);
    t.low(OUTPUT);
    t.low(WIDTH);
    t.op(DUP);
    t.low(TOP);
    t.low(SAVED);
    t.op(RETURN);
    t.0
}

fn layout_advance(t: &mut Tape, slot: u32, fixed: u32) {
    t.load(slot);
    t.number(fixed.into());
    t.op(ADD);
    t.assign(slot);
}

fn layout_padding(t: &mut Tape, slot: u32) {
    t.number(32);
    t.load(slot);
    t.number(32);
    t.op(MOD);
    t.op(SUB);
    t.number(32);
    t.op(MOD);
    t.assign(TEMP);
}

fn save_second_offset(t: &mut Tape) {
    layout_padding(t,WIDTH);
    t.load(TEMP);
    t.load(WIDTH);
    t.op(ADD);
    t.number(128);
    t.op(ADD);
    t.assign(SAVED);
}

fn runtime_pack_layout(action: &str) -> Vec<u8> {
    pack_with_offset_reuse(action, true)
}

pub(super) fn pack_with_offset_reuse(action: &str, reuse: bool) -> Vec<u8> {
    let mut t = Tape::default();
    let base = STREAM + 4;
    let table = base + 64;
    t.push(&records::pool());
    t.op(VALUE);
    t.number(table.into());
    t.push(&[0;(STREAM-INDEX) as usize]);
    t.push(&[0;4]);
    t.number(32);
    t.byte_word(287);
    t.byte_word(287);
    t.assign(COUNT);
    t.byte_word(286);
    t.assign(WIDTH);
    if reuse { save_second_offset(&mut t); }
    t.number(table.into());
    t.assign(CURSOR);
    let reserve = t.0.len() as u32;
    t.load(INDEX);
    t.load(COUNT);
    t.op(EQ);
    let ready = t.branch();
    t.number(0);
    layout_advance(&mut t,TOP,32);
    layout_advance(&mut t,INDEX,1);
    t.jump(reserve);
    t.mark(ready);
    t.number(0);
    t.assign(INDEX);
    let head = t.0.len() as u32;
    t.load(INDEX);
    t.load(COUNT);
    t.op(EQ);
    let done = t.branch();
    if action == "filtered" {
        layout_advance(&mut t,PREFIX,1);
        t.load(PREFIX);
        t.number(2);
        t.op(MOD);
        t.number(0);
        t.op(EQ);
        let selected = t.branch();
        t.jump(head);
        t.mark(selected);
        t.load(PREFIX);
        t.number(2);
        t.op(DIV);
        t.assign(INDEX);
    } else {
        layout_advance(&mut t,INDEX,1);
    }
    t.byte_word(285);
    t.load(INDEX);
    t.op(ADD);
    t.assign(OUTPUT);
    for (src, width) in [(None, WIDTH), (Some(7u128), OUTPUT)] {
        if let Some(start) = src { t.number(start); } else { t.load(INDEX); }
        t.load(width);
        t.op(ADD);
        t.number(257);
        t.op(LT);
        t.check();
    }
    t.load(TOP);
    t.number(table.into());
    t.op(SUB);
    t.low(CURSOR);
    t.push(&32u32.to_be_bytes());
    t.op(SWAP);
    t.low(TOP);
    t.push(&32u32.to_be_bytes());
    t.op(POP);
    layout_advance(&mut t,CURSOR,32);
    if !reuse { save_second_offset(&mut t); }
    t.number(96);
    t.load(INDEX);
    t.load(SAVED);
    layout_advance(&mut t,TOP,96);
    for width in [WIDTH,OUTPUT] {
        layout_padding(&mut t,width);
        t.load(width);
        if width == WIDTH { t.low(INDEX); } else { t.push(&7u32.to_be_bytes()); }
        t.low(width);
        t.op(DUP);
        t.push(&STREAM.to_be_bytes());
        t.low(TEMP);
        t.op(DUP);
        t.load(TOP);
        t.number(32);
        t.op(ADD);
        t.load(width);
        t.op(ADD);
        t.load(TEMP);
        t.op(ADD);
        t.assign(TOP);
    }
    t.jump(head);
    t.mark(done);
    t.load(TOP);
    t.number(base.into());
    t.op(SUB);
    t.assign(TEMP);
    match action {
        "hash" => {
            t.push(&base.to_be_bytes());
            t.low(TEMP);
            t.op(SHA3);
            t.low(TOP);
            t.push(&32u32.to_be_bytes());
            t.op(RETURN);
            return t.0;
        }
        "call" => {
            t.push(&[Address::with_last_byte(4).as_slice(), &[0;32]].concat());
            t.low(TEMP);
            t.op(CALL);
            t.check();
            t.low(TOP);
            t.push(&4u32.to_be_bytes());
            t.op(POP);
        }
        "reuse" => {
            t.number(0);
            t.load(TEMP);
            t.op(LT);
            t.check();
        }
        "snapshot" => {
            t.number(0);
            t.load(COUNT);
            t.op(LT);
            t.check();
            t.push(&base.to_be_bytes());
            t.low(TEMP);
            t.op(DUP);
            t.load(TOP);
            t.load(TEMP);
            t.op(ADD);
            t.assign(TOP);
            t.load(TOP);
            t.load(TEMP);
            t.op(SUB);
            t.load(COUNT);
            t.number(32);
            t.op(MUL);
            t.op(ADD);
            t.number(96);
            t.op(ADD);
            t.assign(CURSOR);
            t.number(250);
            t.low(CURSOR);
            t.push(&32u32.to_be_bytes());
            t.op(SWAP);
            t.low(TOP);
            t.push(&32u32.to_be_bytes());
            t.op(POP);
            t.load(TEMP);
            t.number(2);
            t.op(MUL);
            t.assign(TEMP);
        }
        _ => (),
    }
    t.little(TEMP);
    t.range(SWAP,STREAM,4);
    t.low(TOP);
    t.push(&4u32.to_be_bytes());
    t.op(POP);
    t.load(TEMP);
    t.number(4);
    t.op(ADD);
    t.assign(TEMP);
    t.push(&STREAM.to_be_bytes());
    t.low(TEMP);
    t.op(if action == "revert" { REVERT } else { RETURN });
    t.0
}

pub(super) fn runtime_layout_reference(pair: &Comparison) -> Option<Vec<u8>> {
    let pieces = pair.name.split('/').collect::<Vec<_>>();
    match pieces.as_slice() {
        ["layout","pack",action,_,_,_] => Some(runtime_pack_layout(action)),
        ["layout","decode",kind,action,_] => Some(runtime_decode_layout(kind,action)),
        ["layout","invalid",kind,_] => Some(runtime_decode_layout(kind,"paid")),
        _ => None,
    }
}
