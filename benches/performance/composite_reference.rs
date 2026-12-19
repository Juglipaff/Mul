fn square_totals() -> Vec<u8> {
    let mut t = Tape::default();
    t.op(VALUE);
    t.number(0);
    t.number(0);
    let head = t.0.len() as u32;
    t.load(0);
    t.number(0);
    t.op(EQ);
    let done = t.branch();
    t.load(32);
    t.load(0);
    t.op(ADD);
    t.load(64);
    t.load(0);
    t.load(0);
    t.op(MUL);
    t.op(ADD);
    t.range(SWAP,32,64);
    t.range(POP,96,64);
    t.load(0);
    t.number(1);
    t.op(SUB);
    t.range(SWAP,0,32);
    t.range(POP,96,32);
    t.jump(head);
    t.mark(done);
    t.load(32);
    t.number(1_000_000);
    t.op(MUL);
    t.op(ADD);
    t.finish(64,32)
}

fn live_rotation() -> Vec<u8> {
    let mut t = Tape::default();
    t.op(VALUE);
    for offset in [31,29,28,27] { t.byte_word(offset); }
    let head = t.0.len() as u32;
    t.load(32);
    t.byte_word(30);
    t.op(LT);
    let step = t.branch();
    t.push(&[0;28]);
    for offset in [95,127,159,26] { t.range(DUP,offset,1); }
    t.range(RETURN,160,32);
    t.mark(step);
    t.load(32);
    t.number(1);
    t.op(ADD);
    t.range(DUP,96,64);
    t.load(64);
    t.range(SWAP,32,128);
    t.range(POP,160,128);
    t.jump(head);
    t.0
}

fn composite_tape() -> Tape {
    let mut t = Tape::default();
    t.push(&[0x71;65]);
    t.push(&[0;191]);
    t.op(VALUE);
    t.number(STREAM.into());
    t.push(&[0;(STREAM-INDEX) as usize]);
    t
}

fn edited_snapshot(array: bool) -> Vec<u8> {
    let mut t = composite_tape();
    t.load(256);
    t.number(66);
    t.op(LT);
    t.check();
    t.load(256);
    t.assign(WIDTH);
    t.load(WIDTH);
    t.number(36);
    t.op(ADD);
    t.assign(COUNT);
    t.load(WIDTH);
    t.number(if array { 171 } else { 81 });
    t.op(ADD);
    t.assign(TEMP);
    t.load(TEMP);
    t.number(4);
    t.op(ADD);
    t.assign(PREFIX);
    let constant_row = |t: &mut Tape, id, memo| {
        t.push(&37u32.to_le_bytes());
        t.number(id);
        t.push(&1u32.to_le_bytes());
        t.push(&[memo]);
    };
    t.little(TEMP);
    if array { t.push(&2u32.to_le_bytes()); }
    constant_row(&mut t, 1, 0xaa);
    if array {
        constant_row(&mut t, 2, 0xbb);
        t.push(&2u32.to_le_bytes());
    }
    t.little(COUNT);
    t.number(1);
    t.little(WIDTH);
    t.push(&0u32.to_be_bytes());
    t.low(WIDTH);
    t.op(DUP);
    if array { constant_row(&mut t, 2, 0xbb); }
    t.push(&STREAM.to_be_bytes());
    t.low(PREFIX);
    t.op(RETURN);
    t.0
}

fn selected_memo(t: &mut Tape) -> (u32, usize) {
    t.number(0);
    t.assign(INDEX);
    let head = t.0.len() as u32;
    t.load(INDEX);
    t.byte_word(286);
    t.op(ADD);
    t.assign(INDEX);
    t.byte_word(287);
    t.load(INDEX);
    t.op(LT);
    let done = t.branch();
    t.load(INDEX);
    t.number(17);
    t.op(MUL);
    t.byte_word(285);
    t.number(1);
    t.op(ADD);
    t.op(MOD);
    t.assign(WIDTH);
    (head, done)
}

