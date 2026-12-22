const MOD: u8 = 35;
const LT: u8 = 43;
const SHL: u8 = 49;
const SHR: u8 = 50;

impl Tape {
    pub(crate) fn check(&mut self) {
        let pass = self.branch();
        self.range(REVERT, 0, 0);
        self.mark(pass);
    }

    pub(crate) fn expect(&mut self, pos: u32, n: u32) {
        self.range(DUP, pos, 32);
        self.number(n.into());
        self.op(EQ);
        self.check();
    }

    pub(crate) fn check_tail(&mut self, pos: u32, size: u32) -> u32 {
        self.expect(pos, size);
        let end = pos + 32 + size.div_ceil(32) * 32;
        if size % 32 != 0 {
            self.range(DUP, end - 32, 32);
            self.number((size % 32 * 8).into());
            self.op(SHL);
            self.number(0);
            self.op(EQ);
            self.check();
        }
        end
    }

    fn pointer(&mut self, top: u32) {
        self.range(SWAP, 0, 32);
        self.range(POP, top, 32);
        self.range(DUP, 28, 4);
    }

    fn byte_word(&mut self, offset: u32) {
        self.push(&[0; 31]);
        self.range(DUP, offset, 1);
    }
}

fn validated(raw: &[u8], widths: &[u32], note: Option<u32>, mode: u8) -> Tape {
    let mut t = Tape::default();
    let n = raw.len() as u32;
    t.number(0);
    t.push(&n.to_le_bytes());
    t.push(raw);
    t.push(&[Address::with_last_byte(4).as_slice(), &[0; 32], &n.to_be_bytes()].concat());
    t.op(CALL);
    t.check();
    if mode != 0 {
        let size = 64 + widths.iter().map(|w| 160 + w.div_ceil(32)*32).sum::<u32>()
            + note.map_or(0, |w| 96 + w.div_ceil(32)*32);
        t.push(&[0; 28]);
        t.range(DUP, 36 + n, 4);
        t.number(size.into());
        t.op(EQ);
        t.check();
    }
    t.range(POP, 36 + n, 4);
    if mode == 0 { return t; }
    t.expect(36, 32);
    let count = widths.len() as u32;
    let table = if note.is_some() { t.expect(68, 64); 164 } else { 100 };
    t.expect(table - 32, count);
    let mut pos = table + 32 * count;
    for (i, &size) in widths.iter().enumerate() {
        t.expect(table + 32 * i as u32, pos - table);
        t.range(DUP, pos, 32);
        t.number(160);
        t.op(SHR);
        t.number(0);
        t.op(EQ);
        t.check();
        t.expect(pos + 64, 96);
        if mode == 4 {
            t.range(DUP, pos + 32, 32);
            t.number(1);
            t.op(ADD);
            t.range(SWAP, pos + 32, 32);
            t.range(POP, 36 + n, 32);
        }
        pos = t.check_tail(pos + 96, size);
    }
    if let Some(len) = note {
        t.expect(100, pos - 68);
        t.check_tail(pos, len);
    }
    t
}

pub fn decode_records(raw: &[u8], widths: &[u32], note: Option<u32>, mode: u8) -> Vec<u8> {
    let mut t = validated(raw, widths, note, mode);
    let n = raw.len() as u32;
    let pos = 36+n;
    let count = widths.len() as u32;
    let table: u32 = if note.is_some() { 164 } else { 100 };
    if mode == 5 {
        t.op(VALUE);
        t.number(8);
        t.op(SHR);
        t.number(2);
        t.op(ADD);
        return t.finish(pos, 32);
    }
    if mode == 2 {
        t.op(VALUE);
        t.number(8);
        t.op(SHR);
        t.range(DUP, pos, 32);
        t.number(count.into());
        t.op(LT);
        t.check();
        t.number(32);
        t.op(MUL);
        t.number(table.into());
        t.op(ADD);
        t.pointer(pos);
        t.push(&32u32.to_be_bytes());
        t.op(DUP);
        t.number((table + 32).into());
        t.op(ADD);
        t.pointer(pos);
        t.push(&32u32.to_be_bytes());
        t.op(RETURN);
        return t.0;
    }
    t.finish(32, n + 4)
}

