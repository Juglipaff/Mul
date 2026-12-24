use super::*;

pub(super) enum SnapshotExit {
    Append { last: Reg, kept: Reg },
    Concat { current: Reg },
    AddIndex { offset: u32, stop: Reg, length: Reg },
}

enum RecordPart {
    Scalar(Reg, u32),
    Frame(Reg),
    Bytes { len: Reg, data: Reg },
}

enum RecordSize {
    Fixed(u32),
    Dynamic(Reg),
}

impl Asm {
    fn emit_record(&self, parts: Vec<RecordPart>) {
        for part in parts {
            match part {
                RecordPart::Scalar(start, size) => self.pair(start, size, DUP),
                RecordPart::Frame(size) => self.push_prefix(size),
                RecordPart::Bytes { len, data } => {
                    self.push_prefix(len);
                    self.dup(data, 4);
                    self.dup(len, 4);
                    self.op(DUP);
                }
            }
        }
    }

    fn append_frame_size(&self, size: Reg) {
        self.dup(HP, 32);
        self.dup(size, 32);
        self.op(ADD);
        self.push_word(4);
        self.op(ADD);
        self.store(HP);
    }
}

fn scalar_part(parts: &mut Vec<RecordPart>, field: Reg, width: u32) {
    let start = field + 32 - width;
    if let Some(RecordPart::Scalar(offset, size)) = parts.last_mut()
        && *offset + *size == start
    {
        *size += width;
    } else {
        parts.push(RecordPart::Scalar(start, width));
    }
}

pub(super) enum Slot {
    Field { offset: u32, size: u32 },
    Index(Reg),
}

pub(super) struct Place {
    pub root: Reg,
    pub path: Vec<(Reg, Slot)>,
}

impl Place {
    pub fn get(&self, a: &Asm) -> Reg {
        match self.path.last() {
            Some((base, Slot::Field { offset, .. })) => a.read(a.add(*base, *offset), 32),
            Some((base, Slot::Index(index))) => a.read(a.element(*base, *index), 32),
            None => self.root,
        }
    }
}

impl Asm {
    pub fn length(&self, ptr: Reg) -> Reg {
        self.read(ptr,32)
    }

    pub fn element(&self, ptr: Reg, i: Reg) -> Reg {
        self.dup(ptr, 32);
        self.dup(i, 32);
        self.push_word(1);
        self.op(ADD);
        self.push_word(32);
        self.op(MUL);
        self.op(ADD);
        self.take()
    }

    pub(super) fn each_slot(&self, ptr: Reg, count: Reg, body: impl FnOnce(Reg) -> Result<()>) -> Result<()> {
        let mark = self.checkpoint();
        let cursor = self.copy(ptr);
        self.dup(count, 32);
        self.push_word(32);
        self.op(MUL);
        self.dup(ptr, 32);
        self.op(ADD);
        let limit = self.take();
        let head = self.label();
        let done = self.label();
        self.mark(head);
        self.dup(cursor, 32);
        self.push_word(32);
        self.op(ADD);
        self.pair(cursor, 32, SWAP);
        self.dup(limit, 32);
        self.op(EQ);
        self.branch_top(done);
        body(cursor)?;
        self.jump(head);
        self.mark(done);
        self.release(mark, &[]);
        Ok(())
    }

    pub fn sequence(&self, regs: &[Reg]) -> Reg {
        let start = self.copy(HP);
        self.push_word(regs.len() as u32);
        for r in regs {
            self.dup(*r,32);
        }
        self.bump(32*(regs.len() as u32+1));
        start
    }

    pub fn blob(&self, data: &[u8]) -> Reg {
        let ptr = self.copy(HP);
        let mut payload = vec![0;28];
        payload.extend((data.len() as u32).to_be_bytes());
        payload.extend(data);
        self.push(&payload);
        self.bump(payload.len() as u32);
        ptr
    }

    pub fn wrap(&self, r: Reg, width: u32) -> Reg {
        let ptr = self.copy(HP);
        self.push_word(width);
        self.dup(r, width);
        self.bump(32 + width);
        ptr
    }

    pub fn scale(&self, count: Reg, array: bool) -> Reg {
        if !array { return count; }
        self.dup(count, 32);
        self.push_word(32);
        self.op(MUL);
        self.take()
    }

