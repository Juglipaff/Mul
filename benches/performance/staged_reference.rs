use super::*;

const RETURN: u8 = 2;
const SWAP: u8 = 9;
const SUB: u8 = 31;
const MUL: u8 = 32;
const DIV: u8 = 33;
const GT: u8 = 41;
const AND: u8 = 46;

const MODE: u32 = 0;
const TOP: u32 = 32;
const INPUT: u32 = 64;
const COUNT: u32 = 96;
const WIDTH: u32 = 128;
const MODULUS: u32 = 160;
const TRIM: u32 = 192;
const SEED: u32 = 224;
const ORIGIN: u32 = 256;
const CURSOR: u32 = 288;
const ID: u32 = 320;
const LENGTH: u32 = 352;
const OUTPUT: u32 = 384;
const TABLE: u32 = 416;
const SLOT: u32 = 448;
const PADDING: u32 = 480;
const SIZE: u32 = 512;
const BANK: u32 = 544;

fn load(t: &mut Tape, slot: u32) {
    t.range(DUP, slot, 32);
}

fn pointer(t: &mut Tape, slot: u32) {
    t.range(DUP, slot + 28, 4);
}

fn little(t: &mut Tape, slot: u32) {
    for i in 0..4 { t.range(DUP, slot + 31 - i, 1); }
}

fn discard(t: &mut Tape, size: u32) {
    pointer(t, TOP);
    t.push(&size.to_be_bytes());
    t.op(POP);
}

fn save(t: &mut Tape, slot: u32) {
    t.range(SWAP, slot, 32);
    discard(t, 32);
}

fn advance(t: &mut Tape, slot: u32, fixed: u32, variable: &[u32]) {
    load(t, slot);
    t.number(fixed.into());
    t.op(ADD);
    for &addend in variable {
        load(t, addend);
        t.op(ADD);
    }
    save(t, slot);
}

fn input(t: &mut Tape, lane: u32) {
    t.push(&[0; 31]);
    t.range(DUP, INPUT + 31 - lane, 1);
}

fn branch_if_equal(t: &mut Tape, slot: u32, value: u128) -> usize {
    load(t, slot);
    t.number(value);
    t.op(EQ);
    t.branch()
}

fn construct(t: &mut Tape, data: &[u8]) {
    let rows = BANK + u32::try_from(data.len()).unwrap();
    t.op(VALUE);
    input(t, 0);
    input(t, 1);
    load(t, WIDTH);
    t.number(1);
    t.op(ADD);
    input(t, 3);
    input(t, 4);
    input(t, 2);
    t.number(BANK.into());
    t.op(ADD);
    let mut state = word(rows.into());
    state.resize((BANK-CURSOR) as usize, 0);
    state.extend_from_slice(data);
    t.push(&state);
    t.number(rows.into());
    save(t, TOP);

    let head = t.0.len() as u32;
    load(t, ID);
    load(t, COUNT);
    t.op(EQ);
    let end = t.branch();
    advance(t, ID, 1, &[]);
    load(t, WIDTH);
    load(t, TRIM);
    load(t, ID);
    t.op(MUL);
    load(t, MODULUS);
    t.op(MOD);
    t.op(SUB);
    save(t, LENGTH);
    load(t, ORIGIN);
    load(t, LENGTH);
    t.op(ADD);
    t.number(rows.into());
    t.op(GT);
    let invalid = t.branch();
    load(t, SEED);
    load(t, ID);
    t.op(ADD);
    load(t, LENGTH);
    advance(t, TOP, 64, &[]);
    t.jump(head);
    t.mark(invalid);
    t.range(REVERT, 0, 0);
    t.mark(end);
}

fn abi_header(t: &mut Tape) {
    load(t, OUTPUT);
    t.number(68);
    t.op(ADD);
    save(t, TABLE);
    load(t, TABLE);
    save(t, SLOT);
    load(t, COUNT);
    t.number(32);
    t.op(MUL);
    save(t, SIZE);
    t.push(&[0; 4]);
    t.number(32);
    load(t, COUNT);
    pointer(t, CURSOR);
    pointer(t, SIZE);
    t.op(DUP);
    advance(t, TOP, 68, &[SIZE]);
}

