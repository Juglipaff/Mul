use super::{bytecode, opcode::*};
use std::cell::RefCell;
use std::collections::BTreeSet;
use anyhow::{Context, Result, ensure};

pub type Reg = u32;
pub type Label = usize;
pub const HP: Reg = 0;
pub const SCRATCH: Reg = 32;
pub const LINK: Reg = 64;
pub const FRAME: Reg = 96;
pub const ARGS: Reg = 128;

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
    initial_blob: std::cell::Cell<Option<(Reg, u32)>>,
}

type Fixup = (usize, Label);
type Assembly = (Vec<u8>, Vec<Option<usize>>, Vec<Fixup>);

fn read_u32(bytes: &[u8]) -> usize {
    u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize
}

fn cancels(bytes: &[u8], height: usize) -> bool {
    if bytes.len() < 28 || bytes[..5] != [PUSH,0,0,0,8] || bytes[14..19] != bytes[..5] {
        return false;
    }
    let start = read_u32(&bytes[5..]);
    let size = read_u32(&bytes[9..]);
    let other = read_u32(&bytes[19..]);
    if size != read_u32(&bytes[23..]) { return false; }
    match (bytes[13],bytes[27]) {
        (SWAP,SWAP) => start == other && start + 2*size <= height,
        (DUP,POP) => start + size <= height && other == height,
        _ => false,
    }
}

fn compact(code: &[u8], labels: &[Option<usize>], patches: &[Fixup], size: Reg) -> Option<Assembly> {
    let mut entries: Vec<_> = labels.iter().enumerate()
        .filter_map(|(id, pos)| pos.map(|p| (p,id))).collect();
    entries.sort_unstable();
    let mut entries = entries.into_iter().peekable();
    let mut relocated = vec![None; labels.len()];
    let mut fixups = Vec::with_capacity(patches.len());
    let mut pending = patches.iter().copied().peekable();
    let mut out = Vec::with_capacity(code.len());
    let mut pc = 0;
    let mut literal: Option<usize> = None;
    let mut height = Some(size as usize);
    while pc < code.len() {
        while let Some((_, id)) = entries.next_if(|&(at,_)| at == pc) {
            relocated[id] = Some(out.len());
            literal = None;
            height = None;
        }
        let next = entries.peek().map_or(code.len(), |e| e.0);
        if next >= pc + 28 && height.is_some_and(|h| cancels(&code[pc..],h)) {
            pc += 28;
            continue;
        }
        let op = code[pc];
        if op != PUSH {
            if op == JUMPI && literal.is_some() && fixups.last().is_none_or(|&(at,_)| at+4 != out.len()) {
                return None;
            }
            literal = None;
            height = None;
            out.push(op);
            pc += 1;
            continue;
        }
        let len = read_u32(code.get(pc+1..pc+5)?);
        let end = pc + 5 + len;
        let payload = code.get(pc+5..end)?;
        let patch = pending.next_if(|&(at,_)| at >= pc+5 && at+4 == end);
        if let Some((_,id)) = patch && len == 5 && payload[0] == 1
            && code.get(end) == Some(&JUMPI) && next > end
            && labels.get(id) == Some(&Some(end+1))
        {
            pc = end + 1;
            continue;
        }
        if len == 8 && matches!(code.get(end).copied(), Some(RETURN | REVERT)) {
            literal = None;
        }
        if let Some(header) = literal {
            let total = (out.len() - header - 5 + len) as u32;
            out[header+1..header+5].copy_from_slice(&total.to_be_bytes());
        } else {
            literal = Some(out.len());
            out.extend_from_slice(&code[pc..pc+5]);
        }
        out.extend_from_slice(payload);
        if let Some((_,id)) = patch { fixups.push((out.len()-4,id)); }
        height = height.map(|h| h + len);
        pc = end;
    }
    for (at, id) in entries {
        if at != code.len() { return None; }
        relocated[id] = Some(out.len());
    }
    if pending.next().is_some() || out.len() == code.len() { return None; }
    Some((out, relocated, fixups))
}

