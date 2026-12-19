use super::*;
use analysis::local;
use crate::ir::Builtin;
use expressions::stackable;
use num_bigint::BigUint;
use num_traits::ToPrimitive;

pub(super) fn length_guard(v: &Value) -> Option<(&Value,Local)> {
    let Expr::Binary {op:Token::Ge,left,right,..} = &v.value else { return None };
    let Expr::Call {target:Target::Builtin(Builtin::Len),args,..} = &right.value else { return None };
    if !stackable(left) { return None; }
    Some((left,local(&args[0])?))
}

fn constant(v: &Value) -> Option<u32> {
    if let Expr::Constant(data) = &v.value { BigUint::from_bytes_be(data).to_u32() } else { None }
}

fn empty(v: &Value) -> bool {
    matches!(&v.value,Expr::Constant(data) if data.is_empty())
        || matches!(&v.value,Expr::Array(items) if items.is_empty())
}

fn slice(v: &Value) -> Option<(&Value,u32,u32)> {
    let Expr::Call {target:Target::Builtin(Builtin::Slice),args,checks:Checks::Proven} = &v.value else { return None };
    Some((&args[0],constant(&args[1])?,constant(&args[2])?))
}

fn prior<'a>(v: &Value, prev: Option<&'a Stmt>) -> Option<&'a Value> {
    match prev {
        Some(Stmt::Decl {binding,value}) if Some(*binding)==local(v) => Some(value),
        _ => None,
    }
}

fn known_len(v: &Value) -> Option<u32> {
    match &v.value {
        Expr::Constant(data) => u32::try_from(data.len()).ok(),
        Expr::Array(items) => u32::try_from(items.len()).ok(),
        Expr::Cast {value,..} if v.ty==Ty::Bytes => values::width(&value.ty),
        _ => None,
    }
}

fn fold(v: &Value, prev: Option<&Stmt>) -> Option<Value> {
    let Expr::Call {target:Target::Builtin(op),args,..} = &v.value else { return None };
    match op {
        Builtin::Concat => {
            if empty(&args[0]) { return Some(args[1].clone()); }
            if empty(&args[1]) { return Some(args[0].clone()); }
            let (a,0,n) = slice(&args[0])? else { return None };
            let (b,start,m) = slice(&args[1])?;
            if local(a)?==local(b)? && start==n && n.checked_add(m)?==known_len(prior(a,prev)?)? && a.ty==v.ty {
                return Some(a.clone());
            }
        }
        Builtin::Slice => {
            if constant(&args[1])==Some(0) && args[0].ty==v.ty {
                if let Expr::Call {target:Target::Builtin(Builtin::Len),args:len,..} = &args[2].value {
                    if local(&args[0])?==local(&len[0])? { return Some(args[0].clone()); }
                }
            }
            let (base,start,n) = slice(v)?;
            let end = start.checked_add(n)?;
            if let Some((inner,offset,len)) = slice(base) {
                if end>len { return None; }
                let mut merged = args.clone();
                merged[0]=inner.clone();
                let mut data=vec![0;28];
                data.extend(offset.checked_add(start)?.to_be_bytes());
                merged[1].value=Expr::Constant(data);
                return Some(Value {origin:v.origin.clone(),ty:v.ty.clone(),value:Expr::Call {
                    target:Target::Builtin(Builtin::Slice),args:merged,checks:Checks::Proven
                }});
            }
            if v.ty==Ty::Bytes {
                let src = prior(base,prev).unwrap_or(base);
                if let Expr::Constant(data) = &src.value {
                    let part = data.get(start as usize..end as usize)?;
                    return Some(Value {origin:v.origin.clone(),ty:Ty::Bytes,value:Expr::Constant(part.to_vec())});
                }
            }
        }
        _ => (),
    }
    None
}