    pub fn slice(&self, ptr: Reg, from: Reg, len: Reg, array: bool, check_bounds: bool) -> Reg {
        if check_bounds {
            let n = self.length(ptr);
            self.temporaries(|| self.require(self.le(from,n)));
            self.temporaries(|| self.require(self.le(len,self.bin(n,SUB,from))));
        }
        let pos = self.bin(self.add(ptr,32),ADD,self.scale(from,array));
        let result = self.copy(HP);
        self.append(len,32);
        self.append_mem(pos,self.scale(len,array));
        result
    }

    pub fn concat(&self, x: Reg, y: Reg, array: bool) -> Reg {
        let nx = self.length(x);
        let ny = self.length(y);
        let result = self.copy(HP);
        self.append(self.bin(nx,ADD,ny),32);
        self.append_mem(self.add(x,32),self.scale(nx,array));
        self.append_mem(self.add(y,32),self.scale(ny,array));
        result
    }

    pub fn hash(&self, ptr: Reg, len: Reg) -> Reg {
        self.dup(ptr,4);
        self.dup(len,4);
        self.op(SHA3);
        self.take()
    }

    pub(super) fn push_prefix(&self, count: Reg) {
        for i in 0..4 {
            self.pair(count+31-i, 1, DUP);
        }
    }

    fn bounded_prefix(&self, value: Reg, maximum: u32) {
        let bytes = (32 - maximum.leading_zeros()).div_ceil(8);
        for i in 0..bytes { self.pair(value+31-i,1,DUP); }
        if bytes < 4 { self.push(&[0;4][bytes as usize..]); }
    }

    const ROW_HEADER: u32 = 20 + 32 + 4;
    const EMPTY_ROW: u32 = 4 + Self::ROW_HEADER;
    const EMPTY_PAIR: u32 = 4 + 2 * Self::EMPTY_ROW;
    const EMPTY_ROOTS: u32 = 2 * Self::EMPTY_PAIR + Self::EMPTY_ROW + 4;

    pub(super) fn empty_retained_rows(&self, digest: Option<Reg>, start: u32) {
        let digest_size = if digest.is_some() { 32 } else { 0 };
        let size = Self::EMPTY_ROOTS + digest_size;
        self.push(&size.to_le_bytes());
        self.push(&2u32.to_le_bytes());
        self.push(&Self::ROW_HEADER.to_le_bytes());
        self.op(ADDRESS);
        self.push(&[0;36]);
        self.pair(start+8,Self::EMPTY_ROW,DUP);
        self.pair(start+4,Self::EMPTY_PAIR,DUP);
        self.pair(start+8,Self::EMPTY_ROW,DUP);
        self.push(&digest_size.to_le_bytes());
        if let Some(digest) = digest { self.dup(digest,32); }
        self.pair(start,size+4,RETURN);
    }

