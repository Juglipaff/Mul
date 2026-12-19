use super::*;

pub(super) struct Place {
    pub root: Reg,
    pub path: Vec<(Reg,Reg)>,
}

impl Place {
    pub fn get(&self, a: &Asm) -> Reg {
        match self.path.last() {
            Some((base,index)) => a.read(a.element(*base,*index),32),
            None => self.root,
        }
    }
}

impl Asm {
    pub fn length(&self, ptr: Reg) -> Reg {
        self.read(ptr,32)
    }

    pub fn element(&self, ptr: Reg, i: Reg) -> Reg {
        self.bin(self.add(ptr,32),ADD,self.bin(i,MUL,self.num(32)))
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
        self.dup(limit, 32);
        self.op(EQ);
        self.branch_top(done);
        self.dup(cursor, 32);
        self.push_word(32);
        self.op(ADD);
        self.store(cursor);
        body(cursor)?;
        self.jump(head);
        self.mark(done);
        self.release(mark, &[]);
        Ok(())
    }

    pub fn sequence(&self, regs: &[Reg]) -> Reg {
        let start = self.copy(HP);
        let len = self.num(regs.len() as u32);
        self.dup(len,32);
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
        self.append(self.num(width),32);
        self.append(r,width);
        ptr
    }

    pub fn scale(&self, count: Reg, array: bool) -> Reg {
        if array { self.bin(count,MUL,self.num(32)) } else { count }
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

    fn little_endian(&self, count: Reg) -> Reg {
        for i in 0..4 {
            self.pair(count+31-i, 1, DUP);
        }
        self.take_low_four()
    }

    fn take_low_four(&self) -> Reg {
        self.pair(SCRATCH+28, 4, SWAP);
        self.pop_top(4);
        self.push(&[0;28]);
        self.dup(SCRATCH,4);
        self.take()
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

impl Generator<'_> {
    pub(super) fn index(&self, scope: &Scope, value: &Value, ptr: Reg) -> Result<Reg> {
        let a = &self.a;
        match &value.value {
            Expr::Field { index,.. } => Ok(a.num(u32::try_from(*index)?)),
            Expr::Index { index,check_bounds,.. } => {
                let i = self.expr(scope,index)?;
                if *check_bounds { a.require(a.bin(i,LT,a.length(ptr))); }
                Ok(i)
            }
            _ => bail!("expected field or index"),
        }
    }

    pub(super) fn place(&self, scope: &Scope, value: &Value) -> Result<Place> {
        match &value.value {
            Expr::Local(id) => Ok(Place { root: scope.vars[id], path: Vec::new() }),
            Expr::Field { base,.. } | Expr::Index { base,.. } => {
                let mut place = self.place(scope,base)?;
                let ptr = place.get(&self.a);
                place.path.push((ptr,self.index(scope,value,ptr)?));
                Ok(place)
            }
            _ => bail!("not an assignable location"),
        }
    }

    pub(super) fn replace(&self, place: Place, mut value: Reg) {
        let a = &self.a;
        for (ptr,index) in place.path.into_iter().rev() {
            let len = a.length(ptr);
            let copy = a.copy(HP);
            a.append_mem(ptr,a.add(a.scale(len,true),32));
            a.write(a.element(copy,index),value,32);
            value = copy;
        }
        a.set(place.root,value);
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
        if matches!(ty,Ty::Struct { .. }) && self.dynamic(ty) {
            let fields=&self.fields[ty];
            if fields.iter().all(|t| *t==Ty::Bytes || width(t).is_some()) {
                return self.serialize_record(r,fields);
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

    fn serialize_record(&self, r: Reg, fields: &[Ty]) -> Result<()> {
        let a = &self.a;
        let fixed = fields.iter().try_fold(0u32, |n,t| n.checked_add(width(t).unwrap_or(4)))
            .context("record too large")?;
        a.isolated(|| {
            let first = a.read_words(r, u32::try_from(fields.len())? + 1) + 32;
            let mut parts = Vec::with_capacity(fields.len());
            for (i, ty) in fields.iter().enumerate() {
                let field = first + i as u32 * 32;
                if let Some(n) = width(ty) {
                    parts.push((field, n, None));
                } else {
                    parts.push((a.add(field, 32), 4, Some(a.length(field))));
                }
            }
            a.push_word(fixed);
            for len in parts.iter().filter_map(|part| part.2) {
                a.dup(len, 32);
                a.op(ADD);
            }
            let size = a.take();
            let prefix = |reg| for i in 0..4 { a.pair(reg+31-i, 1, DUP); };
            prefix(size);
            for (ptr, n, len) in parts {
                if let Some(len) = len {
                    prefix(len);
                    a.dup(ptr, 4);
                    a.dup(len, 4);
                    a.op(DUP);
                } else {
                    a.dup(ptr, n);
                }
            }
            a.dup(HP, 32);
            a.dup(size, 32);
            a.op(ADD);
            a.push_word(4);
            a.op(ADD);
            a.store(HP);
            Ok(())
        })
    }

    fn serialize_body(&self, r: Reg, ty: &Ty, active: &mut HashMap<Ty,(Label,Reg)>) -> Result<()> {
        let a = &self.a;
        if let Some(n) = width(ty) {
            a.append(r,n);
            return Ok(());
        }
        let start = a.copy(HP);
        let sized = self.dynamic(ty) && !matches!(ty,Ty::Array(_,None) | Ty::Bytes);
        if sized {
            a.push(&[0;4]);
            a.bump(4);
        }
        match ty {
            Ty::Bytes => {
                let n = a.length(r);
                a.temporaries(|| a.append(a.little_endian(n),4));
                a.append_mem(a.add(r,32),n);
            }
            Ty::Array(elem,size) => {
                let n = a.length(r);
                if size.is_none() {
                    a.temporaries(|| a.append(a.little_endian(n),4));
                }
                if width(elem)==Some(32) {
                    a.append_mem(a.add(r,32),a.scale(n,true));
                } else if matches!(elem.as_ref(), Ty::Struct { .. }) && self.dynamic(elem) {
                    a.each_slot(r, n, |slot| self.serialize_value(a.length(slot), elem, active))?;
                } else {
                    a.repeat(n,|i| self.serialize_value(a.read(a.element(r,i),32),elem,active))?;
                }
            }
            Ty::Struct { .. } => {
                for (i,t) in self.fields[ty].iter().enumerate() {
                    let mark = a.checkpoint();
                    self.serialize_value(a.read(a.add(r,32*(i as u32+1)),32),t,active)?;
                    a.release(mark,&[]);
                }
            }
            _ => bail!("cannot return {ty:?}"),
        }
        if sized {
            let len = a.bin(HP,SUB,a.add(start,4));
            a.write(start,a.little_endian(len),4);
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
