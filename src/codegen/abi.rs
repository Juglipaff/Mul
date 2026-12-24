use super::*;
use crate::abi::Slot;

#[path = "wire.rs"]
mod wire;
use wire::RecordOutput;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FlatInput {
    Unchecked,
    Aligned,
    AlignedWithSingletonPath,
}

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
                a.op(DUP);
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
        if selector.is_none() && let [Slot::Array(elem, None)] = slots
            && let Some(fields) = record_fields(elem)
        {
            let result = a.copy(HP);
            a.isolated(|| {
                a.validate_records(input, fields, true);
                Ok(())
            })?;
            return Ok(vec![result]);
        }
        if selector.is_none() && slots.iter().all(Slot::scalar_word) {
            a.load_word(input);
            a.push_word(Slot::size(slots)?);
            a.op(EQ);
            a.require_top();
            return slots.iter().enumerate().map(|(i, slot)| {
                let ptr = a.add(input, 32 * (i as u32 + 1));
                let r = a.read(ptr, 32);
                a.validate(slot, r)?;
                Ok(r)
            }).collect();
        }
        let mut start = a.add(input,32);
        let length = a.length(input);
        if selector.is_none() {
            if let [Slot::Array(elem,None)] = slots {
                if elem.unrestricted() {
                    a.dup(length,32);
                    a.push_word(63);
                    a.op(GT);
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
        let (values,tail) = a.decode_tuple::<true>(slots,start,end)?;
        a.require(a.bin(tail,EQ,end));
        Ok(values)
    }
}

impl Asm {
    fn expect_word(&self, r: Reg, n: u32) {
        self.dup(r,32);
        self.push_word(n);
        self.op(EQ);
        self.require_top();
    }

    pub(super) fn reserve(&self, count: Reg) {
        self.op(ADDRESS);
        self.push(&u32::MAX.to_be_bytes());
        self.dup(count,4);
        self.op(EXTCODECOPY);
        self.advance(count);
    }

    fn padded(&self, len: Reg) -> Reg {
        self.dup(len, 32);
        self.push_word(31);
        self.op(ADD);
        let mut mask = [0xff; 32];
        mask[31] = 0xe0;
        self.push(&mask);
        self.op(AND);
        self.take()
    }

    fn validate(&self, slot: &Slot, r: Reg) -> Result<()> {
        let bits = match slot {
            Slot::Address => 160,
            Slot::Bool => 1,
            Slot::Uint(n) | Slot::Int(n) => *n,
            _ => bail!("expected scalar ABI slot"),
        };
        if bits < 256 && matches!(slot, Slot::Int(_)) {
            self.dup(r, 32);
            self.push_word(256 - bits);
            self.op(SHL);
            self.push_word(256 - bits);
            self.op(SAR);
            self.dup(r, 32);
            self.op(EQ);
            self.require_top();
        } else {
            self.require_bits(r, bits);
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
            self.op(GAS);
            let available = self.take();
            self.require(self.le(cost, available));
        });
    }

    fn decode_tuple<const MATERIALIZE: bool>(&self, fields: &[Slot], start: Reg, end: Reg) -> Result<(Vec<Reg>,Reg)> {
        let size = self.num(Slot::size(fields)?);
        self.bounds(start,size,end);
        let mut offset = 0;
        let tail = self.bin(start,ADD,size);
        let mut out = Vec::new();
        for field in fields {
            let mark = self.checkpoint();
            let value = self.decode_slot::<MATERIALIZE>(field,start,self.add(start,offset),tail,end)?;
            if MATERIALIZE {
                self.release(mark,&[value]);
                out.push(value);
            } else {
                self.release(mark, &[]);
            }
            offset += field.head()?;
        }
        Ok((out,tail))
    }

    fn decode_slot<const MATERIALIZE: bool>(&self, slot: &Slot, base: Reg, head: Reg, tail: Reg, end: Reg) -> Result<Reg> {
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
                if MATERIALIZE { self.wrap(value,n) } else { ptr }
            }
            Slot::Int(_) | Slot::Uint(_) | Slot::Address | Slot::Bool => {
                let value = self.read(ptr,32);
                self.validate(slot,value)?;
                value
            }
            Slot::Tuple(ts) => {
                let (values,next) = self.decode_tuple::<MATERIALIZE>(ts,ptr,end)?;
                if slot.dynamic() {
                    self.set(tail,next);
                }
                if MATERIALIZE { self.sequence(&values) } else { ptr }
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
                if elem.unrestricted() && (count.is_none() || !MATERIALIZE) {
                    if slot.dynamic() { self.set(tail,next); }
                    return Ok(ptr);
                }
                let result = if MATERIALIZE {
                    let dest = self.copy(HP);
                    self.append(n,32);
                    dest
                } else { ptr };
                if let Some(fields) = record_fields(elem) {
                    if MATERIALIZE { self.reserve(size); }
                    self.isolated(|| {
                        self.set(tail, start);
                        let done = self.label();
                        let fail = self.label();
                        self.dup(n, 32);
                        self.push_word(0);
                        self.op(EQ);
                        self.branch_top(done);
                        self.dup(end, 32);
                        self.push_word(32);
                        self.op(SUB);
                        let limit = self.take();
                        let output = if MATERIALIZE {
                            RecordOutput::Materialize(self.add(result, 32))
                        } else { RecordOutput::Ignore };
                        let last = self.walk_records(start, n, limit, fields, output, fail);
                        self.dup(last, 32);
                        self.push_word(32);
                        self.op(ADD);
                        self.store(tail);
                        self.jump(done);
                        self.mark(fail);
                        self.pair(0, 0, REVERT);
                        self.mark(done);
                        Ok(())
                    })?;
                    return Ok(result);
                }
                if MATERIALIZE { self.reserve(self.scale(n,true)); }
                self.repeat(n,|i| {
                    let pos = self.bin(start,ADD,self.bin(i,MUL,stride));
                    let value = self.decode_slot::<MATERIALIZE>(elem,start,pos,next,end)?;
                    if MATERIALIZE { self.write(self.element(result,i),value,32); }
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

pub(super) fn record_fields(elem: &Slot) -> Option<&[Slot]> {
    let Slot::Tuple(fields) = elem else { return None };
    if fields.len() > 16 || !fields.iter().any(Slot::dynamic) ||
        !fields.iter().all(|s| matches!(s, Slot::Bytes | Slot::String | Slot::Address |
            Slot::Bool | Slot::Uint(_) | Slot::Int(256))) { return None; }
    Some(fields)
}

fn project_array(v: &mut Value, id: Local, valid: &mut bool) {
    if matches!(&v.value, Expr::Field { base, index: 0 } if analysis::local(base) == Some(id)) {
        v.value = Expr::Local(id);
    } else if analysis::local(v) == Some(id) {
        *valid = false;
    } else {
        analysis::children(v, |child| project_array(child, id, valid));
    }
}

pub(super) fn record_access(rest: &[Stmt], binding: Local, writable: Option<&[Slot]>) -> bool {
    !analysis::any_value(rest, &|v, target| {
        if target && analysis::root(v) == Some(binding) {
            let Some(fields) = writable else { return true };
            let Expr::Field { base, index } = &v.value else { return true };
            if !matches!(&base.value, Expr::Index { base, .. } if analysis::local(base) == Some(binding))
                || values::width(&v.ty).is_none()
                || (!fields.is_empty() && !fields[*index].unrestricted()) { return true; }
        }
        if matches!(&v.value, Expr::Call { target: Target::Builtin(crate::ir::Builtin::Push | crate::ir::Builtin::Pop), args, .. }
            if analysis::root(&args[0]) == Some(binding)) { return true; }
        let mut reads = 0;
        let mut supported = 0;
        analysis::visit(v, &mut |expr| match expr {
            Expr::Local(id) if *id == binding => reads += 1,
            Expr::Call { target: Target::Builtin(crate::ir::Builtin::Len), args, .. }
                if analysis::local(&args[0]) == Some(binding) => supported += 1,
            Expr::Field { base, .. } if let Expr::Index { base, .. } = &base.value
                && analysis::local(base) == Some(binding) => supported += 1,
            _ => (),
        });
        reads != supported
    })
}

enum RecordUse<'a> {
    View,
    Validate,
    Exit(u8),
    Forward(&'a Stmt),
    Field(&'a Value, usize, u8),
}

fn record_use<'a>(rest: &'a [Stmt], binding: Local, slots: &[Slot]) -> Option<RecordUse<'a>> {
    if !analysis::escapes(rest, &[binding]) { return Some(RecordUse::Validate); }
    let (first, after) = rest.split_first()?;
    if analysis::escapes(after, &[binding]) { return None; }
    let value = match first {
        Stmt::Halt(Some(v)) | Stmt::Revert(Some(v)) | Stmt::Decl { value: v, .. } => v,
        Stmt::Return(values) if values.len() == 1 => &values[0],
        _ => return None,
    };
    if let Expr::Call { target: Target::Encode { slots: output, selector: None }, args, .. } = &value.value
        && output.as_slice() == slots && analysis::local(&args[0]) == Some(binding)
    {
        return Some(match first {
            Stmt::Halt(_) => RecordUse::Exit(RETURN),
            Stmt::Revert(_) => RecordUse::Exit(REVERT),
            _ => RecordUse::Forward(first),
        });
    }
    let op = match first {
        Stmt::Halt(_) => RETURN,
        Stmt::Revert(_) => REVERT,
        _ => return None,
    };
    let Expr::Field { base, index: field } = &value.value else { return None };
    let Expr::Index { base, index, .. } = &base.value else { return None };
    if analysis::local(base) != Some(binding) || analysis::references(index, binding)
        || values::width(&value.ty) != Some(32) { return None; }
    Some(RecordUse::Field(index, *field, op))
}

impl Generator<'_> {
    fn edit_records(&self, scope: &Scope, input: Reg, id: Local, slots: &[Slot], rest: &[Stmt]) -> Result<bool> {
        let Some((exit, body)) = rest.split_last() else { return Ok(false) };
        let Some(RecordUse::Exit(op)) = record_use(std::slice::from_ref(exit), id, slots) else { return Ok(false) };
        if !analysis::any_value(body, &|v, write| write && analysis::root(v) == Some(id)) { return Ok(false); }
        let (elem, paired) = match slots {
            [Slot::Array(elem, None)] => (elem, false),
            [Slot::Tuple(parts)] => {
                let [Slot::Array(elem, None), Slot::Bytes | Slot::String] = &parts[..]
                    else { return Ok(false) };
                (elem, true)
            }
            _ => return Ok(false),
        };
        let Some(fields) = record_fields(elem) else { return Ok(false) };
        if fields.iter().filter(|s| s.dynamic()).count() != 1 { return Ok(false); }
        let mut edits = body.to_vec();
        if paired {
            let mut valid = true;
            for stmt in &mut edits {
                analysis::values_mut(stmt, &mut |v| project_array(v, id, &mut valid));
            }
            if !valid { return Ok(false); }
        }
        if !record_access(&edits, id, Some(fields)) { return Ok(false); }
        let a = &self.a;
        a.isolated(|| {
            let length = if paired {
                a.validate_record_pair(input, fields)
            } else {
                a.validate_records(input, fields, false).2
            };
            let output = a.copy(HP);
            a.append_mem(input, a.add(length, 32));
            let mut inner = scope.clone();
            inner.vars.insert(id, a.add(output, if paired { 128 } else { 64 }));
            inner.record_views.insert(id, fields.len() as u32 * 32);
            self.block(&inner, &edits)?;
            let (ptr, size) = a.framed_range(output, length, false);
            a.dup(ptr, 4);
            a.dup(size, 4);
            a.op(op);
            Ok(())
        })?;
        Ok(true)
    }

    pub(super) fn record_view(&self, scope: &mut Scope, body: &[Stmt]) -> Result<usize> {
        if self.checked_wire_reply(scope, body)? { return Ok(body.len()); }
        let [Stmt::Decl { binding, value }, rest @ ..] = body else { return Ok(0) };
        let Expr::Call { target: Target::Decode { slots, selector: None }, args, .. } = &value.value
            else { return Ok(0) };
        if let Some(source) = analysis::local(&args[0]) {
            let consumed = self.wire_exit(scope, source, *binding, slots, rest, false)?;
            if consumed > 0 { return Ok(consumed); }
            if self.projected_reply(scope, source, *binding, slots, rest)? {
                return Ok(body.len());
            }
        }
        if let Some(source) = analysis::local(&args[0])
            && self.edit_records(scope, scope.vars[&source], *binding, slots, rest)?
        {
            return Ok(body.len());
        }
        let [Slot::Array(elem, None)] = slots.as_slice() else { return Ok(0) };
        let Some(fields) = record_fields(elem) else { return Ok(0) };
        let Some(source) = analysis::local(&args[0]) else { return Ok(0) };
        let mut usage = match record_use(rest, *binding, slots) {
            Some(usage) => usage,
            None if fields.iter().filter(|s| s.dynamic()).count() == 1
                && record_access(rest, *binding, None) => RecordUse::View,
            None => return Ok(0),
        };
        if matches!(usage, RecordUse::Validate) {
            match rest.first() {
                Some(Stmt::Halt(Some(v))) if analysis::local(v) == Some(source) =>
                    usage = RecordUse::Exit(RETURN),
                Some(Stmt::Revert(Some(v))) if analysis::local(v) == Some(source) =>
                    usage = RecordUse::Exit(REVERT),
                _ => (),
            }
        }
        let input = scope.vars[&source];
        self.a.isolated(|| {
            let (base, count, length) = self.a.validate_records(input, fields, false);
            if let RecordUse::Exit(op) = usage {
                let (ptr, size) = self.a.framed_range(input, length, false);
                self.a.dup(ptr, 4);
                self.a.dup(size, 4);
                self.a.op(op);
            }
            if let RecordUse::Field(index, field, op) = usage {
                let i = self.expr(scope, index)?;
                self.a.dup(i, 32);
                self.a.dup(count, 32);
                self.a.op(LT);
                self.a.require_top();
                let offset = self.a.bin(base, ADD, self.a.scale(i, true));
                let row = self.a.bin(base, ADD, self.a.length(offset));
                let ptr = self.a.add(row, field as u32 * 32);
                self.a.dup(ptr, 4);
                self.a.push(&32u32.to_be_bytes());
                self.a.op(op);
            }
            Ok(())
        })?;
        match usage {
            RecordUse::View => {
                scope.vars.insert(*binding, self.a.add(input, 64));
                scope.record_views.insert(*binding, fields.len() as u32 * 32);
                Ok(1)
            }
            RecordUse::Validate => Ok(1),
            RecordUse::Field(..) | RecordUse::Exit(_) => Ok(2),
            RecordUse::Forward(stmt) => {
                let mut forward = stmt.clone();
                analysis::values_mut(&mut forward, &mut |v| *v = args[0].clone());
                self.statement(scope, &forward)?;
                Ok(2)
            }
        }
    }
}

impl Asm {
    pub(super) fn read_words(&self, ptr: Reg, words: u32) -> Reg {
        let size = words * 32;
        self.dup(ptr, 4);
        self.push(&size.to_be_bytes());
        self.op(DUP);
        self.store_words(words)
    }

    fn require_bits(&self, value: Reg, bits: u32) {
        if bits == 256 { return; }
        let mut limit = [0u8; 32];
        limit[31 - bits as usize / 8] = 1 << (bits % 8);
        self.dup(value, 32);
        self.push(&limit);
        self.op(LT);
        self.require_top();
    }

    pub(super) fn validate_records(&self, input: Reg, fields: &[Slot], materialize: bool) -> (Reg, Reg, Reg) {
        self.validate_flat(input, fields, (!materialize).then_some(RecordOutput::Ignore), FlatInput::Unchecked)
    }

    fn validate_flat(&self, input: Reg, fields: &[Slot], terminal: Option<RecordOutput<'_>>, mode: FlatInput) -> (Reg, Reg, Reg) {
        let fail = self.label();
        let done = self.label();
        let valid = self.label();
        self.load_word(input);
        self.push_word(64);
        self.op(LT);
        self.branch_top(fail);
        let length = self.read_words(input, 3);
        self.expect_word(length + 32, 32);
        let count = length + 64;
        if terminal.is_none() { self.append(count, 32); }
        let single = mode == FlatInput::AlignedWithSingletonPath && matches!(terminal, Some(RecordOutput::Ignore))
            && fields.iter().filter(|slot| slot.dynamic()).count() == 1;
        if !single {
            self.dup(count, 32);
            self.push_word(0);
            self.op(EQ);
            self.branch_top(done);
        }
        if mode == FlatInput::Unchecked {
            self.dup(length, 32);
            self.push_word(32);
            self.op(MOD);
            self.push_word(0);
            self.op(GT);
            self.branch_top(fail);
        }
        self.dup(input, 32);
        self.push_word(96);
        self.op(ADD);
        self.dup(input, 32);
        self.dup(length, 32);
        self.op(ADD);
        let base = self.store_words(2);
        let end = base + 32;
        if single {
            let many = self.label();
            self.dup(count, 32);
            self.push_word(1);
            self.op(GT);
            self.branch_top(many);
            self.dup(count, 32);
            self.push_word(0);
            self.op(EQ);
            self.branch_top(done);
            self.temporaries(|| self.validate_single_record(base, end, fields, RecordOutput::Ignore, fail));
            self.jump(valid);
            self.mark(many);
        }
        self.require_bits(count, 32);
        let output = terminal.unwrap_or_else(|| {
            self.dup(count, 32);
            self.push_word(32);
            self.op(MUL);
            let size = self.take();
            self.dup(size, 32);
            self.push_word(64);
            self.op(ADD);
            self.dup(length, 32);
            self.op(GT);
            self.branch_top(fail);
            let dest = self.copy(HP);
            self.reserve(size);
            RecordOutput::Materialize(dest)
        });
        let last = if matches!(output, RecordOutput::Ignore) {
            self.validate_backwards(base, count, end, length, 64, fields, fail)
        } else {
            self.walk_records(base, count, end, fields, output, fail)
        };
        self.dup(last, 32);
        self.dup(end, 32);
        self.op(EQ);
        self.branch_top(valid);
        self.mark(fail);
        self.pair(0, 0, REVERT);
        self.mark(done);
        self.expect_word(length, 64);
        self.mark(valid);
        (base, count, length)
    }

    fn require_padding(&self, row: Reg, len: Reg) {
        self.load_word(row);
        self.require_padding_top(len);
    }

    fn require_padding_top(&self, len: Reg) {
        self.dup(len, 32);
        self.push_word(1);
        self.op(SUB);
        self.push_word(31);
        self.op(AND);
        self.push_word(1);
        self.op(ADD);
        self.push_word(8);
        self.op(MUL);
        self.op(SHL);
        self.push_word(0);
        self.op(EQ);
        self.require_top();
    }

    fn validate_backwards(&self, base: Reg, count: Reg, end: Reg, length: Reg, header: u32, fields: &[Slot], fail: Label) -> Reg {
        let width = fields.len() as u32 * 32;
        self.dup(length, 32);
        self.push_word(header + 32 + width);
        self.op(SUB);
        self.dup(base, 32);
        self.dup(count, 32);
        self.push_word(32);
        self.op(MUL);
        self.op(ADD);
        self.push_word(32);
        self.op(SUB);
        let limit = self.store_words(2);
        let last = limit + 32;
        self.dup(last, 32);
        self.push_word(width + 32);
        self.op(ADD);
        self.dup(end, 32);
        self.op(GT);
        self.branch_top(fail);
        let cursor = self.copy(last);
        let next = self.label();
        self.mark(next);
        self.load_word(cursor);
        self.dup(limit, 32);
        self.op(GT);
        self.branch_top(fail);
        self.dup(base, 32);
        self.load_word(cursor);
        self.op(ADD);
        let row = self.reg();
        self.pair(row, 32, SWAP);
        self.dup(row, 4);
        self.push(&(width + 32).to_be_bytes());
        self.op(DUP);
        let head = self.store_words(fields.len() as u32 + 2) + 32;
        let tails = self.check_head(head, fields);
        let mut mask = [255; 32];
        mask[31] = 224;
        let mut len = head + width;
        for (i, pair) in tails.windows(2).enumerate() {
            self.require_bits(len, 32);
            self.dup(len, 32);
            self.push_word(if i == 0 { width + 63 } else { 63 });
            self.op(ADD);
            self.push(&mask);
            self.op(AND);
            if i != 0 {
                self.dup(pair[0], 32);
                self.op(ADD);
            }
            self.dup(pair[1], 32);
            self.op(EQ);
            self.require_top();
            self.dup(row, 32);
            self.dup(pair[1], 32);
            self.op(ADD);
            self.push_word(32);
            self.op(SUB);
            let ptr = self.take();
            self.dup(ptr, 32);
            self.push_word(32);
            self.op(ADD);
            self.dup(end, 32);
            self.op(GT);
            self.branch_top(fail);
            let adjacent = self.read_words(ptr, 2);
            self.dup(adjacent, 32);
            self.require_padding_top(len);
            len = adjacent + 32;
        }
        self.require_bits(len, 32);
        self.require_padding(end, len);
        self.dup(row, 32);
        self.push_word(32);
        self.op(SUB);
        self.pair(end, 32, SWAP);
        self.dup(row, 32);
        self.op(SUB);
        self.dup(len, 32);
        self.push_word(if tails.len() == 1 { width + 31 } else { 31 });
        self.op(ADD);
        self.push(&mask);
        self.op(AND);
        if tails.len() > 1 {
            self.dup(*tails.last().unwrap(), 32);
            self.op(ADD);
        }
        self.op(EQ);
        self.require_top();
        self.dup(cursor, 32);
        self.push_word(32);
        self.op(SUB);
        self.pair(cursor, 32, SWAP);
        self.dup(base, 32);
        self.op(GT);
        self.branch_top(next);
        last
    }

    fn record_head(&self, row: Reg, fields: &[Slot]) -> (Reg, Vec<Reg>) {
        let head = self.read_words(row, fields.len() as u32 + 1);
        (head, self.check_head(head, fields))
    }

    fn check_head(&self, head: Reg, fields: &[Slot]) -> Vec<Reg> {
        let mut tails = Vec::new();
        for (i, slot) in fields.iter().enumerate() {
            let r = head + i as u32 * 32;
            match slot {
                Slot::Bytes | Slot::String => {
                    if tails.is_empty() { self.expect_word(r, fields.len() as u32 * 32); }
                    tails.push(r);
                }
                Slot::Address => self.require_bits(r, 160),
                Slot::Bool => self.require_bits(r, 1),
                Slot::Uint(n) => self.require_bits(r, *n),
                Slot::Int(256) => (),
                _ => unreachable!(),
            }
        }
        tails
    }

    fn validate_single_record(&self, base: Reg, end: Reg, fields: &[Slot], output: RecordOutput<'_>, fail: Label) {
        let width = fields.len() as u32 * 32;
        self.dup(base, 32);
        self.push_word(32 + width);
        self.op(ADD);
        self.dup(end, 32);
        self.op(GT);
        self.branch_top(fail);
        let offset = self.read_words(base, fields.len() as u32 + 2);
        self.expect_word(offset, 32);
        let head = offset + 32;
        let tails = self.check_head(head, fields);
        let mut len = head + width;
        let mut last = base;
        let mut values = std::array::from_fn::<_, 16, _>(|i| head + i as u32 * 32);
        for i in 0..tails.len() {
            values[((tails[i] - head) / 32) as usize] = len;
            self.require_bits(len, 32);
            self.dup(last, 32);
            self.dup(len, 32);
            self.push_word(if i == 0 { width + 63 } else { 63 });
            self.op(ADD);
            let mut mask = [255; 32];
            mask[31] = 224;
            self.push(&mask);
            self.op(AND);
            self.op(ADD);
            if let Some(&next) = tails.get(i + 1) {
                last = self.take();
                self.dup(last, 32);
                self.dup(base, 32);
                self.op(SUB);
                self.dup(next, 32);
                self.op(EQ);
                self.require_top();
                self.dup(last, 32);
                self.push_word(32);
                self.op(ADD);
                self.dup(end, 32);
                self.op(GT);
                self.branch_top(fail);
                let adjacent = self.read_words(last, 2);
                self.dup(adjacent, 32);
                self.require_padding_top(len);
                len = adjacent + 32;
            } else {
                self.dup(end, 32);
                self.op(EQ);
                self.require_top();
                self.require_padding(end, len);
            }
        }
        self.sum_record(output, &values);
    }

    fn walk_records(&self, base: Reg, count: Reg, end: Reg, fields: &[Slot], output: RecordOutput<'_>, fail: Label) -> Reg {
        let width = fields.len() as u32 * 32;
        let next = self.label();
        self.dup(base, 32);
        self.dup(base, 32);
        self.dup(count, 32);
        self.push_word(32);
        self.op(MUL);
        self.op(ADD);
        self.push_word(32);
        self.op(SUB);
        let cursor = self.store_words(2);
        let last = cursor + 32;
        let row = self.copy(last);
        self.mark(next);
        self.dup(row, 32);
        self.push_word(32);
        self.op(ADD);
        self.pair(row, 32, SWAP);
        self.push_word(width + 32);
        self.op(ADD);
        self.dup(end, 32);
        self.op(GT);
        self.branch_top(fail);
        let (head, tails) = self.record_head(row, fields);
        if let RecordOutput::Increment { field, amount } = output {
            let offset = field as u32 * 32;
            let target = if offset == 0 { row } else { self.add(row, offset) };
            self.dup(head + offset, 32);
            self.push_word(amount);
            self.op(ADD);
            self.dup(target, 4);
            self.push(&32u32.to_be_bytes());
            self.op(SWAP);
            self.pop_top(32);
        }
        if let RecordOutput::Materialize(out) = output {
            self.write(out, HP, 32);
            self.dup(out, 32);
            self.push_word(32);
            self.op(ADD);
            self.store(out);
            self.push_word(fields.len() as u32);
            for (i, field) in fields.iter().enumerate() {
                if field.dynamic() {
                    self.dup(row, 32);
                    if tails.len() == 1 {
                        self.push_word(width);
                    } else {
                        self.dup(head + i as u32 * 32, 32);
                    }
                    self.op(ADD);
                } else {
                    self.dup(head + i as u32 * 32, 32);
                }
            }
            self.bump(width + 32);
        }
        let mut len = head + width;
        let mut values = std::array::from_fn::<_, 16, _>(|i| head + i as u32 * 32);
        for (i, &offset) in tails.iter().enumerate() {
            values[((offset - head) / 32) as usize] = len;
            self.require_bits(len, 32);
            self.dup(row, 32);
            self.dup(len, 32);
            self.push_word(if i == 0 { width + 31 } else { 63 });
            self.op(ADD);
            let mut mask = [255; 32];
            mask[31] = 224;
            self.push(&mask);
            self.op(AND);
            self.op(ADD);
            self.pair(row, 32, SWAP);
            if i == 0 {
                self.dup(base, 32);
                self.op(SUB);
                self.load_word(cursor);
                self.op(EQ);
                self.require_top();
            } else {
                self.pop_top(32);
            }
            self.dup(row, 32);
            if i + 1 < tails.len() {
                self.push_word(32);
                self.op(ADD);
            }
            self.dup(end, 32);
            self.op(GT);
            self.branch_top(fail);
            if let Some(&next_offset) = tails.get(i + 1) {
                self.dup(len, 32);
                self.push_word(if i == 0 { width + 63 } else { 63 });
                self.op(ADD);
                self.push(&mask);
                self.op(AND);
                if i != 0 {
                    self.dup(offset, 32);
                    self.op(ADD);
                }
                self.dup(next_offset, 32);
                self.op(EQ);
                self.require_top();
                let adjacent = self.read_words(row, 2);
                self.dup(adjacent, 32);
                self.require_padding_top(len);
                len = adjacent + 32;
            } else {
                self.require_padding(row, len);
            }
        }
        self.sum_record(output, &values);
        self.dup(cursor, 32);
        self.push_word(32);
        self.op(ADD);
        self.pair(cursor, 32, SWAP);
        self.dup(last, 32);
        self.op(LT);
        self.branch_top(next);
        row
    }

    fn sum_record(&self, output: RecordOutput<'_>, values: &[Reg; 16]) {
        if let RecordOutput::Sum { total, columns, selected } = output {
            let skip = selected.map(|(slot, wanted)| {
                let skip = self.label();
                let add = self.label();
                self.dup(slot, 32);
                self.dup(wanted, 32);
                self.op(EQ);
                self.branch_top(add);
                self.jump(skip);
                self.mark(add);
                skip
            });
            self.dup(total, 32);
            for &column in columns {
                self.dup(values[column], 32);
                self.op(ADD);
            }
            self.store(total);
            if let Some(skip) = skip { self.mark(skip); }
        }
    }
}
