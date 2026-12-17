use super::*;
use crate::abi::Slot;

impl Slot {
    fn scalar_word(&self) -> bool {
        matches!(self,Self::Address | Self::Bool | Self::Uint(_) | Self::Int(_))
    }

    fn unrestricted(&self) -> bool {
        matches!(self,Self::Uint(256) | Self::Int(256))
    }

    pub(super) fn dynamic(&self) -> bool {
        match self {
            Self::Bytes | Self::String => true,
            Self::Array(t,n) => n.is_none() || t.dynamic(),
            Self::Tuple(ts) => ts.iter().any(Self::dynamic),
            _ => false,
        }
    }

    pub(super) fn head(&self) -> Result<u32> {
        if self.dynamic() { return Ok(32); }
        match self {
            Self::Tuple(ts) => Self::size(ts),
            Self::Array(t,Some(n)) => t.head()?.checked_mul(u32::try_from(*n)?).context("ABI array too large"),
            _ => Ok(32),
        }
    }

    pub(super) fn size(ts: &[Slot]) -> Result<u32> {
        ts.iter().try_fold(0u32,|n,t| n.checked_add(t.head()?).context("ABI head too large"))
    }

    fn zero_width_words(&self) -> u32 {
        match self {
            Self::Array(_, Some(0)) => 2,
            Self::Array(elem, Some(n)) => {
                let count = u32::try_from(*n).unwrap_or(u32::MAX);
                2u32.saturating_add(count.saturating_mul(elem.zero_width_words()))
            }
            Self::Tuple(fields) => fields.iter().fold(2u32, |words, field| {
                words.saturating_add(field.zero_width_words())
            }),
            _ => unreachable!("zero-width ABI elements are static composites"),
        }
    }

}

impl Generator<'_> {
    pub(super) fn encode(&self, slots: &[Slot], selector: Option<[u8;4]>, regs: &[Reg], proven: &[bool]) -> Result<Vec<Reg>> {
        let a = &self.a;
        let result = a.copy(HP);
        let prefix = if selector.is_some() {4} else {0};
        if slots.iter().all(Slot::scalar_word) {
            let len = Slot::size(slots)?.checked_add(prefix).context("ABI size")?;
            for (i,(slot,&r)) in slots.iter().zip(regs).enumerate() {
                if !proven.get(i).copied().unwrap_or(false) && !matches!(slot,Slot::Bool | Slot::Address) {
                    a.validate(slot,r)?;
                }
            }
            a.push_word(len);
            if let Some(hash) = selector { a.push(&hash); }
            for &r in regs { a.dup(r,32); }
            a.bump(len.checked_add(32).context("ABI size")?);
            return Ok(vec![result]);
        }
        if let [Slot::Array(elem,None)] = slots {
            if elem.scalar_word() && (elem.unrestricted() || proven.first()==Some(&true)) {
                a.load_word(regs[0]);
                a.push_word(32);
                a.op(MUL);
                a.push_word(32);
                a.op(ADD);
                let block = a.take();
                a.dup(block,32);
                a.push_word(32+prefix);
                a.op(ADD);
                if let Some(hash) = selector { a.push(&hash); }
                a.push_word(32);
                a.dup(regs[0],4);
                a.dup(block,4);
                a.op(8);
                a.dup(HP,32);
                a.dup(block,32);
                a.op(ADD);
                a.push_word(64+prefix);
                a.op(ADD);
                a.store(HP);
                return Ok(vec![result]);
            }
        }
        a.temporaries(|| a.append(a.num(0),32));
        if let Some(hash) = selector {
            a.push(&hash);
            a.bump(4);
        }
        let start = a.copy(HP);
        a.encode_tuple(slots,regs,start,proven)?;
        a.write(result,a.bin(HP,SUB,a.add(result,32)),32);
        Ok(vec![result])
    }

    pub(super) fn decode(&self, slots: &[Slot], selector: Option<[u8;4]>, input: Reg) -> Result<Vec<Reg>> {
        let a = &self.a;
        let mut start = a.add(input,32);
        let length = a.length(input);
        if selector.is_none() {
            if slots.iter().all(Slot::scalar_word) {
                a.expect_word(length,Slot::size(slots)?);
                return slots.iter().enumerate().map(|(i,slot)| {
                    let ptr = if i==0 {start} else {a.add(start,32*i as u32)};
                    let r = a.read(ptr,32);
                    a.validate(slot,r)?;
                    Ok(r)
                }).collect();
            }
            if let [Slot::Array(elem,None)] = slots {
                if elem.unrestricted() {
                    a.dup(length,32);
                    a.push_word(63);
                    a.op(0x29);
                    a.require_top();
                    a.load_word(start);
                    a.push_word(32);
                    a.op(EQ);
                    a.require_top();
                    let ptr = a.add(start,32);
                    let count = a.length(ptr);
                    a.dup(count,32);
                    a.push_word(u32::MAX);
                    a.op(LT);
                    a.require_top();
                    a.dup(count,32);
                    a.push_word(32);
                    a.op(MUL);
                    a.push_word(64);
                    a.op(ADD);
                    a.dup(length,32);
                    a.op(EQ);
                    a.require_top();
                    return Ok(vec![ptr]);
                }
            }
        }
        let end = a.bin(start,ADD,length);
        if let Some(hash) = selector {
            a.bounds(start,a.num(4),end);
            a.require(a.bin(a.read(start,4),EQ,a.raw(&hash)));
            start = a.add(start,4);
        }
        let (values,tail) = a.decode_tuple(slots,start,end)?;
        a.require(a.bin(tail,EQ,end));
        Ok(values)
    }
}

