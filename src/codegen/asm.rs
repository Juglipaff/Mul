use std::cell::RefCell;
use std::collections::BTreeSet;
use anyhow::{Context, Result, bail, ensure};

pub type Reg = u32;
pub type Label = usize;
pub const HP: Reg = 0;
pub const SCRATCH: Reg = 32;
pub const LINK: Reg = 64;
pub const FRAME: Reg = 96;
pub const ARGS: Reg = 128;

pub const ADD: u8 = 0x1e;
pub const SUB: u8 = 0x1f;
pub const MUL: u8 = 0x20;
pub const EQ: u8 = 0x28;
pub const LT: u8 = 0x2b;
pub const AND: u8 = 0x2e;
pub const SHL: u8 = 0x31;
pub const SHR: u8 = 0x32;
pub const SAR: u8 = 0x33;

#[derive(Default)]
struct Registers {
    live: Vec<Reg>,
    free: BTreeSet<Reg>,
    top: Reg,
    peak: Reg,
}

impl Registers {
    fn allocate(&mut self) -> Reg {
        let r = self.free.pop_first().unwrap_or_else(|| {
            let r = self.top;
            self.top += 32;
            self.peak = self.peak.max(self.top);
            r
        });
        self.live.push(r);
        r
    }

    fn release(&mut self, mark: usize, keep: &[Reg]) {
        for r in self.live.drain(mark..) {
            self.free.insert(r);
        }
        for r in keep {
            if self.free.remove(r) {
                self.live.push(*r);
            }
        }
        while self.top >= 32 && self.free.remove(&(self.top-32)) {
            self.top -= 32;
        }
    }
}

#[derive(Default)]
pub struct Asm {
    code: RefCell<Vec<u8>>,
    labels: RefCell<Vec<Option<usize>>>,
    patches: RefCell<Vec<(usize,Label)>>,
    registers: RefCell<Registers>,
}

impl Asm {
    pub fn finish(self) -> Result<Vec<u8>> {
        let size = self.registers.into_inner().peak;
        let mut code = self.code.into_inner();
        let labels = self.labels.into_inner();
        let prefix = if size == 0 { 0 } else { size as usize + 5 };
        ensure!(code.len() + prefix <= u32::MAX as usize, "program exceeds V1 limit");
        for (index,label) in self.patches.into_inner() {
            let pos = labels.get(label).context("unknown jump label")?.context("unresolved jump")?;
            ensure!(pos < code.len(), "jump label {label} outside program");
            code[index..index+4].copy_from_slice(&((pos + prefix) as u32).to_be_bytes());
        }
        if size == 0 {
            validate(&code)?;
            return Ok(code);
        }
        ensure!(size >= 32, "invalid register prefix");
        let mut out = vec![0; prefix];
        out[1..5].copy_from_slice(&size.to_be_bytes());
        out[33..37].copy_from_slice(&size.to_be_bytes());
        out.extend(code);
        validate(&out)?;
        Ok(out)
    }

    pub fn reserve_prefix(&self, size: Reg) {
        let mut regs = self.registers.borrow_mut();
        debug_assert!(regs.live.is_empty() && regs.free.is_empty());
        regs.top = size;
        regs.peak = regs.peak.max(size);
    }

    pub fn zeroed_reg(&self) -> Reg {
        if self.code.borrow().is_empty() && self.labels.borrow().is_empty() {
            self.reg()
        } else {
            self.num(0)
        }
    }

    pub fn peak(&self) -> Reg {
        self.registers.borrow().peak
    }

    pub fn top(&self) -> Reg {
        self.registers.borrow().top
    }

    pub fn checkpoint(&self) -> usize {
        self.registers.borrow().live.len()
    }

    pub fn release(&self, mark: usize, keep: &[Reg]) {
        self.registers.borrow_mut().release(mark,keep);
    }

    pub fn temporaries(&self, body: impl FnOnce()) {
        let mark = self.checkpoint();
        body();
        self.release(mark,&[]);
    }

    pub fn result(&self, body: impl FnOnce() -> Reg) -> Reg {
        let mark = self.checkpoint();
        let r = body();
        self.release(mark,&[r]);
        r
    }