    pub(super) fn emit_retained_rows(
        &self, ids: [Reg;5], digest: Reg, pool: u32, width: Reg, factor: u32,
        suffix: &[u8], start: u32,
    ) {
        self.dup(width,32);
        self.push_word(1);
        self.op(ADD);
        let divisor = start;
        self.push(&[0;31]);
        self.push_word(0);
        self.dup(ids[4],32);
        self.op(LT);
        if suffix.len() != 1 {
            self.push_word(suffix.len() as u32);
            self.op(MUL);
        }
        let extra = divisor+32;
        let mut next = extra+32;
        let mut parts = Vec::with_capacity(ids.len());
        for (i,&id) in ids.iter().enumerate() {
            self.dup(id,32);
            if factor != 1 { self.push_word(factor); self.op(MUL); }
            self.dup(divisor,32);
            self.op(MOD);
            let count = next;
            next += 32;
            let len = if i+1 == ids.len() {
                self.dup(count,32);
                self.dup(extra,32);
                self.op(ADD);
                next += 32;
                count+32
            } else { count };
            self.dup(len,32);
            self.push_word(Self::ROW_HEADER);
            self.op(ADD);
            parts.push((count,len,next));
            next += 32;
        }
        let fixed = Self::EMPTY_ROOTS + 32;
        self.push_word(fixed);
        for &(_,len,_) in &parts { self.dup(len,32); self.op(ADD); }
        let size = next;
        self.dup(size,32);
        self.push_word(4);
        self.op(ADD);
        let total = size+32;
        let tail = total+32;
        if !suffix.is_empty() { self.push(suffix); }
        let out = tail+suffix.len() as u32;
        let max_width = start.checked_sub(pool).unwrap_or(u16::MAX as u32).min(u16::MAX as u32);
        self.bounded_prefix(size,fixed+max_width*ids.len() as u32+suffix.len() as u32);
        for (i, (count,len,row_size)) in parts.into_iter().enumerate() {
            if i == 0 || i == 2 { self.push(&2u32.to_le_bytes()); }
            let last = i+1 == ids.len();
            let max_memo = max_width + if last { suffix.len() as u32 } else { 0 };
            self.bounded_prefix(row_size,Self::ROW_HEADER+max_memo);
            self.op(ADDRESS);
            self.dup(ids[i],32);
            self.bounded_prefix(len,max_memo);
            self.push(&pool.to_be_bytes());
            self.dup(count,4);
            self.op(DUP);
            if last && !suffix.is_empty() {
                self.push(&tail.to_be_bytes());
                self.dup(extra,4);
                self.op(DUP);
            }
        }
        self.push(&32u32.to_le_bytes());
        self.dup(digest,32);
        self.push(&out.to_be_bytes());
        self.dup(total,4);
        self.op(RETURN);
    }
}

pub(super) fn width(ty: &Ty) -> Option<u32> {
    match ty {
        Ty::Uint | Ty::Sint => Some(32),
        Ty::Bool => Some(1),
        Ty::Address => Some(20),
        _ => None,
    }
}

fn literal_header(v: &Value) -> Option<(Vec<u8>, Local)> {
    let Expr::Call { target: Target::Constructor, args, .. } = &v.value else { return None };
    let (tail, fields) = args.split_last()?;
    if tail.ty != Ty::Bytes { return None; }
    let mut data = Vec::new();
    for field in fields {
        let Expr::Constant(bytes) = &field.value else { return None };
        if width(&field.ty)? as usize != bytes.len() || data.len() > 256 { return None; }
        data.extend(bytes);
    }
    Some((data, analysis::local(tail)?))
}