fn consume(mut t: Tape, book: Address, base: u32, n: u32, mode: u8) -> Vec<u8> {
    match mode {
        0 => t.finish(base - 4, n + 4),
        1 => {
            t.range(REVERT, base - 4, n + 4);
            t.0
        }
        2 => {
            t.range(SHA3, base, n);
            t.finish(base + n, 32)
        }
        3 => {
            t.push(&[book.as_slice(), &[0; 32], &n.to_be_bytes()].concat());
            t.op(CALL);
            let ok = t.branch();
            t.push(&100u32.to_le_bytes());
            t.range(SWAP, base - 4, 4);
            t.range(REVERT, base - 4, 104);
            t.mark(ok);
            t.finish(base, 32)
        }
        _ => unreachable!(),
    }
}

pub fn prepared(book: Address, data: &[u8], mode: u8) -> Vec<u8> {
    let mut t = Tape::default();
    t.push(&(data.len() as u32).to_le_bytes());
    t.push(data);
    consume(t, book, 4, data.len() as u32, mode)
}

pub fn orders(book: Address, pool: &[u8], rows: &[(u32,u32)], mode: u8, reject: bool) -> Vec<u8> {
    let mut t = Tape::default();
    t.push(pool);
    t.op(VALUE);
    let n = 68 + rows.iter().map(|(_, w)| 160 + w.div_ceil(32)*32).sum::<u32>();
    t.push(&n.to_le_bytes());
    t.push(&abi("submitBatch((address,uint256,bytes)[])", &[num(32), num(rows.len() as u128)]));
    let mut offset = rows.len() as u32 * 32;
    for (_, w) in rows {
        t.number(offset.into());
        offset += 128 + w.div_ceil(32)*32;
    }
    let mut pos = 292 + 68 + rows.len() as u32 * 32;
    for &(i, w) in rows {
        t.address(ADDRESS);
        t.byte_word(283);
        t.number(i.into());
        t.op(ADD);
        if reject {
            t.byte_word(282);
            t.number(i.into());
            t.op(EQ);
            let bad = t.branch();
            t.push(&[1]);
            let skip = t.branch();
            t.mark(bad);
            t.range(POP, pos + 32, 32);
            t.number(0);
            t.mark(skip);
        }
        t.number(96);
        t.byte_word(286);
        t.byte_word(284);
        t.number(i.into());
        t.op(MUL);
        t.byte_word(286);
        t.number(1);
        t.op(ADD);
        t.op(MOD);
        t.op(SUB);
        t.push(&[0; 3]);
        t.range(DUP, 285, 1);
        t.range(DUP, pos + 124, 4);
        t.op(DUP);
        let padded = w.div_ceil(32)*32;
        if padded > w { t.push(&vec![0; (padded - w) as usize]); }
        pos += 128 + padded;
    }
    consume(t, book, 292, n, mode)
}

pub fn rotated(bank: &[Vec<u8>], widths: &[u32], hash: bool) -> Vec<u8> {
    let mut t = Tape::default();
    t.number(0);
    let stride = bank.iter().map(Vec::len).max().unwrap().next_multiple_of(32) as u32 + 32;
    for data in bank {
        let mut block = word(data.len() as u128);
        block.extend(data);
        block.resize(stride as usize, 0);
        t.push(&block);
    }
    let base = 36 + stride * bank.len() as u32;
    let n = 64 + widths.iter().map(|w| 128 + w.div_ceil(32)*32).sum::<u32>();
    t.push(&n.to_le_bytes());
    t.number(32);
    t.number(widths.len() as u128);
    let mut offset = 32 * widths.len() as u32;
    for w in widths {
        t.number(offset.into());
        offset += 96 + w.div_ceil(32)*32;
    }
    let mut pos = base + 64 + widths.len() as u32 * 32;
    for (i, w) in widths.iter().enumerate() {
        t.op(VALUE);
        t.number(8);
        t.op(SHR);
        t.number(i as u128);
        t.op(ADD);
        t.number(64);
        t.range(DUP, pos, 32);
        t.number(bank.len() as u128);
        t.op(MOD);
        t.number(stride.into());
        t.op(MUL);
        t.number(32);
        t.op(ADD);
        t.pointer(pos + 64);
        let tail = 32 + w.div_ceil(32)*32;
        t.push(&tail.to_be_bytes());
        t.op(DUP);
        pos += 64 + tail;
    }
    consume(t, Address::ZERO, base, n, if hash { 2 } else { 0 })
}

