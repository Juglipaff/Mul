use super::{Action, REQUEST, SERVICE, Shape, Tape, frame, hand::TOP, send};

const RETURN: u8 = 2;
const REVERT: u8 = 3;
const DUP: u8 = 8;
const SWAP: u8 = 9;
const POP: u8 = 10;
const VALUE: u8 = 22;
const ADD: u8 = 30;
const SUB: u8 = 31;
const MUL: u8 = 32;
const EQ: u8 = 40;
const GT: u8 = 41;
const LT: u8 = 43;
const AND: u8 = 46;
const SHL: u8 = 49;

const SIZE: u32 = 32;
const CURSOR: u32 = 64;
const COUNT: u32 = 96;
const GROUPS: Table = Table { base: 128, slot: 160, stop: 192 };
const ROWS: Table = Table { base: 224, slot: 256, stop: TOP + 32 };
const HEAD: u32 = TOP + 64;
const WIDTH: u32 = HEAD + 64;
const TEMP: u32 = WIDTH + 32;
const RESULT: u32 = TEMP + 32;
const SELECTED: u32 = RESULT + 32;
const LENGTH: u32 = SELECTED + 32;
const DATA: u32 = LENGTH + 36;

#[derive(Clone, Copy)]
struct Table {
    base: u32,
    slot: u32,
    stop: u32,
}

fn read(t: &mut Tape, pointer: u32, bytes: u32) {
    t.low(pointer);
    t.push(&bytes.to_be_bytes());
    t.op(DUP);
}

fn advance(t: &mut Tape, slot: u32, bytes: u32) {
    t.load(slot);
    t.number(bytes.into());
    t.op(ADD);
    t.assign(slot);
}

fn fits(t: &mut Tape, start: u32, size: u32) {
    t.load(start);
    if size != 0 {
        t.number(size.into());
        t.op(ADD);
    }
    t.load(TOP);
    t.number(1);
    t.op(ADD);
    t.op(LT);
    t.check();
}

fn bounded(t: &mut Tape, slot: u32) {
    t.load(slot);
    t.number(1u128 << 32);
    t.op(LT);
    t.check();
}

impl Table {
    fn enter(self, t: &mut Tape, fixed: bool) {
        if fixed {
            t.number(2);
        } else {
            fits(t, CURSOR, 32);
            read(t, CURSOR, 32);
        }
        t.assign(COUNT);
        if !fixed {
            bounded(t, COUNT);
            advance(t, CURSOR, 32);
        }
        t.load(CURSOR);
        t.assign(self.base);
        t.load(CURSOR);
        t.assign(self.slot);
        t.load(COUNT);
        t.number(32);
        t.op(MUL);
        t.load(CURSOR);
        t.op(ADD);
        t.assign(self.stop);
        fits(t, self.stop, 0);
        t.load(self.stop);
        t.assign(CURSOR);
    }

    fn walk(self, t: &mut Tape, body: impl FnOnce(&mut Tape)) {
        let head = t.0.len() as u32;
        t.load(self.slot);
        t.load(self.stop);
        t.op(EQ);
        let done = t.branch();
        read(t, self.slot, 32);
        t.load(CURSOR);
        t.load(self.base);
        t.op(SUB);
        t.op(EQ);
        t.check();
        body(t);
        advance(t, self.slot, 32);
        t.jump(head);
        t.mark(done);
    }
}

fn row(t: &mut Tape, id: u32) {
    fits(t, CURSOR, 96);
    read(t, CURSOR, 96);
    t.range(SWAP, HEAD, 96);
    t.low(TOP);
    t.push(&96u32.to_be_bytes());
    t.op(POP);
    t.expect(HEAD + 32 - id, 64);
    t.load(HEAD + id);
    t.number(256);
    t.op(LT);
    t.check();
    bounded(t, WIDTH);
    t.load(WIDTH);
    t.number(31);
    t.op(ADD);
    t.push(&[&[255;31][..], &[224]].concat());
    t.op(AND);
    t.load(CURSOR);
    t.op(ADD);
    t.number(96);
    t.op(ADD);
    t.assign(CURSOR);
    fits(t, CURSOR, 0);
    t.load(WIDTH);
    t.number(31);
    t.op(AND);
    t.number(0);
    t.op(EQ);
    let aligned = t.branch();
    t.load(CURSOR);
    t.number(32);
    t.op(SUB);
    t.assign(TEMP);
    read(t, TEMP, 32);
    t.load(WIDTH);
    t.number(31);
    t.op(AND);
    t.number(8);
    t.op(MUL);
    t.op(SHL);
    t.number(0);
    t.op(EQ);
    t.check();
    t.mark(aligned);
}

fn skip_unselected(t: &mut Tape, slot: u32) -> usize {
    t.push(&[0; 31]);
    t.load(GROUPS.slot);
    t.number(slot.into());
    t.op(EQ);
    t.number(0);
    t.op(EQ);
    t.branch()
}