fn abi_row(t: &mut Tape) {
    load(t, TOP);
    load(t, TABLE);
    t.op(SUB);
    pointer(t, SLOT);
    t.push(&32u32.to_be_bytes());
    t.op(SWAP);
    discard(t, 32);
    advance(t, SLOT, 32, &[]);
    t.number(0);
    load(t, LENGTH);
    t.op(SUB);
    t.number(31);
    t.op(AND);
    save(t, PADDING);
    load(t, ID);
    t.number(64);
    load(t, LENGTH);
    pointer(t, ORIGIN);
    pointer(t, LENGTH);
    t.op(DUP);
    t.push(&COUNT.to_be_bytes());
    pointer(t, PADDING);
    t.op(DUP);
    advance(t, TOP, 96, &[LENGTH, PADDING]);
}

fn native_row(t: &mut Tape) {
    load(t, LENGTH);
    t.number(36);
    t.op(ADD);
    save(t, SIZE);
    little(t, SIZE);
    load(t, ID);
    little(t, LENGTH);
    pointer(t, ORIGIN);
    pointer(t, LENGTH);
    t.op(DUP);
    advance(t, TOP, 40, &[LENGTH]);
}

fn finalize(t: &mut Tape, abi: bool) {
    load(t, TOP);
    save(t, OUTPUT);
    if abi {
        abi_header(t);
    } else {
        little(t, COUNT);
        advance(t, TOP, 4, &[]);
    }
    let head = t.0.len() as u32;
    load(t, CURSOR);
    load(t, OUTPUT);
    t.op(EQ);
    let end = t.branch();
    pointer(t, CURSOR);
    t.push(&64u32.to_be_bytes());
    t.op(DUP);
    t.range(SWAP, ID, 64);
    discard(t, 64);
    advance(t, CURSOR, 64, &[]);
    if abi { abi_row(t); } else { native_row(t); }
    t.jump(head);
    t.mark(end);
    load(t, TOP);
    load(t, OUTPUT);
    t.op(SUB);
    save(t, SIZE);
    if abi {
        load(t, SIZE);
        t.number(4);
        t.op(SUB);
        save(t, LENGTH);
        little(t, LENGTH);
        pointer(t, OUTPUT);
        t.push(&4u32.to_be_bytes());
        t.op(SWAP);
    }
    pointer(t, OUTPUT);
    pointer(t, SIZE);
    t.op(RETURN);
}

fn literal_exit(t: &mut Tape, fallback: &[u8]) {
    let framed = frame(fallback);
    t.push(&framed);
    pointer(t, TOP);
    t.push(&(framed.len() as u32).to_be_bytes());
    t.op(RETURN);
}

pub(super) fn program(form: Switch, data: &[u8], fallback: &[u8]) -> Vec<u8> {
    let mut t = Tape::default();
    t.op(VALUE);
    if matches!(form, Switch::Sparse) {
        t.number(1 << 48);
        t.op(DIV);
        t.number(255);
        t.op(AND);
    } else {
        t.number(48);
        t.op(SHR);
    }
    t.number(INPUT.into());
    let literal = branch_if_equal(&mut t, MODE, 0);
    construct(&mut t, data);
    let (encoded, native) = match form {
        Switch::Shifted => (branch_if_equal(&mut t, MODE, 2), branch_if_equal(&mut t, MODE, 3)),
        Switch::Helper => (branch_if_equal(&mut t, MODE, 17), branch_if_equal(&mut t, MODE, 23)),
        Switch::EarlyExit | Switch::Sparse => {
            let (raw, abi) = if matches!(form, Switch::Sparse) { (9, 21) } else { (3, 2) };
            let first = branch_if_equal(&mut t, MODE, raw);
            (branch_if_equal(&mut t, MODE, abi), first)
        }
    };
    t.mark(literal);
    literal_exit(&mut t, fallback);
    t.mark(encoded);
    finalize(&mut t, true);
    t.mark(native);
    finalize(&mut t, false);
    t.0
}

pub(super) fn standalone(stage: &str, data: &[u8], fallback: &[u8]) -> Vec<u8> {
    let mut t = Tape::default();
    if stage == "literal" {
        t.push(&frame(fallback));
        return t.finish(0, fallback.len() as u32 + 4);
    }
    t.push(&[0; INPUT as usize]);
    construct(&mut t, data);
    match stage {
        "construct" => literal_exit(&mut t, fallback),
        "finalize" => finalize(&mut t, true),
        "native" => finalize(&mut t, false),
        _ => unreachable!(),
    }
    t.0
}