pub fn edit_records(raw: &[u8], widths: &[u32], mode: u32, arg: u32) -> Vec<u8> {
    let mut t = validated(raw, widths, None, 1);
    let start = 36 + raw.len() as u32;
    let n = widths.len() as u32;
    let mut cursor = 100 + 32*n;
    let rows: Vec<_> = widths.iter().map(|&w| {
        let row = cursor;
        cursor += 128 + w.div_ceil(32)*32;
        (row,w)
    }).collect();
    match mode {
        0 => t.op(VALUE),
        1 => t.range(DUP,68,32),
        2 => {
            t.number(0);
            for &(row,_) in &rows {
                t.range(DUP,row+32,32);
                t.op(ADD);
                t.range(DUP,row+96,32);
                t.op(ADD);
            }
        }
        3 | 4 => {
            if mode == 4 {
                let amount = rows[arg as usize].0+32;
                t.range(DUP,amount,32);
                t.number(1);
                t.op(ADD);
                t.range(SWAP,amount,32);
            }
            return t.finish(32,start-32);
        }
        5 | 6 => {
            let mut size = 4;
            if mode == 6 { t.push(&[0;4]); }
            t.push(&(if mode == 5 { n*2 } else { n }).to_le_bytes());
            for pass in 0..2 {
                let mut count = n;
                if pass == 1 {
                    if mode == 5 {
                        for i in 0..arg {
                            let field = rows[(i%n) as usize].0+32;
                            t.range(DUP,field,32);
                            t.number(i.into());
                            t.op(ADD);
                            t.range(SWAP,field,32);
                            t.range(POP,start+size,32);
                        }
                    } else {
                        count -= arg;
                        t.push(&(count+1).to_le_bytes());
                        size += 4;
                    }
                }
                for &(row,w) in &rows[..count as usize] {
                    t.push(&(56+w).to_le_bytes());
                    t.range(DUP,row+12,52);
                    t.push(&w.to_le_bytes());
                    if w > 0 { t.range(DUP,row+128,w); }
                    size += 60+w;
                }
            }
            if mode == 6 {
                t.push(&88u32.to_le_bytes());
                t.op(ADDRESS);
                t.number(0);
                for &(row,_) in &rows[(n-arg) as usize..] {
                    t.range(DUP,row+32,32);
                    t.op(ADD);
                }
                t.push(&32u32.to_le_bytes());
                t.op(VALUE);
                size += 92;
                t.push(&size.to_le_bytes());
                t.range(SWAP,start,4);
                size += 4;
            }
            return t.finish(start,size);
        }
        _ => unreachable!(),
    }
    t.finish(start,32)
}

pub(crate) const TOP: u32 = 288;
const INDEX: u32 = 320;
const WIDTH: u32 = 352;
const COUNT: u32 = 384;
const SAVED: u32 = 416;
const OUTPUT: u32 = 448;
const CURSOR: u32 = 480;
const PREFIX: u32 = 512;
const TEMP: u32 = 544;
const STREAM: u32 = 576;

impl Tape {
    pub(crate) fn load(&mut self, slot: u32) { self.range(DUP,slot,32); }

    pub(crate) fn low(&mut self, slot: u32) { self.range(DUP,slot+28,4); }

    pub(crate) fn assign(&mut self, slot: u32) {
        self.range(SWAP,slot,32);
        self.low(TOP);
        self.push(&32u32.to_be_bytes());
        self.op(POP);
    }

    pub(crate) fn little(&mut self, slot: u32) {
        for i in 0..4 { self.range(DUP,slot+31-i,1); }
    }