fn rows(t: &mut Tape, fixed: bool, group: Option<u32>, action: Action, id: u32) {
    ROWS.enter(t, fixed);
    let project = matches!(action, Action::Field | Action::Memo | Action::Both | Action::Edit);
    let sum = action == Action::Iterate;
    if project || sum {
        let skip = group.map(|slot| skip_unselected(t, slot));
        t.load(ROWS.base);
        t.assign(SELECTED);
        if project {
            t.load(COUNT);
            t.assign(LENGTH);
        }
        if let Some(other) = skip { t.mark(other); }
    }
    ROWS.walk(t, |t| {
        row(t, id);
        if sum {
            let skip = group.map(|slot| skip_unselected(t, slot));
            t.load(RESULT);
            t.load(HEAD + id);
            t.op(ADD);
            t.load(WIDTH);
            t.op(ADD);
            t.assign(RESULT);
            if let Some(other) = skip { t.mark(other); }
        }
    });
}

fn framed(t: &mut Tape, fixed: Option<u32>, width: u32) {
    let address = |t: &mut Tape| {
        if let Some(offset) = fixed { t.push(&offset.to_be_bytes()); } else { t.low(CURSOR); }
    };
    t.little(width);
    address(t);
    t.push(&4u32.to_be_bytes());
    t.op(SWAP);
    t.load(width);
    t.number(4);
    t.op(ADD);
    t.range(SWAP, width, 32);
    address(t);
    t.low(width);
    t.op(RETURN);
}

fn projection(t: &mut Tape, action: Action, id: u32) {
    t.op(VALUE);
    t.load(LENGTH);
    t.op(LT);
    t.check();
    t.op(VALUE);
    t.number(32);
    t.op(MUL);
    t.load(SELECTED);
    t.op(ADD);
    t.assign(TEMP);
    read(t, TEMP, 32);
    t.load(SELECTED);
    t.op(ADD);
    t.assign(CURSOR);
    if matches!(action, Action::Memo | Action::Both) {
        t.load(CURSOR);
        t.number(64);
        t.op(ADD);
        t.assign(TEMP);
        read(t, TEMP, 32);
        t.assign(WIDTH);
    }
    if action == Action::Memo {
        advance(t, CURSOR, 92);
        framed(t, None, WIDTH);
        return;
    }
    if id != 0 { advance(t, CURSOR, id); }
    match action {
        Action::Field => {
            t.low(CURSOR);
            t.push(&32u32.to_be_bytes());
            t.op(RETURN);
        }
        Action::Both => {
            read(t, CURSOR, 32);
            t.load(WIDTH);
            t.op(ADD);
            t.range(SWAP, RESULT, 32);
            t.range(RETURN, RESULT, 32);
        }
        Action::Edit => {
            read(t, CURSOR, 32);
            t.number(255);
            t.op(LT);
            t.check();
            read(t, CURSOR, 32);
            t.number(1);
            t.op(ADD);
            t.low(CURSOR);
            t.push(&32u32.to_be_bytes());
            t.op(SWAP);
            framed(t, Some(DATA-4), SIZE);
        }
        _ => unreachable!(),
    }
}

pub(super) fn program(shape: Shape, bytes_first: bool, action: Action) -> Vec<u8> {
    let mut t = Tape::default();
    let failure = frame(b"upstream");
    let start = if action == Action::Forward { SIZE + 36 } else { DATA };
    let mut prefix = vec![0; start as usize];
    prefix[..failure.len()].copy_from_slice(&failure);
    t.push(&prefix);
    send(&mut t, SERVICE, 0, REQUEST);
    let ok = t.branch();
    t.range(REVERT, 0, failure.len() as u32);
    t.mark(ok);
    t.range(SWAP, SIZE+28, 4);
    if action == Action::Forward {
        framed(&mut t, Some(start-4), SIZE);
        return t.0;
    }
    t.load(SIZE);
    t.number(DATA.into());
    t.op(ADD);
    t.range(SWAP, TOP, 32);
    t.low(TOP);
    t.push(&36u32.to_be_bytes());
    t.op(POP);
    t.load(SIZE);
    t.number(31);
    t.op(GT);
    t.check();
    t.expect(DATA, 32);
    t.number((DATA+32).into());
    t.assign(CURSOR);
    let id = if bytes_first { 32 } else { 0 };
    match shape {
        Shape::List | Shape::Fixed => rows(&mut t, shape == Shape::Fixed, None, action, id),
        _ => {
            let fixed = shape == Shape::FixedGroups;
            GROUPS.enter(&mut t, fixed);
            let slot = match shape {
                Shape::Groups => DATA + 96,
                Shape::FixedRows | Shape::FixedGroups => DATA + 64,
                _ => unreachable!(),
            };
            GROUPS.walk(&mut t, |t| rows(t, shape == Shape::FixedRows, Some(slot), action, id));
        }
    }
    t.load(CURSOR);
    t.load(TOP);
    t.op(EQ);
    t.check();
    match action {
        Action::Validate | Action::Encode => framed(&mut t, Some(DATA-4), SIZE),
        Action::Iterate => {
            t.load(SELECTED);
            t.number(0);
            t.op(GT);
            t.check();
            t.range(RETURN, RESULT, 32);
        }
        _ => projection(&mut t, action, id),
    }
    t.0
}