impl Asm {
    pub fn finish(self) -> Result<Vec<u8>> {
        let size = self.registers.into_inner().peak;
        let mut code = self.code.into_inner();
        let mut labels = self.labels.into_inner();
        let mut patches = self.patches.into_inner();
        let prefix = if size == 0 { 0 } else { size as usize + 5 };
        ensure!(code.len() + prefix <= u32::MAX as usize, "program exceeds V1 limit");
        if let Some((shorter, relocated, fixups)) = compact(&code, &labels, &patches, size) {
            code = shorter;
            labels = relocated;
            patches = fixups;
        }
        for (index,label) in patches {
            let pos = labels.get(label).context("unknown jump label")?.context("unresolved jump")?;
            ensure!(pos < code.len(), "jump label {label} outside program");
            code[index..index+4].copy_from_slice(&((pos + prefix) as u32).to_be_bytes());
        }
        if size == 0 {
            bytecode::validate(&code)?;
            return Ok(code);
        }
        ensure!(size >= 32, "invalid register prefix");
        let mut out = vec![0; prefix];
        out[0] = PUSH;
        out[1..5].copy_from_slice(&size.to_be_bytes());
        out[33..37].copy_from_slice(&size.to_be_bytes());
        if let Some((reg, bytes)) = self.initial_blob.get() {
            let limit = size.checked_add(bytes).context("initial bytes exceed V1 limit")?;
            out[33..37].copy_from_slice(&limit.to_be_bytes());
            let pointer = 33 + reg as usize;
            out[pointer..pointer+4].copy_from_slice(&size.to_be_bytes());
        }
        out.extend(code);
        bytecode::validate(&out)?;
        Ok(out)
    }

    pub fn reserve_prefix(&self, size: Reg) {
        let mut regs = self.registers.borrow_mut();
        debug_assert!(regs.live.is_empty() && regs.free.is_empty());
        regs.top = size;
        regs.peak = regs.peak.max(size);
    }