    fn add_width(&mut self, slot: u32, fixed: u32) {
        self.load(slot);
        self.load(WIDTH);
        self.op(ADD);
        if fixed > 0 { self.number(fixed.into()); self.op(ADD); }
        self.assign(slot);
    }

    fn memo_width(&mut self, index: Option<u32>) {
        self.byte_word(286);
        self.byte_word(284);
        if let Some(i) = index { self.number(i.into()); } else { self.load(INDEX); }
        self.op(MUL);
        self.byte_word(286);
        self.number(1);
        self.op(ADD);
        self.op(MOD);
        self.op(SUB);
    }

    fn next_selected(&mut self) -> (u32,usize) {
        self.number(0);
        self.assign(INDEX);
        let head = self.0.len() as u32;
        self.load(INDEX);
        self.byte_word(282);
        self.op(ADD);
        self.assign(INDEX);
        self.byte_word(287);
        self.load(INDEX);
        self.op(LT);
        let end = self.branch();
        self.memo_width(None);
        self.assign(WIDTH);
        (head,end)
    }
}

pub fn runtime_growth(pool: &[u8], echo: bool) -> Vec<u8> {
    assert_eq!(pool.len(),256);
    let mut t = Tape::default();
    t.push(pool);
    t.op(VALUE);
    t.number(STREAM.into());
    t.push(&[0; (STREAM-INDEX) as usize]);
    t.number(0);
    t.byte_word(282);
    t.op(LT);
    t.check();
    t.byte_word(287);
    t.byte_word(282);
    t.op(DIV);
    t.assign(COUNT);
    t.load(COUNT);
    t.number(2);
    t.op(DIV);
    t.assign(SAVED);
    let (head,end) = t.next_selected();
    t.push(&[0;3]);
    t.range(DUP,285,1);
    t.low(WIDTH);
    t.op(DUP);
    t.add_width(TOP,0);
    if echo {
        t.push(&[Address::with_last_byte(4).as_slice(), &[0;32]].concat());
        t.low(WIDTH);
        t.op(CALL);
        t.check();
        t.low(TOP);
        t.push(&4u32.to_be_bytes());
        t.op(POP);
    }
    t.jump(head);
    t.mark(end);
    t.load(TOP);
    t.assign(OUTPUT);
    t.load(TOP);
    t.number(STREAM.into());
    t.op(SUB);
    t.assign(TEMP);
    t.byte_word(281);
    t.number(0);
    t.op(EQ);
    let full = t.branch();
    t.load(COUNT);
    t.load(SAVED);
    t.op(ADD);
    t.load(TEMP);
    t.op(ADD);
    t.low(TOP);
    t.push(&32u32.to_be_bytes());
    t.op(RETURN);
    t.mark(full);
    t.number(STREAM.into());
    t.assign(CURSOR);
    t.push(&[0;4]);
    t.little(COUNT);
    t.load(TOP);
    t.number(8);
    t.op(ADD);
    t.assign(TOP);
    let (head,end) = t.next_selected();
    t.load(WIDTH);
    t.number(56);
    t.op(ADD);
    t.assign(TEMP);
    t.little(TEMP);
    t.op(ADDRESS);
    t.byte_word(283);
    t.load(INDEX);
    t.op(ADD);
    t.load(WIDTH);
    t.op(ADD);
    t.little(WIDTH);
    t.low(CURSOR);
    t.low(WIDTH);
    t.op(DUP);
    t.add_width(TOP,60);
    t.add_width(CURSOR,0);
    t.load(INDEX);
    t.load(SAVED);
    t.byte_word(282);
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
    t.mark(end);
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

pub fn growth(pool: &[u8], rows: &[(u32,u32)], saved: usize, echo: bool, scalar: bool) -> Vec<u8> {
    let mut t = Tape::default();
    t.push(pool);
    t.op(VALUE);
    if scalar {
        t.number((rows.len()+saved) as u128);
        for &(i,w) in rows {
            t.memo_width(Some(i));
            t.op(ADD);
            if echo {
                t.push(&[0;3]);
                t.range(DUP,285,1);
                t.push(&w.to_be_bytes());
                t.op(DUP);
                t.invoke(Address::with_last_byte(4),w,320,w);
                if w != 0 { t.range(POP,320,w); }
            }
        }
        return t.finish(288,32);
    }
    let bytes: u32 = rows.iter().map(|r| r.1).sum();
    let live = rows.len() as u32 * 60 + bytes;
    let prefix = saved as u32 * 60 + rows[..saved].iter().map(|r| r.1).sum::<u32>();
    let size = 12 + live + prefix + bytes;
    t.push(&size.to_le_bytes());
    t.push(&(rows.len() as u32).to_le_bytes());
    let mut pos = 296;
    let mut memos = Vec::new();
    for &(i,w) in rows {
        t.push(&(56+w).to_le_bytes());
        t.op(ADDRESS);
        t.byte_word(283);
        t.number(i.into());
        t.op(ADD);
        t.memo_width(Some(i));
        t.op(ADD);
        t.push(&w.to_le_bytes());
        t.push(&[0;3]);
        t.range(DUP,285,1);
        t.push(&w.to_be_bytes());
        t.op(DUP);
        pos += 60;
        if echo { t.invoke(Address::with_last_byte(4), w, pos, w); }
        memos.push((pos,w));
        pos += w;
    }
    t.push(&(saved as u32).to_le_bytes());
    if prefix != 0 { t.range(DUP,296,prefix); }
    t.push(&bytes.to_le_bytes());
    for &(offset,w) in &memos {
        if w != 0 { t.range(DUP,offset,w); }
    }

    t.finish(288,4+size)
}

pub fn scratch(pool: &[u8], n: u32, pick: u32, width: u32, hash_only: bool) -> Vec<u8> {
    let mut t = Tape::default();
    t.push(pool);
    let stride = 32 + width;
    let start = 256 + 5 * stride;
    t.push(&vec![0; (5 * stride) as usize]);
    let mut live = [0;2];
    let mut saved = live;
    let mut other = 0;
    let mut digest = 0;
    for i in 1..=n {
        t.number(i.into());
        if width != 0 { t.range(DUP,0,width); }
        let len = digest+32+width;
        t.range(SHA3,start,len);
        if !hash_only {
            let slot = 256 + (i % 2) * stride;
            let bytes = 32 + (i * 17) % (width + 1);
            t.range(DUP,start+digest,bytes);
            t.range(SWAP,slot,bytes);
            t.range(POP,start+len+32,bytes);
            if i == pick {
                t.range(DUP,256,2*stride);
                t.range(SWAP,256+2*stride,2*stride);
                t.range(POP,start+len+32,2*stride);
            }
            if i % 3 != 0 {
                t.range(DUP,slot,bytes);
                t.range(SWAP,256+4*stride,bytes);
                t.range(POP,start+len+32,bytes);
            }
        }
        t.range(POP,start,len);
        digest = 32;
        if hash_only { continue; }
        live[i as usize % 2] = i;
        if i == pick { saved = live; }
        if i % 3 != 0 { other = i; }
    }
    let mut size = 12+digest;
    let result = start+digest;
    t.push(&[0;4]);
    for (k,i) in live.into_iter().chain(saved).chain([other]).enumerate() {
        if k == 0 || k == 2 { t.push(&2u32.to_le_bytes()); }
        let w = (i*17)%(width+1);
        let extra = u32::from(k == 4 && i != 0);
        t.push(&(56+w+extra).to_le_bytes());
        t.op(ADDRESS);
        let slot = 256 + k as u32 * stride;
        t.range(DUP,slot,32);
        t.push(&(w+extra).to_le_bytes());
        if w != 0 { t.range(DUP,slot+32,w); }
        if extra != 0 { t.push(&[255]); }
        size += 60+w+extra;
    }
    t.push(&digest.to_le_bytes());
    if digest != 0 { t.range(DUP,start,digest); }
    t.push(&size.to_le_bytes());
    t.range(SWAP,result,4);
    t.finish(result,4+size)
}