impl Generator<'_> {
    pub(super) fn conditional_row_output(&self, scope: &Scope, body: &[Stmt]) -> Result<bool> {
        use analysis::local;
        let [Stmt::Decl { binding: root, value }, aliases @ ..,
            Stmt::If { condition, then_body, else_branch: None }, Stmt::Halt(Some(result))] = body
            else { return Ok(false) };
        let Expr::Array(items) = &value.value else { return Ok(false) };
        let [Stmt::Assign { target, value: replacement }] = then_body.as_slice() else { return Ok(false) };
        let Expr::Index { base, index, .. } = &target.value else { return Ok(false) };
        let Expr::Constant(index) = &index.value else { return Ok(false) };
        let Expr::Call { target: Target::Constructor, args, .. } = &result.value else { return Ok(false) };
        if !matches!(value.ty, Ty::Array(_, None)) || items.len() > 8 || args.len() > 8
            || local(base) != Some(*root) || index.len() != 32 || index[..31] != [0;31]
            || !mutation::scalar(condition) { return Ok(false); }
        let pos = index[31] as usize;
        let Some(rows) = items.iter().map(literal_header).collect::<Option<Vec<_>>>() else { return Ok(false) };
        let Some((header, next)) = literal_header(replacement) else { return Ok(false) };
        let Some((old, id)) = rows.get(pos) else { return Ok(false) };
        if *old != header || !scope.vars.contains_key(&next) { return Ok(false); }
        let mut equal = vec![*root];
        for stmt in aliases {
            match stmt {
                Stmt::Decl { binding, value: init } if init.ty == value.ty => {
                    let same = match &init.value {
                        Expr::Local(id) => equal.contains(id),
                        Expr::Array(xs) => xs.len() == rows.len() && xs.iter().zip(&rows)
                            .all(|(x, row)| literal_header(x).as_ref() == Some(row)),
                        _ => false,
                    };
                    if !same { return Ok(false); }
                    equal.push(*binding);
                }
                Stmt::If { condition, then_body, else_branch: None } if mutation::scalar(condition)
                    && matches!(then_body.as_slice(), [Stmt::Assign { target, value }]
                        if local(target).is_some_and(|k| equal.contains(&k))
                        && local(value).is_some_and(|k| equal.contains(&k))) => (),
                _ => return Ok(false),
            }
        }
        if !args.iter().all(|v| local(v).is_some_and(|k| equal.contains(&k)
            || (v.ty == Ty::Bytes && scope.vars.contains_key(&k)))) { return Ok(false); }
        let a = &self.a;
        let mark = a.checkpoint();
        let changed = a.label();
        let ready = a.label();
        self.stack(scope, condition, 1, 0)?;
        a.branch_top(changed);
        a.dup(scope.vars[id], 32);
        a.jump(ready);
        a.mark(changed);
        a.dup(scope.vars[&next], 32);
        a.mark(ready);
        let selected = a.take();
        let mut fixed = 0u32;
        let mut parts = Vec::new();
        let mut lengths = HashMap::new();
        for arg in args {
            let source = local(arg).unwrap();
            fixed += 4;
            if arg.ty == Ty::Bytes {
                let ptr = scope.vars[&source];
                lengths.entry(ptr).or_insert_with(|| (a.length(ptr), a.add(ptr,32)));
                parts.push((None, ptr, None));
            } else {
                parts.push((None, 0, None));
                for (k, (head, bytes)) in rows.iter().enumerate() {
                    let ptr = if source == *root && k == pos { selected } else { scope.vars[bytes] };
                    let (len, _) = *lengths.entry(ptr).or_insert_with(|| (a.length(ptr), a.add(ptr,32)));
                    fixed += 8 + head.len() as u32;
                    parts.push((Some(head), ptr, Some(a.add(len, 4 + head.len() as u32))));
                }
            }
        }
        a.push_word(fixed);
        for &(_, ptr, _) in &parts {
            if ptr != 0 { a.dup(lengths[&ptr].0, 32); a.op(ADD); }
        }
        let len = a.take();
        let total = a.add(len, 4);
        a.push_prefix(len);
        for (head, ptr, size) in parts {
            if ptr == 0 { a.push(&(rows.len() as u32).to_le_bytes()); continue; }
            if let (Some(data), Some(size)) = (head, size) {
                a.push_prefix(size);
                if !data.is_empty() { a.push(data); }
            }
            let (n, data) = lengths[&ptr];
            a.push_prefix(n);
            a.dup(data,4);
            a.dup(n,4);
            a.op(DUP);
        }
        a.dup(HP,4);
        a.dup(total,4);
        a.op(RETURN);
        a.release(mark, &[]);
        Ok(true)
    }

    pub(super) fn index(&self, scope: &Scope, value: &Value, ptr: Reg) -> Result<Reg> {
        let a = &self.a;
        match &value.value {
            Expr::Field { index,.. } => Ok(a.num(u32::try_from(*index)?)),
            Expr::Index { index,check_bounds,.. } => {
                let i = self.read_operand(scope, index)?;
                if *check_bounds {
                    a.dup(i, 32);
                    a.load_word(ptr);
                    a.op(LT);
                    a.require_top();
                }
                Ok(i)
            }
            _ => bail!("expected field or index"),
        }
    }

    pub(super) fn place(&self, scope: &Scope, value: &Value) -> Result<Place> {
        match &value.value {
            Expr::Local(id) => Ok(Place { root: scope.vars[id], path: Vec::new() }),
            Expr::Field { base,.. } | Expr::Index { base,.. } => {
                let mut place = self.place(scope, base)?;
                let ptr = place.get(&self.a);
                let slot = if let Expr::Field { index, .. } = value.value {
                    let bytes = |words: usize| words.checked_add(1)?.checked_mul(32)
                        .and_then(|n| u32::try_from(n).ok());
                    let size = bytes(self.fields[&base.ty].len()).context("record too large")?;
                    let offset = bytes(index).context("field offset too large")?;
                    Slot::Field { offset, size }
                } else {
                    Slot::Index(self.index(scope, value, ptr)?)
                };
                place.path.push((ptr, slot));
                Ok(place)
            }
            _ => bail!("not an assignable location"),
        }
    }

    pub(super) fn replace(&self, place: Place, mut value: Reg) {
        let a = &self.a;
        for (ptr, slot) in place.path.into_iter().rev() {
            let mark = a.checkpoint();
            let copy = a.copy(HP);
            match slot {
                Slot::Field { offset, size } => {
                    let end = offset + 32;
                    let tail = (end < size).then(|| a.add(ptr, end));
                    if offset == 32 {
                        a.push_word(size / 32 - 1);
                    } else {
                        a.dup(ptr, 4);
                        a.push(&offset.to_be_bytes());
                        a.op(DUP);
                    }
                    a.dup(value, 32);
                    if let Some(tail) = tail {
                        a.dup(tail, 4);
                        a.push(&(size - end).to_be_bytes());
                        a.op(DUP);
                    }
                    a.bump(size);
                }
                Slot::Index(index) => {
                    a.load_word(ptr);
                    a.push_word(1);
                    a.op(ADD);
                    a.push_word(32);
                    a.op(MUL);
                    let bytes = a.take();
                    a.append_mem(ptr, bytes);
                    a.write(a.element(copy, index), value, 32);
                }
            }
            a.release(mark, &[copy]);
            value = copy;
        }
        a.set(place.root, value);
    }

    fn dynamic(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Bytes | Ty::Array(_,None) => true,
            Ty::Array(elem,Some(_)) => self.dynamic(elem),
            Ty::Struct { .. } => self.fields[ty].iter().any(|t| self.dynamic(t)),
            _ => false,
        }
    }

    pub(super) fn serialize(&self, r: Reg, ty: &Ty) -> Result<()> {
        let mark = self.a.checkpoint();
        self.serialize_value(r,ty,&mut HashMap::new())?;
        self.a.release(mark,&[]);
        Ok(())
    }

    fn serialize_value(&self, r: Reg, ty: &Ty, active: &mut HashMap<Ty,(Label,Reg)>) -> Result<()> {
        let a = &self.a;
        if let Some(&(entry,input)) = active.get(ty) {
            let size = a.top()-input;
            let resume = a.label();
            a.set(FRAME,HP);
            a.pair(input, size, DUP);
            a.bump(size);
            a.set(input,r);
            a.link(resume);
            a.jump(entry);
            a.mark(resume);
            a.dup(FRAME,4);
            a.push(&size.to_be_bytes());
            a.op(DUP);
            a.pair(input, size, SWAP);
            a.pop_top(size);
            let compacted = a.bin(HP,SUB,a.num(size));
            a.dup(FRAME,4);
            a.push(&size.to_be_bytes());
            a.op(POP);
            a.set(HP,compacted);
            return Ok(());
        }
        if matches!(ty, Ty::Struct { .. }) && self.record_fields(&self.fields[ty]) {
            return self.serialize_record(r, &self.fields[ty]);
        }
        if matches!(ty, Ty::Struct { .. }) && self.dynamic(ty) {
            let fields = &self.fields[ty];
            let leaf = |t: &Ty| *t == Ty::Bytes || width(t).is_some();
            if fields.iter().all(|field| {
                let elem = if let Ty::Array(inner, _) = field { inner.as_ref() } else { field };
                leaf(elem) || (matches!(elem, Ty::Struct { .. }) && self.fields[elem].iter().all(leaf))
            }) {
                return self.serialize_body(r, ty, active);
            }
            a.isolated(|| {
                let entry = a.label();
                let end = a.label();
                let input = a.copy(r);
                active.insert(ty.clone(),(entry,input));
                a.link(end);
                a.mark(entry);
                let link = a.copy(LINK);
                let frame = a.copy(FRAME);
                self.serialize_body(input,ty,active)?;
                active.remove(ty);
                a.set(FRAME,frame);
                a.push(&[1]);
                a.dup(link,4);
                a.op(JUMPI);
                a.mark(end);
                Ok(())
            })
        } else {
            self.serialize_body(r,ty,active)
        }
    }

    fn record_fields(&self, fields: &[Ty]) -> bool {
        fields.iter().all(|ty| match ty {
            Ty::Bytes => true,
            Ty::Struct { .. } => self.record_fields(&self.fields[ty]),
            _ => width(ty).is_some(),
        })
    }

    fn collect_record(&self, r: Reg, fields: &[Ty], parts: &mut Vec<RecordPart>) -> Result<RecordSize> {
        let a = &self.a;
        let first = a.read_words(r, u32::try_from(fields.len())? + 1) + 32;
        let mut tails = 0;
        for (i, ty) in fields.iter().enumerate() {
            if *ty == Ty::Bytes {
                let field = first + i as u32 * 32;
                a.load_word(field);
                a.dup(field, 32);
                a.push_word(32);
                a.op(ADD);
                tails += 2;
            }
        }
        let mut next = if tails == 0 { 0 } else { a.store_words(tails) };
        let header = parts.len();
        let mut fixed = 0u32;
        let mut lengths = Vec::new();
        for (i, ty) in fields.iter().enumerate() {
            let field = first + i as u32 * 32;
            let bytes = match ty {
                Ty::Bytes => {
                    parts.push(RecordPart::Bytes { len: next, data: next + 32 });
                    lengths.push(next);
                    next += 64;
                    4
                }
                Ty::Struct { .. } => {
                    match self.collect_record(field, &self.fields[ty], parts)? {
                        RecordSize::Fixed(n) => n,
                        RecordSize::Dynamic(len) => {
                            lengths.push(len);
                            4
                        }
                    }
                }
                _ => {
                    let n = width(ty).context("expected scalar field")?;
                    scalar_part(parts, field, n);
                    n
                }
            };
            fixed = fixed.checked_add(bytes).context("record too large")?;
        }
        if lengths.is_empty() { return Ok(RecordSize::Fixed(fixed)); }
        a.push_word(fixed);
        for length in lengths {
            a.dup(length, 32);
            a.op(ADD);
        }
        let size = a.take();
        parts.insert(header, RecordPart::Frame(size));
        Ok(RecordSize::Dynamic(size))
    }

    fn serialize_record(&self, r: Reg, fields: &[Ty]) -> Result<()> {
        let a = &self.a;
        a.isolated(|| {
            let mut parts = Vec::new();
            let size = self.collect_record(r, fields, &mut parts)?;
            a.emit_record(parts);
            match size {
                RecordSize::Fixed(0) => (),
                RecordSize::Fixed(n) => a.bump(n),
                RecordSize::Dynamic(len) => a.append_frame_size(len),
            }
            Ok(())
        })
    }

    fn serialize_wire_record(&self, r: Reg, fields: &[Ty], base: Reg, index_native: bool) -> Result<()> {
        let a = &self.a;
        let fixed = fields.iter().try_fold(0u32, |n,t| n.checked_add(width(t).unwrap_or(4)))
            .context("record too large")?;
        a.isolated(|| {
            let words = u32::try_from(fields.len())? + 1;
            if index_native {
                a.dup(HP, 32);
                a.dup(r, 4);
                a.push(&32u32.to_be_bytes());
                a.op(SWAP);
            } else {
                a.load_word(r);
            }
            a.dup(base, 32);
            a.op(ADD);
            a.pair(SCRATCH, 32, SWAP);
            a.dup(SCRATCH, 4);
            a.push(&(words * 32).to_be_bytes());
            a.op(DUP);
            let first = a.reg_group(words);
            a.pair(first, words * 32, SWAP);
            let len = first + (words - 1) * 32;
            a.dup(SCRATCH, 32);
            a.push_word(words * 32);
            a.op(ADD);
            a.dup(len, 32);
            a.push_word(fixed);
            a.op(ADD);
            let data = a.reg_group(2);
            a.pair(data, 64, SWAP);
            a.dup(HP, 32);
            a.dup(data + 32, 32);
            a.op(ADD);
            a.push_word(4);
            a.op(ADD);
            a.pair(HP, 32, SWAP);
            a.push(&((words + 3) * 32 + 28).to_be_bytes());
            a.op(POP);
            let mut parts = vec![RecordPart::Frame(data + 32)];
            for (i, ty) in fields.iter().enumerate() {
                if let Some(n) = width(ty) {
                    scalar_part(&mut parts, first + i as u32 * 32, n);
                } else {
                    parts.push(RecordPart::Bytes { len, data });
                }
            }
            a.emit_record(parts);
            Ok(())
        })
    }

    fn serialize_wire_rows(&self, ptr: Reg, count: Reg, fields: &[Ty], index_native: bool, split: Option<(Reg, Reg)>) -> Result<()> {
        let a = &self.a;
        let base = a.add(ptr, 32);
        a.each_slot(ptr, count, |slot| {
            self.serialize_wire_record(slot, fields, base, index_native)?;
            if let Some((cut, end)) = split {
                let save = a.label();
                let skip = a.label();
                a.dup(slot, 32);
                a.dup(cut, 32);
                a.op(EQ);
                a.branch_top(save);
                a.jump(skip);
                a.mark(save);
                a.set(end, HP);
                a.mark(skip);
            }
            Ok(())
        })
    }

    fn scalar_prefix(fields: &[Ty]) -> Option<(u32, u32)> {
        let [first, rest @ .., Ty::Bytes] = fields else { return None };
        let n = width(first)?;
        if !rest.iter().all(|ty| width(ty) == Some(32)) { return None; }
        Some((32 - n, n + 32 * rest.len() as u32))
    }

    fn index_native_rows(&self, original: Reg, count: Reg, length: Reg, fields: &[Ty]) -> Result<()> {
        let a = &self.a;
        let Some((padding, fixed)) = Self::scalar_prefix(fields) else {
            return self.serialize_wire_rows(original, count, fields, true, None);
        };
        let empty = a.label();
        let done = a.label();
        a.dup(count, 32);
        a.push_word(64 + fields.len() as u32 * 32);
        a.op(MUL);
        a.push_word(64);
        a.op(ADD);
        a.dup(length, 32);
        a.op(EQ);
        a.branch_top(empty);
        self.serialize_wire_rows(original, count, fields, true, None)?;
        a.jump(done);
        a.mark(empty);
        let base = a.add(original, 32 + padding);
        a.each_slot(original, count, |slot| {
            a.dup(HP, 32);
            a.dup(slot, 4);
            a.push(&32u32.to_be_bytes());
            a.op(SWAP);
            a.dup(base, 32);
            a.op(ADD);
            a.pair(SCRATCH, 32, SWAP);
            a.dup(HP, 32);
            a.push_word(fixed + 8);
            a.op(ADD);
            a.pair(HP, 32, SWAP);
            a.push(&60u32.to_be_bytes());
            a.op(POP);
            a.push(&(fixed + 4).to_le_bytes());
            a.dup(SCRATCH, 4);
            a.push(&fixed.to_be_bytes());
            a.op(DUP);
            a.push(&[0; 4]);
            Ok(())
        })?;
        a.mark(done);
        Ok(())
    }

    pub(super) fn exit_record_snapshot(&self, original: Reg, count: Reg, row: &Ty, exit: SnapshotExit) -> Result<()> {
        let a = &self.a;
        let start = a.copy(HP);
        let fields = &self.fields[row];
        match exit {
            SnapshotExit::Append { last, kept } => {
                let cut = a.bin(original, ADD, a.scale(kept, true));
                a.push(&[0; 4]);
                a.push_prefix(count);
                a.bump(8);
                let first = a.copy(HP);
                let end = a.copy(HP);
                self.serialize_wire_rows(original, count, fields, false, Some((cut, end)))?;
                a.push_prefix(a.add(kept, 1));
                a.bump(4);
                a.append_mem(first, a.bin(end, SUB, first));
                self.serialize_record(last, fields)?;
                let size = a.bin(HP, SUB, a.add(start, 4));
                a.push_prefix(size);
                a.dup(start, 4);
                a.push(&4u32.to_be_bytes());
                a.op(SWAP);
                a.pop_top(4);
            }
            SnapshotExit::Concat { current } => {
                a.push_prefix(a.bin(count, ADD, count));
                a.bump(4);
                self.serialize_wire_rows(original, count, fields, false, None)?;
                self.serialize_wire_rows(current, count, fields, false, None)?;
            }
            SnapshotExit::AddIndex { offset, stop, length } => {
                a.push_prefix(a.bin(count, ADD, count));
                a.bump(4);
                let first = a.copy(HP);
                self.index_native_rows(original, count, length, fields)?;
                let size = a.bin(HP, SUB, first);
                a.append_mem(first, size);
                let done = a.label();
                a.dup(stop, 32);
                a.push_word(0);
                a.op(EQ);
                a.branch_top(done);
                let field = a.add(size, 4 + offset);
                a.add_rounds_from_zero(original, count, field, a.num(0), stop);
                a.mark(done);
            }
        }
        let size = a.bin(HP, SUB, start);
        a.dup(start, 4);
        a.dup(size, 4);
        a.op(RETURN);
        Ok(())
    }

    fn serialize_body(&self, r: Reg, ty: &Ty, active: &mut HashMap<Ty,(Label,Reg)>) -> Result<()> {
        let a = &self.a;
        if let Some(n) = width(ty) {
            a.append(r,n);
            return Ok(());
        }
        let sized = self.dynamic(ty) && !matches!(ty,Ty::Array(_,None) | Ty::Bytes);
        let start = sized.then(|| a.copy(HP));
        if sized {
            a.push(&[0;4]);
            a.bump(4);
        }
        match ty {
            Ty::Bytes => {
                let n = a.length(r);
                let data = a.add(r, 32);
                a.push_prefix(n);
                a.dup(data, 4);
                a.dup(n, 4);
                a.op(DUP);
                a.append_frame_size(n);
            }
            Ty::Array(elem,size) => {
                let n = a.length(r);
                if size.is_none() {
                    a.push_prefix(n);
                    a.bump(4);
                }
                if width(elem)==Some(32) {
                    a.append_mem(a.add(r,32),a.scale(n,true));
                } else if matches!(elem.as_ref(), Ty::Struct { .. }) && self.dynamic(elem) {
                    let empty = a.label();
                    a.dup(n, 32);
                    a.push_word(0);
                    a.op(EQ);
                    a.branch_top(empty);
                    a.each_slot(r, n, |slot| self.serialize_value(a.length(slot), elem, active))?;
                    a.mark(empty);
                } else {
                    a.each_slot(r, n, |slot| self.serialize_value(a.length(slot), elem, active))?;
                }
            }
            Ty::Struct { .. } => {
                a.isolated(|| -> Result<()> {
                    let fields = &self.fields[ty];
                    let first = a.read_words(r, u32::try_from(fields.len())? + 1) + 32;
                    let mut previous = None;
                    for (i, t) in fields.iter().enumerate() {
                        let mark = a.checkpoint();
                        let field = first + 32 * i as u32;
                        if let Some(offset) = previous.take() {
                            let duplicate = a.label();
                            let done = a.label();
                            a.dup(field - 32, 32);
                            a.dup(field, 32);
                            a.op(EQ);
                            a.branch_top(duplicate);
                            self.serialize_value(field, t, active)?;
                            a.jump(done);
                            a.mark(duplicate);
                            a.append_mem(offset, a.bin(HP, SUB, offset));
                            a.mark(done);
                        } else if fields.get(i + 1) == Some(t)
                            && matches!(t, Ty::Array(elem, None) if matches!(elem.as_ref(), Ty::Struct { .. }) && self.dynamic(elem))
                        {
                            let offset = a.copy(HP);
                            self.serialize_value(field, t, active)?;
                            a.release(mark, &[offset]);
                            previous = Some(offset);
                            continue;
                        } else {
                            self.serialize_value(field, t, active)?;
                        }
                        a.release(mark, &[]);
                    }
                    Ok(())
                })?;
            }
            _ => bail!("cannot return {ty:?}"),
        }
        if let Some(start) = start {
            let len = a.bin(HP,SUB,a.add(start,4));
            a.push_prefix(len);
            a.dup(start, 4);
            a.push(&4u32.to_be_bytes());
            a.op(SWAP);
            a.pop_top(4);
        }
        Ok(())
    }

    pub(super) fn digest(&self, value: Reg, ty: &Ty) -> Result<Reg> {
        let a = &self.a;
        let ptr = a.copy(HP);
        self.serialize(value,ty)?;
        Ok(a.hash(ptr,a.bin(HP,SUB,ptr)))
    }
}