    pub fn isolated(&self, body: impl FnOnce() -> Result<()>) -> Result<()> {
        let mark = self.checkpoint();
        let free = std::mem::take(&mut self.registers.borrow_mut().free);
        let result = body();
        self.release(mark,&[]);
        self.registers.borrow_mut().free = free;
        result
    }

    pub fn push(&self, data: &[u8]) {
        let mut code = self.code.borrow_mut();
        code.push(0);
        code.extend((data.len() as u32).to_be_bytes());
        code.extend(data);
    }

    pub fn op(&self, op: u8) {
        self.code.borrow_mut().push(op);
    }

    pub fn pair(&self, offset: u32, size: u32, op: u8) {
        self.push(&[offset.to_be_bytes(),size.to_be_bytes()].concat());
        self.op(op);
    }

    pub fn dup(&self, reg: Reg, n: u32) {
        self.pair(reg + 32 - n, n, 8);
    }

    pub fn pop_top(&self, n: u32) {
        self.dup(HP,4);
        self.push(&n.to_be_bytes());
        self.op(10);
    }

    pub fn store(&self, target: Reg) {
        self.pair(target,32,9);
        self.pop_top(32);
    }

    pub fn reg(&self) -> Reg {
        self.registers.borrow_mut().allocate()
    }

    pub fn take(&self) -> Reg {
        let r = self.reg();
        self.store(r);
        r
    }

    pub fn set(&self, dst: Reg, src: Reg) {
        self.dup(src,32);
        self.store(dst);
    }

    pub fn copy(&self, src: Reg) -> Reg {
        self.dup(src,32);
        self.take()
    }

    pub fn raw(&self, data: &[u8]) -> Reg {
        let mut word = [0;32];
        word[32-data.len()..].copy_from_slice(data);
        self.push(&word);
        self.take()
    }

    pub fn num(&self, n: u32) -> Reg {
        self.raw(&n.to_be_bytes())
    }

    pub fn bin(&self, a: Reg, op: u8, b: Reg) -> Reg {
        if (EQ..=0x2c).contains(&op) {
            self.push(&[0;31]);
        }
        self.dup(a,32);
        self.dup(b,32);
        self.op(op);
        self.take()
    }

    pub fn add(&self, a: Reg, n: u32) -> Reg {
        self.dup(a,32);
        let mut word = [0;32];
        word[28..].copy_from_slice(&n.to_be_bytes());
        self.push(&word);
        self.op(ADD);
        self.take()
    }

    pub fn advance(&self, len: Reg) {
        self.dup(HP,32);
        self.dup(len,32);
        self.op(ADD);
        self.store(HP);
    }

    pub fn bump(&self, n: u32) {
        self.dup(HP,32);
        let mut word = [0;32];
        word[28..].copy_from_slice(&n.to_be_bytes());
        self.push(&word);
        self.op(ADD);
        self.store(HP);
    }

    pub fn append(&self, reg: Reg, width: u32) {
        self.dup(reg,width);
        self.bump(width);
    }

    pub fn append_mem(&self, ptr: Reg, len: Reg) {
        self.dup(ptr,4);
        self.dup(len,4);
        self.op(8);
        self.advance(len);
    }

    pub fn read(&self, ptr: Reg, n: u32) -> Reg {
        if n < 32 {
            self.push(&vec![0;32-n as usize]);
        }
        self.dup(ptr,4);
        self.push(&n.to_be_bytes());
        self.op(8);
        self.take()
    }

    pub fn write(&self, ptr: Reg, src: Reg, n: u32) {
        self.dup(src,n);
        self.dup(ptr,4);
        self.push(&n.to_be_bytes());
        self.op(9);
        self.pop_top(n);
    }

    pub fn label(&self) -> Label {
        let mut labels = self.labels.borrow_mut();
        labels.push(None);
        labels.len()-1
    }

    pub fn mark(&self, label: Label) {
        self.labels.borrow_mut()[label] = Some(self.code.borrow().len());
    }

    fn address(&self, label: Label) {
        self.push(&[0;4]);
        self.patches.borrow_mut().push((self.code.borrow().len()-4,label));
    }