fn echoed_rows() -> Vec<u8> {
    let mut t = composite_tape();
    t.number(0);
    t.byte_word(286);
    t.op(LT);
    t.check();
    t.byte_word(285);
    t.number(66);
    t.op(LT);
    t.check();
    t.byte_word(287);
    t.byte_word(286);
    t.op(DIV);
    t.assign(COUNT);
    t.load(COUNT);
    t.number(2);
    t.op(DIV);
    t.assign(SAVED);
    let (head, done) = selected_memo(&mut t);
    t.push(&0u32.to_be_bytes());
    t.low(WIDTH);
    t.op(DUP);
    t.add_width(TOP,0);
    t.push(&[Address::with_last_byte(4).as_slice(), &[0;32]].concat());
    t.low(WIDTH);
    t.op(CALL);
    t.check();
    t.low(TOP);
    t.push(&4u32.to_be_bytes());
    t.op(POP);
    t.jump(head);
    t.mark(done);
    t.load(TOP);
    t.assign(OUTPUT);
    t.number(STREAM.into());
    t.assign(CURSOR);
    t.push(&[0;4]);
    t.little(COUNT);
    t.load(TOP);
    t.number(8);
    t.op(ADD);
    t.assign(TOP);
    let (head, done) = selected_memo(&mut t);
    t.load(WIDTH);
    t.number(36);
    t.op(ADD);
    t.assign(TEMP);
    t.little(TEMP);
    t.load(INDEX);
    t.little(WIDTH);
    t.low(CURSOR);
    t.low(WIDTH);
    t.op(DUP);
    t.add_width(TOP,40);
    t.add_width(CURSOR,0);
    t.load(INDEX);
    t.load(SAVED);
    t.byte_word(286);
    t.op(MUL);
    t.op(EQ);
    let save = t.branch();
    t.jump(head);
    t.mark(save);
    t.load(TOP);
    t.load(OUTPUT);
    t.op(SUB);
    t.number(8);
    t.op(SUB);
    t.assign(PREFIX);
    t.jump(head);
    t.mark(done);
    t.load(OUTPUT);
    t.number(STREAM.into());
    t.op(SUB);
    t.assign(WIDTH);
    t.load(OUTPUT);
    t.number(8);
    t.op(ADD);
    t.assign(CURSOR);
    t.little(SAVED);
    t.low(CURSOR);
    t.low(PREFIX);
    t.op(DUP);
    t.little(WIDTH);
    t.push(&STREAM.to_be_bytes());
    t.low(WIDTH);
    t.op(DUP);
    t.load(TOP);
    t.load(PREFIX);
    t.op(ADD);
    t.load(WIDTH);
    t.op(ADD);
    t.number(8);
    t.op(ADD);
    t.assign(TOP);
    t.load(TOP);
    t.load(OUTPUT);
    t.op(SUB);
    t.number(4);
    t.op(SUB);
    t.assign(TEMP);
    t.little(TEMP);
    t.low(OUTPUT);
    t.push(&4u32.to_be_bytes());
    t.op(SWAP);
    t.load(TEMP);
    t.number(4);
    t.op(ADD);
    t.range(SWAP,TEMP,32);
    t.low(OUTPUT);
    t.low(TEMP);
    t.op(RETURN);
    t.0
}

pub(super) fn composite_reference(_env: &Env, pair: &Comparison) -> Option<(Vec<u8>,Vec<u8>)> {
    let pool = || Token::Bytes(vec![0x71;65]);
    if pair.name.starts_with("reduction/squares/") {
        Some((square_totals(), selector("squareTotals()")))
    } else if pair.name.starts_with("reduction/live_rotation/") {
        Some((live_rotation(), selector("liveRotation()")))
    } else if pair.name.starts_with("growth_control/helper_echo/") {
        Some((echoed_rows(), abi("echoedRows(bytes)", &[pool()])))
    } else if pair.name.starts_with("growth_control/memo/") || pair.name.starts_with("growth_control/element/") {
        let array = pair.name.starts_with("growth_control/element/");
        Some((edited_snapshot(array), abi("editedSnapshot(bytes,bool)", &[pool(), Token::Bool(array)])))
    } else {
        None
    }
}