fn simplify_block(body: &mut Block) {
    let mut prev = None;
    for stmt in body {
        match stmt {
            Stmt::Decl {value,..} | Stmt::Assign {value,..} | Stmt::Halt(Some(value)) | Stmt::Revert(Some(value)) => {
                while let Some(next) = fold(value,prev) { *value=next; }
            }
            Stmt::Block(b) | Stmt::While(b) => simplify_block(b),
            Stmt::If {condition,then_body,else_branch} => {
                if let Expr::Binary {op:op @ (Token::EqEq | Token::NotEq),left,right,..}=&condition.value
                    && let Expr::Call {target:Target::Builtin(Builtin::Len),args,..}=&left.value
                    && let Some(n)=prior(&args[0],prev).and_then(known_len)
                    && let Some(k)=constant(right)
                {
                    condition.value=Expr::Constant(vec![u8::from((n==k)==(*op==Token::EqEq))]);
                }
                simplify_block(then_body);
                if let Some(Stmt::Block(b)) = else_branch.as_deref_mut() { simplify_block(b); }
            }
            _ => (),
        }
        prev=Some(&*stmt);
    }
}

pub(super) fn simplify(program: &mut Program) {
    simplify_block(&mut program.body);
    for f in &mut program.functions { simplify_block(&mut f.body); }
}