    pub fn link(&self, label: Label) {
        self.push(&[0;28]);
        self.address(label);
        self.store(LINK);
    }

    pub fn jump(&self, label: Label) {
        self.push(&[1]);
        self.address(label);
        self.op(1);
    }

    pub fn branch(&self, condition: Reg, label: Label) {
        self.dup(condition,1);
        self.branch_top(label);
    }

    pub fn branch_top(&self, label: Label) {
        self.address(label);
        self.op(1);
    }

    pub fn require(&self, condition: Reg) {
        let ok = self.label();
        self.branch(condition,ok);
        self.pair(0,0,3);
        self.mark(ok);
    }

    pub fn zero(&self, a: Reg) -> Reg {
        self.bin(a,EQ,self.num(0))
    }

    pub fn le(&self, a: Reg, b: Reg) -> Reg {
        self.zero(self.bin(b,LT,a))
    }

    pub fn repeat(&self, count: Reg, body: impl FnOnce(Reg) -> Result<()>) -> Result<()> {
        let mark = self.checkpoint();
        let i = self.num(0);
        let head = self.label();
        let end = self.label();
        self.mark(head);
        self.temporaries(|| self.branch(self.bin(i,EQ,count),end));
        body(i)?;
        self.set(i,self.add(i,1));
        self.jump(head);
        self.mark(end);
        self.release(mark,&[]);
        Ok(())
    }
}

fn word(data: &[u8]) -> usize {
    u32::from_be_bytes(data.try_into().expect("four-byte V1 word")) as usize
}

fn stack_effect(op: u8, literal: &[u8]) -> (usize, Option<usize>) {
    match op {
        1 => (5, None),
        2 | 3 => (8, None),
        4 => (0, Some(4)),
        5 => (56, None),
        6 => (36, None),
        7 => (68, None),
        8 if literal.len() >= 4 => (8, Some(word(&literal[literal.len()-4..]))),
        8 | 10 => (8, None),
        9 => (8, Some(0)),
        11 => (32, Some(32)),
        12 | 20 | 21 | 24 => (0, Some(20)),
        13..=19 | 22 | 23 => (0, Some(32)),
        25 | 26 | 28 => (20, Some(32)),
        27 => (28, None),
        29 => (8, Some(32)),
        38 | 39 => (96, Some(32)),
        40..=44 => (64, Some(1)),
        45 => (32, Some(32)),
        _ => (64, Some(32)),
    }
}

pub(super) fn validate(code: &[u8]) -> Result<()> {
    let mut starts = vec![false; code.len()];
    let mut targets = Vec::new();
    let mut height = Some(0usize);
    let mut literal: &[u8] = &[];
    let mut pc = 0;
    while pc < code.len() {
        let at = pc;
        starts[at] = true;
        let op = code[pc];
        pc += 1;
        if op == 0 {
            let header = code.get(pc..pc+4).with_context(|| format!("truncated PUSH header at {at}"))?;
            pc += 4;
            let end = pc.checked_add(word(header)).context("PUSH length overflow")?;
            literal = code.get(pc..end).with_context(|| format!("truncated PUSH payload at {at}"))?;
            pc = end;
            height = height.and_then(|n| n.checked_add(literal.len()));
            continue;
        }
        if op > 0x33 { bail!("invalid opcode {op:#x} at {at}"); }
        if op == 1 && literal.len() >= 4 {
            targets.push((at, word(&literal[literal.len()-4..])));
        }
        if let Some(n) = height {
            let (need, output) = stack_effect(op, literal);
            ensure!(n >= need, "stack underflow at {at}: expected {need} bytes, got {n}");
            if matches!(op, 2 | 3 | 8 | 9 | 10 | 29) && literal.len() >= 8 {
                let pair = &literal[literal.len()-8..];
                let offset = word(&pair[..4]);
                let size = word(&pair[4..]);
                ensure!(offset + size <= n - need, "stack operand out of bounds at {at}");
            }
            height = output.and_then(|size| (n - need).checked_add(size));
        }
        literal = &[];
    }
    for (at, target) in targets {
        ensure!(starts.get(target) == Some(&true), "jump at {at} targets invalid boundary {target}");
    }
    Ok(())
}