impl Asm {
    pub(super) fn load_word(&self, ptr: Reg) {
        self.dup(ptr,4);
        self.push(&32u32.to_be_bytes());
        self.op(8);
    }

    pub(super) fn push_word(&self, n: u32) {
        let mut word = [0;32];
        word[28..].copy_from_slice(&n.to_be_bytes());
        self.push(&word);
    }

    pub(super) fn require_top(&self) {
        let ok = self.label();
        self.branch_top(ok);
        self.pair(0,0,3);
        self.mark(ok);
    }

    fn expect_word(&self, r: Reg, n: u32) {
        self.dup(r,32);
        self.push_word(n);
        self.op(EQ);
        self.require_top();
    }

    pub(super) fn reserve(&self, count: Reg) {
        self.op(20);
        self.push(&u32::MAX.to_be_bytes());
        self.dup(count,4);
        self.op(0x1b);
        self.advance(count);
    }

    fn padded(&self, len: Reg) -> Reg {
        let n = self.bin(self.add(len,31),SHR,self.num(5));
        self.bin(n,SHL,self.num(5))
    }

    fn validate(&self, slot: &Slot, r: Reg) -> Result<()> {
        let bits = match slot {
            Slot::Address => 160,
            Slot::Bool => 1,
            Slot::Uint(n) | Slot::Int(n) => *n,
            _ => bail!("expected scalar ABI slot"),
        };
        if bits<256 {
            let shift = self.num(256-bits);
            let extend = if matches!(slot,Slot::Int(_)) { SAR } else { SHR };
            let normalized = self.bin(self.bin(r,SHL,shift),extend,shift);
            self.require(self.bin(normalized,EQ,r));
        }
        Ok(())
    }

    fn encode_tuple(&self, slots: &[Slot], regs: &[Reg], base: Reg, proven: &[bool]) -> Result<()> {
        let size = Slot::size(slots)?;
        self.temporaries(|| self.reserve(self.num(size)));
        self.encode_fields(slots,regs,base,proven)
    }

    fn encode_fields(&self, slots: &[Slot], regs: &[Reg], base: Reg, proven: &[bool]) -> Result<()> {
        let mut offset = 0;
        for (i,(slot,r)) in slots.iter().zip(regs).enumerate() {
            let mark = self.checkpoint();
            self.encode_slot(slot,*r,base,self.add(base,offset),proven.get(i).copied().unwrap_or(false))?;
            self.release(mark,&[]);
            offset += slot.head()?;
        }
        Ok(())
    }

    fn encode_slot(&self, slot: &Slot, r: Reg, base: Reg, head: Reg, proven: bool) -> Result<()> {
        let ptr = if slot.dynamic() {
            self.temporaries(|| self.write(head,self.bin(HP,SUB,base),32));
            self.copy(HP)
        } else { head };
        match slot {
            Slot::Bytes | Slot::String => {
                let n = self.length(r);
                self.temporaries(|| self.append_mem(r,self.add(n,32)));
                self.reserve(self.bin(self.padded(n),SUB,n));
            }
            Slot::FixedBytes(width) => {
                let n = *width;
                if !proven { self.require(self.bin(self.length(r),EQ,self.num(n))); }
                self.write(ptr,self.read(self.add(r,32),n),n);
            }
            Slot::Int(_) | Slot::Uint(_) | Slot::Address | Slot::Bool => {
                if !proven && !matches!(slot,Slot::Address | Slot::Bool) {
                    self.validate(slot,r)?;
                }
                self.write(ptr,r,32);
            }
            Slot::Tuple(fields) => {
                let regs: Vec<_> = (0..fields.len()).map(|i| self.read(self.add(r,32*(i as u32+1)),32)).collect();
                if slot.dynamic() {
                    self.encode_tuple(fields,&regs,ptr,&[])?;
                } else {
                    self.encode_fields(fields,&regs,ptr,&[])?;
                }
            }
            Slot::Array(elem,size) => {
                let n = self.length(r);
                let start = if size.is_none() {
                    self.append(n,32);
                    self.copy(HP)
                } else { ptr };
                if slot.dynamic() && elem.scalar_word() && (proven || elem.unrestricted()) {
                    self.append_mem(self.add(r,32),self.scale(n,true));
                    return Ok(());
                }
                let stride = self.num(elem.head()?);
                if slot.dynamic() {
                    self.reserve(self.bin(n,MUL,stride));
                }
                self.repeat(n,|i| {
                    let pos = self.bin(start,ADD,self.bin(i,MUL,stride));
                    self.encode_slot(elem,self.read(self.element(r,i),32),start,pos,proven)
                })?;
            }
        }
        Ok(())
    }

