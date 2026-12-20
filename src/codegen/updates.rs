use super::*;

impl Generator<'_> {
    pub(super) fn reduce_record_tail(
        &self, scope: &mut Scope, id: Local, original: Reg, count: Reg, actions: &[Stmt], trim: Option<&Value>,
    ) -> Result<Option<Reg>> {
        let Some((Stmt::While(body), prefix @ [Stmt::Decl { .. }, Stmt::Decl { .. }])) =
            actions.split_last() else { return Ok(None) };
        let Some(loop_info) = Counted::parse(body) else { return Ok(None) };
        let Some((table, column, heap::WordFold::SumTail { accumulator, pop })) =
            heap::WordFold::parse(loop_info.steps, loop_info.id) else { return Ok(None) };
        if table != id || !loop_info.zero_based(prefix) { return Ok(None); }
        let Some(seed) = initializer(prefix, accumulator) else { return Ok(None) };
        if seed.ty != Ty::Uint || !matches!(seed.value, Expr::Constant(_)) { return Ok(None); }
        match (pop, trim.map(|v| &v.value)) {
            (true, None) => (),
            (false, Some(Expr::Binary { op: Token::Minus, left, right, .. }))
                if local(right) == Some(loop_info.id)
                    && matches!(&left.value, Expr::Call { target: Target::Builtin(Builtin::Len), args, .. }
                        if local(&args[0]) == Some(id)) => (),
            _ => return Ok(None),
        }
        let a = &self.a;
        let mark = a.checkpoint();
        let removed = self.read_operand(scope, loop_info.limit)?;
        a.dup(removed, 32);
        a.dup(count, 32);
        a.push_word(1);
        a.op(ADD);
        a.op(LT);
        a.require_top();
        let kept = a.bin(count, SUB, removed);
        let sum = self.read_operand(scope, seed)?;
        let base = a.add(original, 32 * (column as u32 + 1));
        a.sum_record_tail(original, kept, removed, base, sum)?;
        a.release(mark, &[sum, removed, kept]);
        scope.vars.insert(accumulator, sum);
        scope.vars.insert(loop_info.id, removed);
        Ok(Some(kept))
    }
}

impl Asm {
    pub(in crate::codegen) fn sum_record_tail(
        &self, ptr: Reg, kept: Reg, removed: Reg, base: Reg, sum: Reg,
    ) -> Result<()> {
        let head = self.label();
        let done = self.label();
        self.dup(removed, 32);
        self.push_word(0);
        self.op(EQ);
        self.branch_top(done);
        let start = self.bin(ptr, ADD, self.scale(kept, true));
        let cursor = self.bin(start, ADD, self.scale(removed, true));
        let first = self.add(start, 32);
        self.dup(sum, 32);
        self.mark(head);
        self.push(&[0; 4]);
        self.load_word(cursor);
        self.dup(base, 32);
        self.op(ADD);
        self.push(&32u32.to_be_bytes());
        self.op(DUP);
        self.op(ADD);
        self.op(ADD);
        self.dup(cursor, 32);
        self.push_word(32);
        self.op(SUB);
        self.pair(cursor, 32, SWAP);
        self.dup(first, 32);
        self.op(GT);
        self.branch_top(head);
        self.store(sum);
        self.mark(done);
        Ok(())
    }

    pub(in crate::codegen) fn retained_indices(
        &self, count: Reg, pick: Reg, period: u32, start: u32,
    ) -> [Reg; 5] {
        let pair = |n| {
            self.dup(n, 32);
            self.push_word(254);
            self.op(AND);
            self.dup(n, 32);
            self.push_word(1);
            self.op(SUB);
            self.push_word(1);
            self.op(OR);
        };
        pair(count);
        let snapshot = self.label();
        let detached = self.label();
        self.dup(pick, 32);
        self.push_word(1);
        self.op(SUB);
        self.dup(count, 32);
        self.op(LT);
        self.branch_top(snapshot);
        self.push(&[0; 64]);
        self.jump(detached);
        self.mark(snapshot);
        pair(pick);
        self.mark(detached);
        if period == 2 {
            self.dup(start + 32, 32);
        } else {
            self.dup(count, 32);
            if period <= u8::MAX as u32 {
                self.push(&[0; 31]);
                self.dup(count, 32);
                self.push_word(period);
                self.op(MOD);
                self.push_word(0);
                self.op(EQ);
                self.op(SUB);
            }
        }
        std::array::from_fn(|i| start + 32 * i as u32)
    }
}