    pub(super) fn seed_blob(&self, data: &[u8]) -> Option<Reg> {
        if !self.code.borrow().is_empty() || !self.labels.borrow().is_empty() || self.top() < ARGS {
            return None;
        }
        let len = u32::try_from(data.len()).ok()?;
        let bytes = len.checked_add(32)?;
        let ptr = self.reg();
        let mut header = [0; 32];
        header[28..].copy_from_slice(&len.to_be_bytes());
        self.push_parts(&header, data);
        self.initial_blob.set(Some((ptr, bytes)));
        Some(ptr)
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

    pub(super) fn retire(&self, mark: usize, reg: Reg) {
        let mut regs = self.registers.borrow_mut();
        if let Some(index) = regs.live[mark..].iter().rposition(|&r| r == reg) {
            regs.live.swap_remove(mark + index);
            regs.free.insert(reg);
            while regs.top >= 32 {
                let next = regs.top - 32;
                if !regs.free.remove(&next) { break; }
                regs.top = next;
            }
        }
    }

    pub fn temporaries(&self, body: impl FnOnce()) {
        let mark = self.checkpoint();
        body();
        self.release(mark,&[]);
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
        self.push_parts(&[], data);
    }

    pub(super) fn push_parts(&self, prefix: &[u8], data: &[u8]) {
        let mut code = self.code.borrow_mut();
        code.push(PUSH);
        code.extend(((prefix.len() + data.len()) as u32).to_be_bytes());
        code.extend_from_slice(prefix);
        code.extend_from_slice(data);
    }

    pub fn op(&self, op: u8) {
        self.code.borrow_mut().push(op);
    }

    pub fn pair(&self, offset: u32, size: u32, op: u8) {
        self.push_parts(&offset.to_be_bytes(), &size.to_be_bytes());
        self.op(op);
    }

    pub fn dup(&self, reg: Reg, n: u32) {
        self.pair(reg + 32 - n, n, DUP);
    }

    pub fn pop_top(&self, n: u32) {
        self.dup(HP,4);
        self.push(&n.to_be_bytes());
        self.op(POP);
    }

    pub fn store(&self, target: Reg) {
        self.pair(target, 32, SWAP);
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

    pub(super) fn reg_group(&self, words: u32) -> Reg {
        let mut regs = self.registers.borrow_mut();
        let first = regs.top;
        regs.live.extend((0..words).map(|index| first + index * 32));
        regs.top += words * 32;
        regs.peak = regs.peak.max(regs.top);
        first
    }

    pub(super) fn store_words(&self, words: u32) -> Reg {
        let size = words * 32;
        let first = self.reg_group(words);
        self.pair(first, size, SWAP);
        self.pop_top(size);
        first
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
        if (EQ..=SLT).contains(&op) {
            self.push(&[0;31]);
        }
        self.dup(a,32);
        self.dup(b,32);
        self.op(op);
        self.take()
    }

    pub fn add(&self, a: Reg, n: u32) -> Reg {
        self.dup(a,32);
        self.push_word(n);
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
        self.push_word(n);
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
        self.op(DUP);
        self.advance(len);
    }

    pub fn read(&self, ptr: Reg, n: u32) -> Reg {
        if n < 32 {
            self.push(&vec![0;32-n as usize]);
        }
        self.dup(ptr,4);
        self.push(&n.to_be_bytes());
        self.op(DUP);
        self.take()
    }

    pub fn write(&self, ptr: Reg, src: Reg, n: u32) {
        self.dup(src,n);
        self.dup(ptr,4);
        self.push(&n.to_be_bytes());
        self.op(SWAP);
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

    pub(super) fn address(&self, prefix: &[u8], label: Label) {
        self.push_parts(prefix, &[0;4]);
        self.patches.borrow_mut().push((self.code.borrow().len()-4,label));
    }

    pub fn link(&self, label: Label) {
        self.address(&[0;28], label);
        self.store(LINK);
    }

    pub fn jump(&self, label: Label) {
        self.address(&[1], label);
        self.op(JUMPI);
    }

    pub fn branch(&self, condition: Reg, label: Label) {
        self.dup(condition,1);
        self.branch_top(label);
    }

    pub fn branch_top(&self, label: Label) {
        self.address(&[], label);
        self.op(JUMPI);
    }

    pub(super) fn load_word(&self, ptr: Reg) {
        self.dup(ptr,4);
        self.push(&32u32.to_be_bytes());
        self.op(DUP);
    }

    pub(super) fn push_word(&self, n: u32) {
        let mut word = [0;32];
        word[28..].copy_from_slice(&n.to_be_bytes());
        self.push(&word);
    }

    pub(super) fn require_top(&self) {
        let ok = self.label();
        self.branch_top(ok);
        self.pair(0, 0, REVERT);
        self.mark(ok);
    }

    pub fn require(&self, condition: Reg) {
        self.dup(condition, 1);
        self.require_top();
    }

    pub fn zero(&self, a: Reg) -> Reg {
        self.push(&[0; 31]);
        self.dup(a, 32);
        self.push_word(0);
        self.op(EQ);
        self.take()
    }

    pub fn le(&self, a: Reg, b: Reg) -> Reg {
        self.push(&[0; 62]);
        self.dup(b, 32);
        self.dup(a, 32);
        self.op(LT);
        self.push_word(0);
        self.op(EQ);
        self.take()
    }

    pub fn repeat(&self, count: Reg, body: impl FnOnce(Reg) -> Result<()>) -> Result<()> {
        let mark = self.checkpoint();
        let i = self.num(0);
        let head = self.label();
        let end = self.label();
        self.mark(head);
        self.dup(i, 32);
        self.dup(count, 32);
        self.op(EQ);
        self.branch_top(end);
        body(i)?;
        self.dup(i, 32);
        self.push_word(1);
        self.op(ADD);
        self.store(i);
        self.jump(head);
        self.mark(end);
        self.release(mark,&[]);
        Ok(())
    }
}