    fn bounds(&self, start: Reg, len: Reg, end: Reg) {
        self.temporaries(|| self.require(self.le(start,end)));
        self.temporaries(|| self.require(self.le(len,self.bin(end,SUB,start))));
    }

    fn check_zero_width_expansion(&self, count: Reg, elem: &Slot) {
        const GAS_PER_DECODED_WORD: u32 = 200_000;
        self.temporaries(|| {
            let words = self.bin(count, MUL, self.num(elem.zero_width_words()));
            let bytes = self.scale(self.add(words, 1), true);
            let end = self.bin(HP, ADD, bytes);
            self.require(self.le(end, self.num(u32::MAX)));
            let cost = self.bin(words, MUL, self.num(GAS_PER_DECODED_WORD));
            self.op(19);
            let available = self.take();
            self.require(self.le(cost, available));
        });
    }

    fn decode_tuple(&self, fields: &[Slot], start: Reg, end: Reg) -> Result<(Vec<Reg>,Reg)> {
        let size = self.num(Slot::size(fields)?);
        self.bounds(start,size,end);
        let mut offset = 0;
        let tail = self.bin(start,ADD,size);
        let mut out = Vec::new();
        for field in fields {
            let mark = self.checkpoint();
            let value = self.decode_slot(field,start,self.add(start,offset),tail,end)?;
            self.release(mark,&[value]);
            out.push(value);
            offset += field.head()?;
        }
        Ok((out,tail))
    }

    fn decode_slot(&self, slot: &Slot, base: Reg, head: Reg, tail: Reg, end: Reg) -> Result<Reg> {
        let ptr = if slot.dynamic() {
            self.require(self.bin(self.read(head,32),EQ,self.bin(tail,SUB,base)));
            self.copy(tail)
        } else { head };
        Ok(match slot {
            Slot::Bytes | Slot::String => {
                self.bounds(ptr,self.num(32),end);
                let len = self.length(ptr);
                let data = self.add(ptr,32);
                self.bounds(data,len,end);
                let padded = self.padded(len);
                self.bounds(data,padded,end);
                self.set(tail,self.bin(data,ADD,padded));
                let bits = self.bin(self.bin(padded,SUB,len),MUL,self.num(8));
                let mask = self.bin(self.bin(self.num(1),SHL,bits),SUB,self.num(1));
                let last = self.read(self.bin(tail,SUB,self.num(32)),32);
                self.require(self.zero(self.bin(last,AND,mask)));
                ptr
            }
            Slot::FixedBytes(width) => {
                let n = *width;
                let value = self.read(ptr,n);
                let padded = self.bin(value,SHL,self.num(8*(32-n)));
                self.require(self.bin(padded,EQ,self.read(ptr,32)));
                self.wrap(value,n)
            }
            Slot::Int(_) | Slot::Uint(_) | Slot::Address | Slot::Bool => {
                let value = self.read(ptr,32);
                self.validate(slot,value)?;
                value
            }
            Slot::Tuple(ts) => {
                let (values,next) = self.decode_tuple(ts,ptr,end)?;
                if slot.dynamic() {
                    self.set(tail,next);
                }
                self.sequence(&values)
            }
            Slot::Array(elem,count) => {
                let (n,start) = match count {
                    Some(n) => (self.num(u32::try_from(*n)?),ptr),
                    None => {
                        self.bounds(ptr,self.num(32),end);
                        (self.length(ptr),self.add(ptr,32))
                    }
                };
                self.require(self.le(n,self.num(u32::MAX)));
                let width = elem.head()?;
                if width == 0 && *count != Some(0) {
                    self.check_zero_width_expansion(n, elem);
                }
                let stride = self.num(width);
                let size = self.bin(n,MUL,stride);
                self.bounds(start,size,end);
                let next = self.bin(start,ADD,size);
                if count.is_none() && elem.unrestricted() {
                    self.set(tail,next);
                    return Ok(ptr);
                }
                let result = self.copy(HP);
                self.append(n,32);
                self.reserve(self.scale(n,true));
                self.repeat(n,|i| {
                    let pos = self.bin(start,ADD,self.bin(i,MUL,stride));
                    let value = self.decode_slot(elem,start,pos,next,end)?;
                    self.write(self.element(result,i),value,32);
                    Ok(())
                })?;
                if slot.dynamic() {
                    self.set(tail,next);
                }
                result
            }
        })
    }
}