#[derive(Clone,Copy)]
enum Part<'a> {
    Constant(u32),
    Index(&'a Value),
}

struct Write<'a> {
    root: Local,
    path: Vec<Part<'a>>,
    value: &'a Value,
}

fn path<'a>(v: &'a Value, parts: &mut Vec<Part<'a>>) -> Option<Local> {
    let (base,part)=match &v.value {
        Expr::Local(id) => return Some(*id),
        Expr::Index {base,index,..} if scalar(index) =>
            (base,integer(index).filter(|n|*n<u32::MAX/32).map_or(Part::Index(index),Part::Constant)),
        Expr::Field {base,index} => (base,Part::Constant(u32::try_from(*index).ok()?)),
        _ => return None,
    };
    let id=path(base,parts)?;
    parts.push(part);
    Some(id)
}

fn fresh(v: &Value) -> bool {
    match &v.value {
        Expr::Array(items) | Expr::Call {target:Target::Constructor,args:items,..} => items.iter().all(fresh),
        Expr::Constant(_) => true,
        _ => values::width(&v.ty).is_some(),
    }
}

fn children(v: &Value) -> Option<&[Value]> {
    match &v.value {
        Expr::Array(items) | Expr::Call {target:Target::Constructor,args:items,..} => Some(items),
        _ => None,
    }
}

fn fixed_bytes(v: &Value) -> Option<u32> {
    match &v.value {
        Expr::Constant(data) => u32::try_from(data.len()).ok(),
        Expr::Cast {value,..} if scalar(value) => values::width(&value.ty),
        Expr::Call {target:Target::Builtin(Builtin::Concat),args,..} =>
            fixed_bytes(&args[0])?.checked_add(fixed_bytes(&args[1])?),
        _ => None,
    }
}

impl<'a> Write<'a> {
    fn parse(stmt: &'a Stmt) -> Option<Self> {
        let Stmt::Assign {target,value}=stmt else {return None};
        let mut parts=Vec::new();
        let root=path(target,&mut parts)?;
        if parts.is_empty() {return None;}
        Some(Self {root,path:parts,value})
    }

    fn fixed(&self, init: &Value) -> bool {
        let mut current=init;
        for p in &self.path {
            let Part::Constant(n)=p else {return false};
            let Some(child)=children(current).and_then(|c|c.get(*n as usize)) else {return false};
            current=child;
        }
        true
    }

    fn address(&self, genr: &Generator<'_>, scope: &Scope, init: &Value) -> Result<Reg> {
        let a=&genr.a;
        let mut ptr=scope.vars[&self.root];
        let mut shape=Some(init);
        for (i,p) in self.path.iter().enumerate() {
            let known=shape.and_then(children);
            let addr=match p {
                Part::Constant(n) => {
                    if !known.is_some_and(|items|(*n as usize)<items.len()) {
                        a.push_word(*n);
                        a.load_word(ptr);
                        a.op(LT);
                        a.require_top();
                    }
                    shape=known.and_then(|items|items.get(*n as usize));
                    a.add(ptr,32*(n+1))
                }
                Part::Index(index) => {
                    let proven=matches!(&index.value,Expr::Binary {op:Token::Percent,right,..}
                        if integer(right).is_some_and(|n|known.is_some_and(|xs|n as usize<=xs.len())));
                    genr.stack(scope,index,32,0)?;
                    if !proven {
                        a.pair(SCRATCH, 32, SWAP);
                        a.dup(SCRATCH,32);
                        a.load_word(ptr);
                        a.op(LT);
                        a.require_top();
                        a.pair(SCRATCH, 32, SWAP);
                    }
                    a.word_address(ptr);
                    shape=None;
                    a.take()
                }
            };
            ptr=if i+1==self.path.len() {addr} else {a.read(addr,32)};
        }
        Ok(ptr)
    }