enum Step<'a> {
    Scalar(&'a Stmt),
    Write(Local,&'a Value,&'a Value,bool),
    Push(Local,&'a Value),
    Pop(Local,bool),
    Append(Local,&'a Value,u32),
}

fn step(stmt: &Stmt) -> Option<Step<'_>> {
    match stmt {
        Stmt::Assign {target,value} if stackable(value) => match &target.value {
            Expr::Local(_) => Some(Step::Scalar(stmt)),
            Expr::Index {base,index,check_bounds} if stackable(index) =>
                Some(Step::Write(local(base)?,index,value,*check_bounds)),
            _ => None,
        },
        Stmt::Assign {target,value} if target.ty==Ty::Bytes => {
            let id = local(target)?;
            let Expr::Call {target:Target::Builtin(Builtin::Concat),args,..} = &value.value else { return None };
            if local(&args[0])?!=id { return None; }
            let Expr::Cast {value:inner,..} = &args[1].value else { return None };
            if !stackable(inner) { return None; }
            Some(Step::Append(id,inner,values::width(&inner.ty)?))
        }
        Stmt::Expr(Value {value:Expr::Call {target:Target::Builtin(op),args,checks},..}) => match op {
            Builtin::Push if stackable(&args[1]) => Some(Step::Push(local(&args[0])?,&args[1])),
            Builtin::Pop => Some(Step::Pop(local(&args[0])?,!matches!(checks,Checks::Proven))),
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn fresh_tail(prefix: &[Stmt], id: Local) -> bool {
    for stmt in prefix.iter().rev() {
        match stmt {
            Stmt::Decl {binding,value} if *binding==id =>
                return matches!(value.value,Expr::Array(_) | Expr::Constant(_)),
            Stmt::Decl {value,..} if stackable(value) => (),
            _ => return false,
        }
    }
    false
}

impl Asm {
    pub(super) fn word_address(&self, ptr: Reg) {
        self.push_word(32);
        self.op(MUL);
        self.dup(ptr,32);
        self.op(ADD);
        self.push_word(32);
        self.op(ADD);
    }

    pub(super) fn store_at(&self, ptr: Reg) {
        self.dup(ptr,4);
        self.push(&32u32.to_be_bytes());
        self.op(SWAP);
        self.pop_top(32);
    }

    pub(super) fn adjust_length(&self, ptr: Reg, op: u8, delta: u32) {
        self.load_word(ptr);
        self.push_word(delta);
        self.op(op);
        self.store_at(ptr);
    }

    pub(super) fn detach(&self, ptr: Reg, bytes: bool) {
        self.temporaries(|| {
            self.load_word(ptr);
            if !bytes {
                self.push_word(32);
                self.op(MUL);
            }
            self.push_word(32);
            self.op(ADD);
            let size = self.take();
            let start = self.copy(HP);
            self.append_mem(ptr,size);
            self.set(ptr,start);
        });
    }

    pub(super) fn ensure_space(&self, ptr: Reg, capacity: Reg) {
        let ready = self.label();
        self.load_word(ptr);
        self.dup(capacity,32);
        self.op(LT);
        self.branch_top(ready);
        self.detach(ptr,false);
        self.temporaries(|| {
            let extra = self.add(capacity,4);
            self.reserve(self.scale(extra,true));
            self.dup(capacity,32);
            self.dup(extra,32);
            self.op(ADD);
            self.store(capacity);
        });
        self.mark(ready);
    }
}

impl Generator<'_> {
    pub(super) fn buffer_loop(&self, scope: &Scope, prefix: &[Stmt], body: &Block) -> Result<bool> {
        let [Stmt::If {condition,then_body,else_branch:None},rest @ ..] = body.as_slice() else { return Ok(false) };
        if !matches!(then_body.as_slice(),[Stmt::Break]) || !stackable(condition) { return Ok(false); }
        let Some(steps) = rest.iter().map(step).collect::<Option<Vec<_>>>() else { return Ok(false) };
        let mut buffers = BTreeMap::new();
        for s in &steps {
            match s {
                Step::Write(id,..) | Step::Push(id,_) | Step::Pop(id,_) => { buffers.insert(*id,false); }
                Step::Append(id,..) => { buffers.insert(*id,true); }
                Step::Scalar(_) => (),
            }
        }
        if buffers.is_empty() { return Ok(false); }
        let multi = buffers.len()>1;
        if multi && !steps.iter().all(|s| matches!(s,Step::Push(..) | Step::Scalar(_))) { return Ok(false); }
        let a = &self.a;
        let mark = a.checkpoint();
        let mut capacities = HashMap::new();
        for (id,bytes) in buffers {
            let ptr = scope.vars[&id];
            if multi {
                capacities.insert(id,a.length(ptr));
            } else if !fresh_tail(prefix,id) {
                a.detach(ptr,bytes);
            }
        }
        let head = a.label();
        let end = a.label();
        a.mark(head);
        self.stack(scope,condition,1,0)?;
        a.branch_top(end);
        for s in steps {
            let temp = a.checkpoint();
            match s {
                Step::Scalar(stmt) => self.statement(&mut scope.clone(),stmt)?,
                Step::Write(id,index,value,checked) => {
                    let ptr = scope.vars[&id];
                    self.stack(scope,index,32,0)?;
                    if checked {
                        a.pair(SCRATCH, 32, SWAP);
                        a.dup(SCRATCH,32);
                        a.load_word(ptr);
                        a.op(LT);
                        a.require_top();
                        a.pair(SCRATCH, 32, SWAP);
                    }
                    a.word_address(ptr);
                    let address = a.take();
                    self.stack(scope,value,32,0)?;
                    a.store_at(address);
                }
                Step::Push(id,value) => {
                    let ptr = scope.vars[&id];
                    if let Some(&capacity) = capacities.get(&id) {
                        a.ensure_space(ptr,capacity);
                        a.load_word(ptr);
                        a.word_address(ptr);
                        let address = a.take();
                        self.stack(scope,value,32,0)?;
                        a.store_at(address);
                    } else {
                        self.stack(scope,value,32,0)?;
                        a.bump(32);
                    }
                    a.adjust_length(ptr,ADD,1);
                }
                Step::Pop(id,checked) => {
                    let ptr = scope.vars[&id];
                    if checked {
                        a.push_word(0);
                        a.load_word(ptr);
                        a.op(LT);
                        a.require_top();
                    }
                    a.adjust_length(ptr,SUB,1);
                    a.dup(HP,32);
                    a.push_word(32);
                    a.op(SUB);
                    a.pair(HP, 32, SWAP);
                    a.pop_top(64);
                }
                Step::Append(id,value,width) => {
                    self.stack(scope,value,width,0)?;
                    a.bump(width);
                    a.adjust_length(scope.vars[&id],ADD,width);
                }
            }
            a.release(temp,&[]);
        }
        a.jump(head);
        a.mark(end);
        a.release(mark,&[]);
        Ok(true)
    }
}

fn resize(stmt: &Stmt, op: Builtin) -> Option<&[Value]> {
    let Stmt::Expr(Value { value: Expr::Call { target: Target::Builtin(name), args, .. }, .. }) = stmt
        else { return None };
    (*name == op).then_some(args)
}

fn reads_elements(v: &Value, id: Local) -> bool {
    let mut accesses = 0;
    let mut allocates = false;
    analysis::visit(v, &mut |e| match e {
        Expr::Index { base, .. } if local(base) == Some(id) => accesses += 1,
        Expr::Call { target: Target::Builtin(Builtin::Len), args, .. }
            if local(&args[0]) == Some(id) => accesses += 1,
        Expr::Call { target: Target::Builtin(Builtin::Len), .. } => (),
        Expr::Call { .. } | Expr::Array(_) | Expr::Cast { .. } => allocates = true,
        _ => (),
    });
    !allocates && accesses == analysis::uses(v, id)
}

impl Asm {
    fn append_chunk(&self, dst: Reg, capacity: Reg, chunk: Reg) {
        let len = self.length(dst);
        let size = self.length(chunk);
        let total = self.bin(len, ADD, size);
        let ready = self.label();
        self.dup(capacity, 32);
        self.dup(total, 32);
        self.op(GT);
        self.branch_top(ready);
        self.temporaries(|| {
            let extra = self.add(total, 64);
            self.set(capacity, self.bin(total, ADD, extra));
            let copy = self.copy(HP);
            self.append_mem(dst, self.add(len, 32));
            self.reserve(self.bin(capacity, SUB, len));
            self.set(dst, copy);
        });
        self.mark(ready);
        let data = self.add(chunk, 32);
        let end = self.add(self.bin(dst, ADD, len), 32);
        self.dup(data, 4);
        self.dup(size, 4);
        self.op(DUP);
        self.dup(end, 4);
        self.dup(size, 4);
        self.op(SWAP);
        self.dup(HP, 4);
        self.dup(size, 4);
        self.op(POP);
        self.write(dst, total, 32);
    }
}

impl Generator<'_> {
    fn shrink_loop(&self, scope: &Scope, condition: &Value, steps: &[Stmt]) -> Result<bool> {
        let Some(args) = steps.iter().find_map(|s| resize(s, Builtin::Pop)) else { return Ok(false) };
        let Some(id) = local(&args[0]) else { return Ok(false) };
        if !scope.vars.contains_key(&id) || !stackable(condition)
            || !steps.iter().all(|s| match s {
                Stmt::Assign { target, value } => local(target).is_some() && values::width(&target.ty).is_some()
                    && reads_elements(value, id),
                _ => resize(s, Builtin::Pop).is_some_and(|args| local(&args[0]) == Some(id)),
            }) { return Ok(false); }
        let a = &self.a;
        let ptr = scope.vars[&id];
        let head = a.label();
        let end = a.label();
        a.detach(ptr, false);
        a.mark(head);
        self.stack(scope, condition, 1, 0)?;
        a.branch_top(end);
        for stmt in steps {
            if resize(stmt, Builtin::Pop).is_some() {
                a.push_word(0);
                a.load_word(ptr);
                a.op(LT);
                a.require_top();
                a.adjust_length(ptr, SUB, 1);
            } else {
                self.statement(&mut scope.clone(), stmt)?;
            }
        }
        a.jump(head);
        a.mark(end);
        Ok(true)
    }

    pub(super) fn capacity_loop(&self, scope: &Scope, body: &Block) -> Result<bool> {
        let [Stmt::If { condition, then_body, else_branch: None }, steps @ ..] = body.as_slice()
            else { return Ok(false) };
        if !matches!(then_body.as_slice(), [Stmt::Break]) || !stackable(condition) { return Ok(false); }
        if self.shrink_loop(scope, condition, steps)? { return Ok(true); }
        let (snapshot, steps) = match steps {
            [s @ Stmt::If { then_body, else_branch: None, .. }, rest @ ..]
                if matches!(then_body.as_slice(), [Stmt::Assign { .. }]) => (Some(s), rest),
            _ => (None, steps),
        };
        let [advance @ Stmt::Assign { target, value }, rest @ ..] = steps else { return Ok(false) };
        if local(target).is_none() || !mutation::scalar(value) { return Ok(false); }
        let (filter, selected, invert) = match rest {
            [Stmt::If { condition, then_body, else_branch: None }] => (condition, then_body.as_slice(), false),
            [Stmt::If { condition, then_body, else_branch: None }, items @ ..]
                if matches!(then_body.as_slice(), [Stmt::Continue]) => (condition, items, true),
            _ => return Ok(false),
        };
        if !stackable(filter) { return Ok(false); }
        let Some(pos) = selected.iter().position(|s| resize(s, Builtin::Push).is_some()) else { return Ok(false) };
        let (setup, actions) = selected.split_at(pos);
        let Some((insert, rest)) = actions.split_first() else { return Ok(false) };
        let count = rest.iter().take_while(|stmt| matches!(stmt, Stmt::Decl { .. })).count();
        let (between, rest) = rest.split_at(count);
        let [append @ Stmt::Assign { target: stream, value: concat }, edits @ ..] = rest
            else { return Ok(false) };
        let Some([array, item]) = resize(insert, Builtin::Push) else { return Ok(false) };
        let (Some(id), Some(bytes)) = (local(array), local(stream)) else { return Ok(false) };
        let Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } = &concat.value else { return Ok(false) };
        if stream.ty != Ty::Bytes || local(&args[0]) != Some(bytes) || local(&args[1]).is_none()
            || !scope.vars.contains_key(&id) || !scope.vars.contains_key(&bytes)
            || analysis::escapes(setup, &[id, bytes]) || analysis::escapes(between, &[id, bytes])
            || analysis::references(item, id)
            || analysis::references(item, bytes) || local(&args[1]) == Some(bytes)
            || !setup.iter().all(|s| matches!(s, Stmt::Decl { .. } | Stmt::TupleDecl { .. } | Stmt::Assign { .. })
                || matches!(s, Stmt::If { then_body, else_branch: None, .. } if matches!(then_body.as_slice(), [Stmt::Revert(_)])))
            || !matches!(edits, [] | [Stmt::Assign { .. }]) || analysis::escapes(edits, &[bytes])
            || !abi::record_access(edits, id, Some(&[]))
        { return Ok(false); }
        if let Some(Stmt::If { condition, then_body, .. }) = snapshot {
            let Stmt::Assign { target, value } = &then_body[0] else { return Ok(false) };
            if !mutation::scalar(condition) || local(target).is_none() || local(target) == Some(id)
                || local(value) != Some(id) { return Ok(false); }
        }
        let a = &self.a;
        let mark = a.checkpoint();
        let ptr = scope.vars[&id];
        let dst = scope.vars[&bytes];
        let capacity = a.length(ptr);
        let available = a.length(dst);
        let head = a.label();
        let end = a.label();
        let mut inner = scope.clone();
        a.mark(head);
        self.stack(scope, condition, 1, 0)?;
        a.branch_top(end);
        if let Some(Stmt::If { condition, then_body, .. }) = snapshot {
            let save = a.label();
            let next = a.label();
            self.stack(scope, condition, 1, 0)?;
            a.branch_top(save);
            a.jump(next);
            a.mark(save);
            self.statement(&mut inner, &then_body[0])?;
            a.load_word(ptr);
            a.store(capacity);
            a.mark(next);
        }
        self.statement(&mut inner, advance)?;
        self.stack(scope, filter, 1, 0)?;
        if invert {
            a.branch_top(head);
        } else {
            let enter = a.label();
            a.branch_top(enter);
            a.jump(head);
            a.mark(enter);
        }
        for stmt in setup {
            if !self.projected_statement(&mut inner, stmt)? { self.statement(&mut inner, stmt)?; }
        }
        let row = self.expr(&inner, item)?;
        a.ensure_space(ptr, capacity);
        a.load_word(ptr);
        a.word_address(ptr);
        let slot = a.take();
        a.write(slot, row, 32);
        a.adjust_length(ptr, ADD, 1);
        for stmt in between {
            self.statement(&mut inner, stmt)?;
        }
        a.append_chunk(dst, available, inner.vars[&local(&args[1]).unwrap()]);
        if let [edit] = edits {
            if !self.edit_inserted(&inner, &[insert.clone(), append.clone()], edit)? {
                self.statement(&mut inner, edit)?;
                a.load_word(ptr);
                a.store(capacity);
            }
        }
        a.jump(head);
        a.mark(end);
        a.release(mark, &[]);
        Ok(true)
    }
}