    fn emit(&self, genr: &Generator<'_>, scope: &Scope, init: &Value, fixed: Option<Reg>) -> Result<()> {
        let ptr=match fixed {Some(r)=>r,None=>self.address(genr,scope,init)?};
        genr.stack(scope,self.value,32,0)?;
        genr.a.store_at(ptr);
        Ok(())
    }
}

#[derive(Default)]
struct SnapshotFrame {
    data: Vec<u8>,
    payload: Option<(Local, usize)>,
    lengths: Vec<(usize, u32)>,
}

impl SnapshotFrame {
    fn literal(value: &Value) -> bool {
        matches!(value.value, Expr::Constant(_))
            || children(value).is_some_and(|items| items.iter().all(Self::literal))
    }

    fn append(
        &mut self, value: &Value, edit: Option<(&[Part<'_>], &Value)>,
    ) -> Option<bool> {
        if let Some(([], replacement)) = edit { return self.append(replacement, None); }
        match &value.value {
            Expr::Local(id) if value.ty == Ty::Bytes && self.payload.is_none() => {
                self.payload = Some((*id, self.data.len()));
                self.data.extend([0;4]);
                Some(true)
            }
            Expr::Constant(bytes) => {
                if self.data.len().checked_add(bytes.len())? > 64 * 1024 { return None; }
                if value.ty == Ty::Bytes { self.data.extend((bytes.len() as u32).to_le_bytes()); }
                else if values::width(&value.ty)? as usize != bytes.len() { return None; }
                self.data.extend_from_slice(bytes);
                Some(value.ty == Ty::Bytes)
            }
            _ => {
                let items = children(value)?;
                let count = matches!(value.ty, Ty::Array(_, None));
                if items.is_empty() && !count { return None; }
                let begin = self.data.len();
                if begin > 64 * 1024 { return None; }
                self.data.extend([0;4]);
                let previous = self.payload.is_some();
                let mut sized = false;
                for (i, item) in items.iter().enumerate() {
                    let child = match edit {
                        Some(([Part::Constant(n), rest @ ..], new)) if *n as usize == i => Some((rest, new)),
                        _ => None,
                    };
                    sized |= self.append(item, child)?;
                }
                if count {
                    self.data[begin..begin+4].copy_from_slice(&u32::try_from(items.len()).ok()?.to_le_bytes());
                } else if !sized {
                    self.data.drain(begin..begin+4);
                } else {
                    let size = u32::try_from(self.data.len() - begin - 4).ok()?;
                    if !previous && self.payload.is_some() { self.lengths.push((begin,size)); }
                    else { self.data[begin..begin+4].copy_from_slice(&size.to_le_bytes()); }
                }
                Some(count || sized)
            }
        }
    }

    fn parse(body: &[Stmt]) -> Option<(Self, u8)> {
        let [Stmt::Decl { binding: live, value: init }, second, third, exit] = body else { return None };
        let (saved, original, assignment) = match (second, third) {
            (Stmt::Decl { binding, value }, edit) if local(value) == Some(*live) =>
                (binding, init, edit),
            (edit, Stmt::Decl { binding, value }) if Self::literal(value) =>
                (binding, value, edit),
            _ => return None,
        };
        let (result, op) = match exit {
            Stmt::Halt(Some(v)) => (v, RETURN),
            Stmt::Revert(Some(v)) => (v, REVERT),
            _ => return None,
        };
        let Expr::Call { target: Target::Constructor, args, .. } = &result.value else { return None };
        let [left, right] = args.as_slice() else { return None };
        let (first, last) = (local(left)?, local(right)?);
        if !((first == *saved && last == *live) || (first == *live && last == *saved)) { return None; }
        let write = Write::parse(assignment)?;
        if write.root != *live || !write.fixed(init) || !Self::literal(init) { return None; }
        let mut frame = Self::default();
        frame.data.extend([0;4]);
        for id in [first, last] {
            if id == *saved { frame.append(original,None)?; }
            else { frame.append(init,Some((&write.path,write.value)))?; }
        }
        let (payload, _) = frame.payload?;
        if payload == *saved || payload == *live { return None; }
        frame.lengths.push((0, u32::try_from(frame.data.len() - 4).ok()?));
        Some((frame, op))
    }

    fn emit(&self, a: &Asm, ptr: Reg, at: usize, op: u8) {
        let mark = a.checkpoint();
        let len = a.length(ptr);
        a.dup(ptr, 32);
        a.push_word(32);
        a.op(ADD);
        a.dup(len, 32);
        a.push_word(self.data.len() as u32);
        a.op(ADD);
        for &(_, base) in self.lengths.iter().rev() {
            a.dup(len, 32);
            a.push_word(base);
            a.op(ADD);
        }
        let data = a.store_words(2 + self.lengths.len() as u32);
        let mut pos = 0;
        for (i, &(offset, _)) in self.lengths.iter().rev().enumerate() {
            if pos < offset { a.push(&self.data[pos..offset]); }
            a.push_prefix(data + 64 + 32 * i as u32);
            pos = offset + 4;
        }
        if pos < at { a.push(&self.data[pos..at]); }
        a.push_prefix(len);
        a.dup(data, 4);
        a.dup(len, 4);
        a.op(DUP);
        if at + 4 < self.data.len() { a.push(&self.data[at+4..]); }
        a.dup(HP, 4);
        a.dup(data + 32, 4);
        a.op(op);
        a.release(mark, &[]);
    }
}

impl Generator<'_> {
    pub(super) fn literal_snapshot(&self, scope: &Scope, body: &[Stmt]) -> bool {
        let Some((frame, op)) = SnapshotFrame::parse(body) else { return false };
        let Some((id, offset)) = frame.payload else { return false };
        let Some(&ptr) = scope.vars.get(&id) else { return false };
        frame.emit(&self.a, ptr, offset, op);
        true
    }

    fn emit_bytes(&self, scope: &Scope, value: &Value, depth: u32) -> Result<u32> {
        match &value.value {
            Expr::Constant(data) => {self.a.push(data);Ok(data.len() as u32)}
            Expr::Cast {value,..} => {
                let n=values::width(&value.ty).context("fixed cast width")?;
                self.stack(scope,value,n,depth)?;
                Ok(n)
            }
            Expr::Call {args,..} => {
                let n=self.emit_bytes(scope,&args[0],depth)?;
                Ok(n+self.emit_bytes(scope,&args[1],depth+n)?)
            }
            _ => unreachable!(),
        }
    }

    pub(super) fn update_loop(&self, scope: &Scope, prefix: &[Stmt], counted: &Counted<'_>) -> Result<bool> {
        let mut snapshot=None;
        let mut condition=None;
        let mut other=None;
        let mut replacement=None;
        let primary=match counted.steps {
            [stmt] => stmt,
            [Stmt::If {condition:test,then_body,else_branch:None},stmt] if scalar(test) => {
                let [Stmt::Assign {target,value}]=then_body.as_slice() else {return Ok(false)};
                let (Some(dst),Some(src))=(local(target),local(value)) else {return Ok(false)};
                if dst==src {return Ok(false);}
                snapshot=Some((test,dst,src));
                stmt
            }
            [first,Stmt::If {condition:test,then_body,else_branch:None},last]
                if scalar(test) && let Some((id,item))=push(first) => {
                let Stmt::Expr(Value {value:Expr::Call {target:Target::Builtin(Builtin::Pop),args,..},..})=last else {return Ok(false)};
                let [stmt @ Stmt::Assign {target,value}]=then_body.as_slice() else {return Ok(false)};
                let Expr::Index {base,index,..}=&value.value else {return Ok(false)};
                let Expr::Index {base:dest,index:k,..}=&target.value else {return Ok(false)};
                let Some(n)=initializer(prefix,id).and_then(children).map(|xs|xs.len() as u32) else {return Ok(false)};
                if local(&args[0])!=Some(id) || local(base)!=Some(id) || local(dest)!=Some(id)
                    || integer(index)!=Some(n) || !integer(k).is_some_and(|i|i<n) || !scalar(item) {return Ok(false);}
                replacement=Some(item);
                condition=Some(test);
                stmt
            }
            _ => return self.growing_records(scope,prefix,counted),
        };
        let stmt=if let Stmt::If {condition:test,then_body,else_branch}=primary {
            if !scalar(test) || then_body.len()!=1 || snapshot.is_some() {return Ok(false);}
            condition=Some(test);
            if let Some(branch)=else_branch {
                let Stmt::Block(block)=branch.as_ref() else {return Ok(false)};
                if block.len()!=1 {return Ok(false);}
                let Some(w)=Write::parse(&block[0]) else {return Ok(false)};
                other=Some(w);
            }
            &then_body[0]
        } else {primary};
        let Some(mut write)=Write::parse(stmt) else {return Ok(false)};
        if let Some(value)=replacement {write.value=value;}
        let id=write.root;
        let Some(init)=initializer(prefix,id) else {return Ok(false)};
        if children(init).is_none() {return Ok(false);}
        let unique=buffers::fresh_tail(prefix,id) && fresh(init);
        if !unique && (write.path.len()!=1 || other.as_ref().is_some_and(|w|w.path.len()!=1)) {return Ok(false);}
        if other.as_ref().is_some_and(|w|w.root!=id || !scalar(w.value)) {return Ok(false);}
        if snapshot.is_some_and(|(_,_,src)|src!=id || write.path.len()!=1) {return Ok(false);}
        let bytes=write.value.ty==Ty::Bytes;
        if bytes {
            if !write.fixed(init) || fixed_bytes(write.value).is_none() || other.is_some() || snapshot.is_some() {
                return Ok(false);
            }
        } else if !scalar(write.value) {return Ok(false);}
        let a=&self.a;
        let mark=a.checkpoint();
        let ptr=scope.vars[&id];
        if !unique {a.detach(ptr,false);}
        let fixed=write.fixed(init).then(||write.address(self,scope,init)).transpose()?;
        let second=other.as_ref().filter(|w|w.fixed(init)).map(|w|w.address(self,scope,init)).transpose()?;
        let buffer=if bytes {
            let len=fixed_bytes(write.value).unwrap();
            let r=a.copy(HP);
            a.push_word(len);
            a.bump(32);
            let start=a.copy(HP);
            a.reserve(a.num(len));
            Some((r,start,len))
        } else {None};
        let (head,end)=counted.begin(self,scope)?;
        if let Some((test,dst,_))=snapshot {
            let skip=a.label();
            self.skip_if(scope,test,false,skip)?;
            a.set(scope.vars[&dst],ptr);
            a.detach(ptr,false);
            a.mark(skip);
        }
        let skip=a.label();
        if let Some(test)=condition {self.skip_if(scope,test,false,skip)?;}
        if let Some((r,start,len))=buffer {
            if len!=0 {
                self.emit_bytes(scope,write.value,0)?;
                a.dup(start,4);
                a.push(&len.to_be_bytes());
                a.op(SWAP);
                a.pop_top(len);
            }
            a.write(fixed.unwrap(),r,32);
        } else {
            write.emit(self,scope,init,if snapshot.is_none(){fixed}else{None})?;
        }
        if let Some(w)=other {
            let next=a.label();
            a.jump(next);
            a.mark(skip);
            w.emit(self,scope,init,second)?;
            a.mark(next);
        } else {a.mark(skip);}
        counted.advance(a,scope,false);
        a.jump(head);
        a.mark(end);
        a.release(mark,&[]);
        Ok(true)
    }

    fn growing_records(&self, scope: &Scope, prefix: &[Stmt], counted: &Counted<'_>) -> Result<bool> {
        let mut guard=None;
        let mut change=None;
        let (setup,stmt)=match counted.steps {
            [first,Stmt::If {condition,then_body,else_branch:None}] if push(first).is_some() => {
                let [stmt]=then_body.as_slice() else {return Ok(false)};
                let Some(write)=Write::parse(stmt) else {return Ok(false)};
                let [Part::Index(i),Part::Constant(field)]=write.path.as_slice() else {return Ok(false)};
                if !scalar(condition) || !scalar(write.value) || local(i)!=Some(counted.id)
                    || !counted.zero_based(prefix) || push(first).unwrap().0!=write.root {return Ok(false);}
                change=Some((condition,*field,write.value));
                (&[][..],first)
            }
            [setup @ ..,Stmt::If {condition,then_body,else_branch:None}] if scalar(condition) && then_body.len()==1 => {
                guard=Some(condition);
                (setup,&then_body[0])
            }
            [setup @ ..,stmt] => (setup,stmt),
            _ => return Ok(false),
        };
        let Some((id,item))=push(stmt) else {return Ok(false)};
        if !matches!(initializer(prefix,id).map(|v|&v.value),Some(Expr::Array(xs)) if xs.is_empty()) {return Ok(false);}
        let mut inner=scope.clone();
        for s in setup {
            match s {
                Stmt::Decl {value,..} if scalar(value) => (),
                Stmt::TupleDecl {value,bindings} if matches!(value.value,Expr::Call {target:Target::Builtin(Builtin::Call),..})
                    && !scope.responses.contains_key(&bindings[1]) => (),
                Stmt::If {then_body,else_branch:None,..} if matches!(then_body.as_slice(),[Stmt::Revert(_)]) => (),
                _ => return Ok(false),
            }
        }
        if analysis::escapes(setup, &[id]) || analysis::references(item, id) {return Ok(false);}
        let record=match &item.value {
            Expr::Call {target:Target::Constructor,args,..} if args.iter().all(|x|scalar(x) || matches!(x.value,Expr::Constant(_))) => Some(args),
            Expr::Local(_) if change.is_none() => None,
            _ => return Ok(false),
        };
        let a=&self.a;
        let mark=a.checkpoint();
        let ptr=scope.vars[&id];
        let capacity=a.num(0);
        let constants=record.map(|args|args.iter().map(|v|match &v.value {
            Expr::Constant(bytes) if v.ty==Ty::Bytes => Some(a.blob(bytes)),
            _ => None,
        }).collect::<Vec<_>>());
        let (head,end)=counted.begin(self,scope)?;
        for s in setup {self.statement(&mut inner,s)?;}
        let skip=a.label();
        if let Some(test)=guard {self.skip_if(&inner,test,false,skip)?;}
        a.ensure_space(ptr,capacity);
        let item_ptr=if let (Some(args),Some(constants))=(record,constants) {
            let r=a.copy(HP);
            a.push_word(args.len() as u32);
            for (i,(arg,reg)) in args.iter().zip(constants).enumerate() {
                let depth=32*(1+i as u32);
                if let Some(reg)=reg {a.dup(reg,32);}
                else if let Some((test,_,value))=change.filter(|(_,k,_)|*k as usize==i) {
                    let original=a.label();
                    let done=a.label();
                    self.skip_if(&inner,test,false,original)?;
                    self.stack(&inner,value,32,depth)?;
                    a.jump(done);
                    a.mark(original);
                    self.stack(&inner,arg,32,depth)?;
                    a.mark(done);
                } else {self.stack(&inner,arg,32,depth)?;}
            }
            a.bump(32*(1+args.len() as u32));
            r
        } else {inner.vars[&local(item).unwrap()]};
        a.load_word(ptr);
        a.word_address(ptr);
        let dest=a.take();
        a.write(dest,item_ptr,32);
        a.adjust_length(ptr,ADD,1);
        a.mark(skip);
        counted.advance(a,scope,false);
        a.jump(head);
        a.mark(end);
        a.release(mark,&[]);
        Ok(true)
    }
}
