use super::*;
use analysis::local;
use crate::ir::Builtin;
use expressions::stackable;
use num_bigint::BigUint;
use num_traits::ToPrimitive;

#[path = "literal_tail.rs"]
mod literal_tail;

#[path = "filtered.rs"]
mod filtered;

impl Generator<'_> {
    pub(super) fn filtered_builder(&self, program: &Program) -> Result<bool> {
        filtered::emit(self, &program.body)
    }
}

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

fn fixed_parts<'a>(value: &'a Value, parts: &mut Vec<(&'a Value, u32)>) -> Option<u32> {
    let len = match &value.value {
        Expr::Constant(data) => u32::try_from(data.len()).ok()?,
        Expr::Cast { value, check_width: false } if local(value).is_some() => values::width(&value.ty)?,
        Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } =>
            return fixed_parts(&args[0], parts)?.checked_add(fixed_parts(&args[1], parts)?),
        _ => return None,
    };
    parts.push((value, len));
    Some(len)
}

fn expose_scalar_prefix(v: &mut Value, prev: Option<&Stmt>, in_loop: bool) {
    if v.ty != Ty::Bytes { return; }
    let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &mut v.value else { return };
    if in_loop && constant(&args[1]).is_some() && constant(&args[2]).is_some()
        && let Some(init) = prior(&args[0], prev)
        && matches!(init.value, Expr::Call { target: Target::Builtin(Builtin::Concat), .. })
        && fixed_parts(init, &mut Vec::new()).is_some()
    {
        args[0] = init.clone();
        return;
    }
    if constant(&args[1]) != Some(0) { return; }
    let Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } = &mut args[0].value else { return };
    let Some(init) = prior(&args[0], prev) else { return };
    if matches!(&init.value, Expr::Cast { value, .. } if mutation::scalar(value)) {
        args[0] = init.clone();
    }
}

impl Generator<'_> {
    fn fixed_bytes(&self, scope: &Scope, v: &Value) -> Option<Reg> {
        let Expr::Call { target: Target::Builtin(op), args, .. } = &v.value else { return None };
        let mut parts = Vec::new();
        let (start, end) = match op {
            Builtin::Concat => (0, fixed_parts(v, &mut parts)?),
            Builtin::Slice => {
                let start = constant(&args[1])?;
                let end = start.checked_add(constant(&args[2])?)?;
                if end > fixed_parts(&args[0], &mut parts)? { return None; }
                (start, end)
            }
            _ => return None,
        };
        let size = (end - start).checked_add(32)?;
        let a = &self.a;
        let ptr = a.copy(HP);
        a.push_word(end - start);
        let mut offset = 0;
        for (part, width) in parts {
            let lo = start.saturating_sub(offset);
            let hi = end.saturating_sub(offset).min(width);
            if lo < hi {
                match &part.value {
                    Expr::Constant(data) => a.push(&data[lo as usize..hi as usize]),
                    Expr::Cast { value, .. } => {
                        let word = scope.vars[&local(value).unwrap()];
                        a.pair(word + 32 - width + lo, hi - lo, DUP);
                    }
                    _ => unreachable!(),
                }
            }
            offset += width;
        }
        a.bump(size);
        Some(ptr)
    }

    pub(super) fn scalar_byte_prefix(&self, scope: &Scope, v: &Value) -> Result<Option<Reg>> {
        if scope.jumps.is_some() && v.ty == Ty::Bytes && let Some(ptr) = self.fixed_bytes(scope, v) {
            return Ok(Some(ptr));
        }
        let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &v.value else { return Ok(None) };
        let [base, start, count] = args.as_slice() else { return Ok(None) };
        if v.ty != Ty::Bytes || constant(start) != Some(0) || !stackable(count) { return Ok(None); }
        let Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } = &base.value else { return Ok(None) };
        let Expr::Cast { value, .. } = &args[0].value else { return Ok(None) };
        let Expr::Constant(suffix) = &args[1].value else { return Ok(None) };
        if suffix.len() > 32 || !mutation::scalar(value) { return Ok(None); }
        let width = values::width(&value.ty).context("scalar prefix")?;
        let size = width + suffix.len() as u32;
        let a = &self.a;
        let result = a.copy(HP);
        self.stack(scope, count, 32, 0)?;
        a.load_word(result);
        a.push_word(size + 1);
        a.op(LT);
        a.require_top();
        self.stack(scope, value, width, 32)?;
        a.push(suffix);
        a.bump(32 + size);
        Ok(Some(result))
    }
}

fn captured_append(push: &Stmt, rest: &[Stmt]) -> Option<[Stmt; 2]> {
    let [array, item] = resize(push, Builtin::Push)? else { return None };
    let id = local(array)?;
    let [Stmt::If { condition, then_body, else_branch: None }, Stmt::Assign { target, value }, ..] = rest
        else { return None };
    let [Stmt::Assign { target: saved, value: source }] = then_body.as_slice() else { return None };
    let alias = local(saved)?;
    if alias == id || local(source) != Some(id) || analysis::references(item, alias)
        || !analysis::repeatable(item) || !analysis::discardable(item, &Default::default())
        || !analysis::repeatable(condition) || analysis::references(condition, id)
        || !analysis::repeatable(value) || analysis::references(value, id)
    { return None; }
    let Expr::Index { base, index, .. } = &target.value else { return None };
    let Expr::Binary { op: Token::Minus, left, right, .. } = &index.value else { return None };
    let Expr::Call { target: Target::Builtin(Builtin::Len), args, .. } = &left.value else { return None };
    if local(base) != Some(id) || local(&args[0]) != Some(id) || constant(right) != Some(1) {
        return None;
    }
    let append = |dst: &Value, element: &Value| Stmt::Expr(Value {
        ty: Ty::Void,
        origin: element.origin.clone(),
        value: Expr::Call {
            target: Target::Builtin(Builtin::Push),
            args: vec![dst.clone(), element.clone()],
            checks: Checks::Proven,
        },
    });
    Some([
        Stmt::If {
            condition: condition.clone(),
            then_body: vec![then_body[0].clone(), append(saved, item)],
            else_branch: None,
        },
        append(array, value),
    ])
}

fn fuse_captured_appends(body: &mut Block) {
    let mut steps = std::mem::take(body).into_iter();
    while let Some(stmt) = steps.next() {
        if let Some(pair) = captured_append(&stmt, steps.as_slice()) {
            body.extend(pair);
            steps.nth(1);
        } else {
            body.push(stmt);
        }
    }
}

fn simplify_block(body: &mut Block, in_loop: bool) {
    literal_tail::simplify(body);
    if in_loop && body.len() >= 3 { fuse_captured_appends(body); }
    let mut prev = None;
    for stmt in body {
        match stmt {
            Stmt::Decl {value,..} | Stmt::Assign {value,..} | Stmt::Halt(Some(value)) | Stmt::Revert(Some(value)) => {
                while let Some(next) = fold(value,prev) { *value=next; }
                expose_scalar_prefix(value, prev, in_loop);
            }
            Stmt::Block(b) => simplify_block(b, in_loop),
            Stmt::While(b) => simplify_block(b, true),
            Stmt::If {condition,then_body,else_branch} => {
                if let Expr::Binary {op:op @ (Token::EqEq | Token::NotEq),left,right,..}=&condition.value
                    && let Expr::Call {target:Target::Builtin(Builtin::Len),args,..}=&left.value
                    && let Some(n)=prior(&args[0],prev).and_then(known_len)
                    && let Some(k)=constant(right)
                {
                    condition.value=Expr::Constant(vec![u8::from((n==k)==(*op==Token::EqEq))]);
                }
                simplify_block(then_body, in_loop);
                if let Some(Stmt::Block(b)) = else_branch.as_deref_mut() { simplify_block(b, in_loop); }
            }
            _ => (),
        }
        prev=Some(&*stmt);
    }
}

pub(super) fn simplify(program: &mut Program) {
    simplify_block(&mut program.body, false);
    for f in &mut program.functions { simplify_block(&mut f.body, false); }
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

struct Append<'a> {
    id: Local,
    item: &'a Value,
    bytes: bool,
}

impl<'a> Append<'a> {
    fn parse(stmt: &'a Stmt) -> Option<Self> {
        if let Some([dst, item]) = resize(stmt, Builtin::Push) {
            return Some(Self { id: local(dst)?, item, bytes: false });
        }
        let Stmt::Assign { target, value } = stmt else { return None };
        let Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } = &value.value
            else { return None };
        let id = local(target)?;
        (target.ty == Ty::Bytes && local(&args[0]) == Some(id))
            .then(|| Self { id, item: &args[1], bytes: true })
    }

    fn scalar(&self) -> Option<(&Value, u32)> {
        if !self.bytes { return stackable(self.item).then_some((self.item, 32)); }
        let Expr::Cast { value, check_width: false } = &self.item.value else { return None };
        stackable(value).then_some((value, values::width(&value.ty)?))
    }
}

#[derive(Default)]
struct Growth {
    buffers: BTreeMap<Local, bool>,
    assigned: analysis::Live,
    reads: analysis::Live,
    needs_values: analysis::Live,
    append_allocates: bool,
    scratch: bool,
    conditional: bool,
}

impl Growth {
    fn scan(&mut self, steps: &[Stmt]) -> Option<()> {
        for stmt in steps {
            let value = if let Some(action) = Append::parse(stmt) {
                self.buffers.insert(action.id, action.bytes);
                self.append_allocates |= action.scalar().is_none();
                if !analysis::discardable(action.item, &Default::default())
                    || action.bytes && known_len(action.item).is_none()
                {
                    self.needs_values.insert(action.id);
                }
                action.item
            } else {
                match stmt {
                    Stmt::Decl { value, .. } => {
                        self.scratch |= !stackable(value);
                        value
                    }
                    Stmt::Assign { target, value } => {
                        self.assigned.insert(local(target)?);
                        self.scratch |= !stackable(value);
                        value
                    }
                    Stmt::If { condition, then_body, else_branch: None } if stackable(condition) => {
                        self.conditional = true;
                        self.scan(then_body)?;
                        condition
                    }
                    Stmt::Continue | Stmt::Break => continue,
                    _ => return None,
                }
            };
            if !analysis::repeatable(value) { return None; }
            analysis::reads(value, &mut self.reads, &mut Default::default());
        }
        Some(())
    }

    fn count_only(&self, id: Local, tail: &[Stmt]) -> bool {
        if self.reads.contains(&id) || self.needs_values.contains(&id) { return false; }
        let [Stmt::Halt(Some(value)) | Stmt::Revert(Some(value))] = tail else { return false };
        let mut lengths = 0;
        analysis::visit(value, &mut |e| {
            if let Expr::Call { target: Target::Builtin(Builtin::Len), args, .. } = e
                && local(&args[0]) == Some(id) { lengths += 1; }
        });
        lengths > 0 && lengths == analysis::uses(value, id)
    }
}

enum Storage {
    Tail,
    Count(Reg),
    Capacity(Reg),
}

impl Generator<'_> {
    pub(super) fn growing_loop(&self, scope: &Scope, prefix: &[Stmt], body: &Block, tail: &[Stmt]) -> Result<bool> {
        let [Stmt::If { condition, then_body, else_branch: None }, steps @ ..] = body.as_slice()
            else { return Ok(false) };
        if !matches!(then_body.as_slice(), [Stmt::Break]) || !stackable(condition) { return Ok(false); }
        let mut plan = Growth::default();
        if plan.scan(steps).is_none() || !plan.conditional || plan.buffers.is_empty()
            || plan.buffers.keys().any(|id| !scope.vars.contains_key(id) || plan.assigned.contains(id)
                || scope.reserved.contains(id) || scope.record_views.contains_key(id)
                || scope.owned_records.contains_key(id))
        { return Ok(false); }
        analysis::reads(condition, &mut plan.reads, &mut Default::default());
        let a = &self.a;
        let mark = a.checkpoint();
        let mut storage = BTreeMap::new();
        for (&id, &bytes) in &plan.buffers {
            let ptr = scope.vars[&id];
            let mode = if plan.count_only(id, tail) {
                Storage::Count(a.length(ptr))
            } else if !plan.append_allocates && !plan.scratch && plan.buffers.len() == 1 {
                if !fresh_tail(prefix, id) { a.detach(ptr, bytes); }
                Storage::Tail
            } else {
                Storage::Capacity(a.length(ptr))
            };
            storage.insert(id, mode);
        }
        let retained = plan.scratch.then(|| a.copy(HP));
        let (head, end) = (a.label(), a.label());
        let next = retained.map_or(head, |_| a.label());
        let mut inner = scope.clone();
        inner.jumps = Some((next, end));
        a.mark(head);
        self.stack(scope, condition, 1, 0)?;
        a.branch_top(end);
        self.growing_block(&mut inner, steps, &storage, retained)?;
        if let Some(base) = retained {
            a.mark(next);
            a.rewind(base);
        }
        a.jump(head);
        a.mark(end);
        if let Some(base) = retained { a.rewind(base); }
        for (id, mode) in storage {
            if let Storage::Count(len) = mode {
                a.set(scope.vars[&id], HP);
                a.append(len, 32);
            }
        }
        a.release(mark, &[]);
        Ok(true)
    }

    fn growing_block(&self, scope: &mut Scope, steps: &[Stmt],
        storage: &BTreeMap<Local, Storage>, retained: Option<Reg>) -> Result<()> {
        let a = &self.a;
        let mark = a.checkpoint();
        for stmt in steps {
            if let Stmt::If { condition, then_body, .. } = stmt {
                self.stack(scope, condition, 1, 0)?;
                match then_body.as_slice() {
                    [Stmt::Continue] => a.branch_top(scope.jumps.unwrap().0),
                    [Stmt::Break] => a.branch_top(scope.jumps.unwrap().1),
                    _ => {
                        let (enter, next) = (a.label(), a.label());
                        a.branch_top(enter);
                        a.jump(next);
                        a.mark(enter);
                        self.growing_block(&mut scope.clone(), then_body, storage, retained)?;
                        a.mark(next);
                    }
                }
                continue;
            }
            let append = Append::parse(stmt);
            let input = match (&append, stmt) {
                (Some(action), _) => Some(action.item),
                (_, Stmt::Decl { value, .. } | Stmt::Assign { value, .. }) => Some(value),
                _ => None,
            };
            if let Some(value) = input && values::width(&value.ty).is_none() {
                for (id, mode) in storage {
                    if let Storage::Capacity(capacity) = mode && analysis::references(value, *id) {
                        a.load_word(scope.vars[id]);
                        a.store(*capacity);
                    }
                }
            }
            let Some(action) = append else {
                self.statement(scope, stmt)?;
                if let Some(base) = retained && let Stmt::Assign { target, .. } = stmt
                    && values::width(&target.ty).is_none() {
                    a.set(base, HP);
                }
                continue;
            };
            let ptr = scope.vars[&action.id];
            let checkpoint = a.checkpoint();
            match storage[&action.id] {
                Storage::Tail => {
                    let (value, width) = action.scalar().context("expected scalar append")?;
                    self.stack(scope, value, width, 0)?;
                    a.bump(width);
                    a.adjust_length(ptr, ADD, if action.bytes { width } else { 1 });
                }
                Storage::Count(count) => {
                    let n = if action.bytes { known_len(action.item).context("expected static chunk width")? } else { 1 };
                    a.dup(count, 32);
                    a.push_word(n);
                    a.op(ADD);
                    a.store(count);
                }
                Storage::Capacity(capacity) => {
                    let item = self.expr(scope, action.item)?;
                    if action.bytes {
                        let len = a.length(ptr);
                        a.append_chunk(ptr, capacity, len, item);
                        a.write(ptr, len, 32);
                    } else {
                        a.ensure_space(ptr, capacity);
                        a.load_word(ptr);
                        a.word_address(ptr);
                        a.write(a.take(), item, 32);
                        a.adjust_length(ptr, ADD, 1);
                    }
                    if let Some(base) = retained { a.set(base, HP); }
                }
            }
            a.release(checkpoint, &[]);
        }
        a.release(mark, &[]);
        Ok(())
    }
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

struct SliceRow<'a> {
    data: Reg,
    limit: Reg,
    count: &'a Value,
    fields: &'a [Value],
}

impl Asm {
    fn append_span(&self, dst: Reg, capacity: Reg, len: Reg, data: Reg, size: Reg) {
        let ready = self.label();
        self.dup(capacity, 32);
        self.dup(len, 32);
        self.dup(size, 32);
        self.op(ADD);
        self.op(GT);
        self.branch_top(ready);
        self.temporaries(|| {
            self.dup(len, 32);
            self.dup(size, 32);
            self.op(ADD);
            self.push_word(2);
            self.op(MUL);
            self.push_word(64);
            self.op(ADD);
            self.store(capacity);
            let copy = self.copy(HP);
            self.append_mem(dst, self.add(len, 32));
            self.reserve(self.bin(capacity, SUB, len));
            self.set(dst, copy);
        });
        self.mark(ready);
        self.dup(dst, 32);
        self.dup(len, 32);
        self.op(ADD);
        self.push_word(32);
        self.op(ADD);
        let end = self.take();
        self.dup(data, 4);
        self.dup(size, 4);
        self.op(DUP);
        self.dup(end, 4);
        self.dup(size, 4);
        self.op(SWAP);
        self.dup(HP, 4);
        self.dup(size, 4);
        self.op(POP);
        self.dup(len, 32);
        self.dup(size, 32);
        self.op(ADD);
        self.store(len);
    }

    fn append_chunk(&self, dst: Reg, capacity: Reg, len: Reg, chunk: Reg) {
        self.append_span(dst, capacity, len, self.add(chunk, 32), self.length(chunk));
    }
}

impl Generator<'_> {
    fn slice_row<'a>(&self, scope: &Scope, setup: &'a [Stmt], chunk: Local, counter: Local, item: &'a Value)
        -> Option<SliceRow<'a>>
    {
        let [Stmt::Decl { binding, value }] = setup else { return None };
        let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &value.value else { return None };
        let Expr::Call { target: Target::Constructor, args: fields, .. } = &item.value else { return None };
        if *binding != chunk || value.ty != Ty::Bytes || fields.len() > 16
            || !fields.iter().all(|v| stackable(v) || local(v).is_some())
            || !stackable(&args[2]) || local(&args[1]) == Some(counter)
        { return None; }
        let ptr = *scope.vars.get(&local(&args[0])?)?;
        let a = &self.a;
        let (data, limit) = if constant(&args[1]) == Some(0) {
            let data = a.add(ptr, 32);
            a.load_word(ptr);
            a.push_word(1);
            a.op(ADD);
            (data, a.take())
        } else {
            let offset = *scope.vars.get(&local(&args[1])?)?;
            a.dup(ptr, 32);
            a.dup(offset, 32);
            a.op(ADD);
            a.push_word(32);
            a.op(ADD);
            let data = a.take();
            let limit = a.num(0);
            let done = a.label();
            a.load_word(ptr);
            a.dup(offset, 32);
            a.op(LT);
            a.branch_top(done);
            a.load_word(ptr);
            a.dup(offset, 32);
            a.op(SUB);
            a.push_word(1);
            a.op(ADD);
            a.store(limit);
            a.mark(done);
            (data, limit)
        };
        Some(SliceRow { data, limit, count: &args[2], fields })
    }

    fn emit_slice_row(&self, scope: &mut Scope, plan: &SliceRow<'_>, chunk: Local) -> Result<(Reg, Reg)> {
        let a = &self.a;
        let len = self.read_operand(scope, plan.count)?;
        a.dup(len, 32);
        a.dup(plan.limit, 32);
        a.op(LT);
        a.require_top();
        a.dup(HP, 32);
        a.dup(len, 32);
        a.op(ADD);
        a.push_word(32);
        a.op(ADD);
        let row = a.take();
        scope.vars.insert(chunk, HP);
        a.dup(len, 32);
        a.dup(plan.data, 4);
        a.dup(len, 4);
        a.op(DUP);
        a.push_word(plan.fields.len() as u32);
        for (i, field) in plan.fields.iter().enumerate() {
            if let Some(id) = local(field) {
                a.dup(scope.vars[&id], 32);
            } else {
                self.stack(scope, field, 32, (i as u32 + 1) * 32)?;
            }
        }
        a.dup(row, 32);
        a.push_word((plan.fields.len() as u32 + 1) * 32);
        a.op(ADD);
        a.store(HP);
        scope.vars.remove(&chunk);
        Ok((row, len))
    }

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
        let append_first = rest.is_empty() && between.is_empty();
        let (setup, rest) = if append_first {
            let Some((last, prefix)) = setup.split_last() else { return Ok(false) };
            (prefix, std::slice::from_ref(last))
        } else {
            (setup, rest)
        };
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
        let select = |inner: &mut Scope, head: Label, end: Label, capacity: Option<Reg>| -> Result<()> {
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
                self.statement(inner, &then_body[0])?;
                if let Some(capacity) = capacity {
                    a.load_word(ptr);
                    a.store(capacity);
                }
                a.mark(next);
            }
            self.statement(inner, advance)?;
            self.stack(scope, filter, 1, 0)?;
            if invert {
                a.branch_top(head);
            } else {
                let enter = a.label();
                a.branch_top(enter);
                a.jump(head);
                a.mark(enter);
            }
            Ok(())
        };
        let mut inner = scope.clone();
        let deferred = matches!(setup, [Stmt::Decl { value: Value {
            value: Expr::Call { target: Target::Builtin(Builtin::Slice), .. }, ..
        }, .. }]) && between.is_empty() && !append_first;
        let empty = deferred.then(|| a.label());
        if let Some(skip) = empty { select(&mut inner, a.label(), skip, None)?; }
        let capacity = a.length(ptr);
        let available = a.length(dst);
        let used = a.copy(available);
        let observed = analysis::references(condition, bytes) || analysis::references(filter, bytes);
        let chunk = local(&args[1]).unwrap();
        let updated = match edits {
            [edit] if between.is_empty() => mutation::updated_item(id, bytes, item, edit),
            _ => None,
        };
        let row_value = updated.as_ref().unwrap_or(item);
        let slice = if between.is_empty() && !append_first && (edits.is_empty() || updated.is_some()) {
            self.slice_row(scope, setup, chunk, local(target).unwrap(), row_value)
        } else { None };
        let head = a.label();
        let end = a.label();
        let append_row = deferred.then(|| a.label());
        if let Some(first) = append_row { a.jump(first); }
        select(&mut inner, head, end, Some(capacity))?;
        if let Some(first) = append_row { a.mark(first); }
        let (row, span) = if let Some(plan) = slice {
            let (row, count) = self.emit_slice_row(&mut inner, &plan, chunk)?;
            (row, Some((plan.data, count)))
        } else {
            for stmt in setup {
                if !self.projected_statement(&mut inner, stmt)? { self.statement(&mut inner, stmt)?; }
            }
            if append_first { a.append_chunk(dst, available, used, inner.vars[&chunk]); }
            (self.replacement_value(&inner, row_value)?, None)
        };
        a.ensure_space(ptr, capacity);
        a.load_word(ptr);
        a.word_address(ptr);
        let slot = a.take();
        a.write(slot, row, 32);
        a.adjust_length(ptr, ADD, 1);
        for stmt in between {
            self.statement(&mut inner, stmt)?;
        }
        if let Some((data, count)) = span {
            a.append_span(dst, available, used, data, count);
        } else if !append_first {
            a.append_chunk(dst, available, used, inner.vars[&chunk]);
        }
        if observed { a.write(dst, used, 32); }
        if let [edit] = edits && updated.is_none() {
            if !self.edit_inserted(&inner, &[insert.clone(), append.clone()], edit)? {
                self.statement(&mut inner, edit)?;
                a.load_word(ptr);
                a.store(capacity);
            }
        }
        a.jump(head);
        a.mark(end);
        if !observed { a.write(dst, used, 32); }
        if let Some(skip) = empty { a.mark(skip); }
        a.release(mark, &[]);
        Ok(true)
    }
}

struct StridedRows<'a> {
    scalars: Vec<(Local, &'a Value)>,
    limit: Local,
    period: Local,
    index: Local,
    divisor: u32,
    source: &'a [u8],
    offset: &'a Value,
    width: &'a Value,
    call: Option<&'a [Value]>,
    chunk: Local,
    fields: Vec<Value>,
    summary: Option<&'a Value>,
}

fn split_binary(v: &Value, token: Token) -> Option<(&Value, &Value)> {
    match &v.value {
        Expr::Binary { op, left, right, .. } if *op == token => Some((left, right)),
        _ => None,
    }
}

fn independent(v: &Value) -> bool {
    let mut closed = true;
    analysis::visit(v, &mut |e| closed &= !matches!(e, Expr::Local(_)));
    closed && mutation::scalar(v)
}

fn length_of(v: &Value) -> Option<Local> {
    let Expr::Call { target: Target::Builtin(Builtin::Len), args, .. } = &v.value else { return None };
    local(&args[0])
}

fn row_fields(row: &Value, chunk: Local) -> Option<Vec<Value>> {
    fn replace_len(v: &mut Value, id: Local) {
        if length_of(v) == Some(id) {
            v.value = Expr::Local(id);
        } else {
            analysis::children(v, |child| replace_len(child, id));
        }
    }
    let Expr::Call { target: Target::Constructor, args, .. } = &row.value else { return None };
    let (last, fields) = args.split_last()?;
    if local(last) != Some(chunk) || fields.len() > 32 { return None; }
    let mut fields = fields.to_vec();
    for field in &mut fields {
        replace_len(field, chunk);
        if !mutation::scalar(field) { return None; }
    }
    Some(fields)
}

impl<'a> StridedRows<'a> {
    fn parse(body: &'a [Stmt]) -> Option<Self> {
        let at = body.iter().position(|s| matches!(s, Stmt::While(_)))?;
        let (init, rest) = body.split_at(at);
        let [Stmt::While(inner), tail @ .., Stmt::Halt(Some(out))] = rest else { return None };
        let Expr::Call { target: Target::Constructor, args, .. } = &out.value else { return None };
        let [live, saved, stream] = args.as_slice() else { return None };
        let (live, saved, stream) = (local(live)?, local(saved)?, local(stream)?);
        if live == saved { return None; }
        let summary = match tail {
            [] => None,
            [Stmt::If { condition, then_body, else_branch: None }] if independent(condition) => {
                let [Stmt::Halt(Some(sum))] = then_body.as_slice() else { return None };
                let (both, bytes) = split_binary(sum, Token::Plus)?;
                let (x, y) = split_binary(both, Token::Plus)?;
                if (length_of(x)?, length_of(y)?, length_of(bytes)?) != (live, saved, stream) { return None; }
                Some(condition)
            }
            _ => return None,
        };
        let [Stmt::If { condition: stop, then_body: exit, else_branch: None },
            Stmt::If { condition: capture, then_body: snapshot, else_branch: None },
            Stmt::Assign { target, value }, select @ ..] = inner.as_slice() else { return None };
        let (i, n) = split_binary(stop, Token::EqEq)?;
        let (index, limit) = (local(i)?, local(n)?);
        let (prev, one) = split_binary(value, Token::Plus)?;
        if i.ty != Ty::Uint || !matches!(exit.as_slice(), [Stmt::Break])
            || local(target)? != index || local(prev)? != index || constant(one)? != 1 { return None; }
        let (when, threshold) = split_binary(capture, Token::EqEq)?;
        let (bound, factor) = split_binary(threshold, Token::Slash)?;
        let divisor = constant(factor)?;
        let [Stmt::Assign { target, value }] = snapshot.as_slice() else { return None };
        if divisor < 2 || local(when)? != index || local(bound)? != limit
            || local(target)? != saved || local(value)? != live { return None; }
        let (test, selected) = match select {
            [Stmt::If { condition, then_body, else_branch: None }] =>
                (split_binary(condition, Token::EqEq)?, then_body.as_slice()),
            [Stmt::If { condition, then_body, else_branch: None }, steps @ ..]
                if matches!(then_body.as_slice(), [Stmt::Continue]) =>
                (split_binary(condition, Token::NotEq)?, steps),
            _ => return None,
        };
        let (pos, stride) = split_binary(test.0, Token::Percent)?;
        let period = local(stride)?;
        if constant(test.1)? != 0 || local(pos)? != index || period == index || limit == index { return None; }
        let (value, call, chunk, selected) = match selected {
            [Stmt::TupleDecl { bindings, value }, guard, rest @ ..] => {
                let Expr::Call { target: Target::Builtin(Builtin::Call), args, .. } = &value.value else { return None };
                let [ok, reply] = bindings.as_slice() else { return None };
                if !external::failure_guard(guard, *ok) || !args[..2].iter().all(mutation::scalar) { return None; }
                (&args[2], Some(args.as_slice()), *reply, rest)
            }
            [Stmt::Decl { binding, value }, Stmt::TupleDecl { bindings, value: send }, guard, rest @ ..] => {
                let Expr::Call { target: Target::Builtin(Builtin::Call), args, .. } = &send.value else { return None };
                let [ok, reply] = bindings.as_slice() else { return None };
                if !external::failure_guard(guard, *ok) || local(&args[2])? != *binding
                    || !args[..2].iter().all(mutation::scalar) { return None; }
                match rest {
                    [Stmt::Assign { target, value: assigned }, after @ ..]
                        if local(target) == Some(*binding) && local(assigned) == Some(*reply) =>
                        (value, Some(args.as_slice()), *binding, after),
                    _ => (value, Some(args.as_slice()), *reply, rest),
                }
            }
            [Stmt::Decl { binding, value }, rest @ ..] => (value, None, *binding, rest),
            _ => return None,
        };
        let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &value.value else { return None };
        let [pool, offset, width] = args.as_slice() else { return None };
        let pool = local(pool)?;
        if value.ty != Ty::Bytes || !mutation::scalar(offset) || analysis::references(offset, index)
            || !stackable(width)
        { return None; }
        let (insert, append, edits) = match selected {
            [push, append, edits @ ..] if resize(push, Builtin::Push).is_some() => (push, append, edits),
            [append, push] => (push, append, &[][..]),
            _ => return None,
        };
        let [array, item] = resize(insert, Builtin::Push)? else { return None };
        let Stmt::Assign { target, value } = append else { return None };
        let Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } = &value.value else { return None };
        if local(array)? != live || local(target)? != stream || local(&args[0])? != stream
            || local(&args[1])? != chunk || target.ty != Ty::Bytes { return None; }
        let fields = match edits {
            [] => row_fields(item, chunk)?,
            [edit] => row_fields(&mutation::updated_item(live, stream, item, edit)?, chunk)?,
            _ => return None,
        };
        let mut scalars = Vec::new();
        let mut source = None;
        for stmt in init {
            let Stmt::Decl { binding, value } = stmt else { return None };
            if [live, saved, stream].contains(binding) {
                if !empty(value) { return None; }
            } else if *binding == pool {
                let Expr::Constant(data) = &value.value else { return None };
                source = Some(data.as_slice());
            } else if *binding == index {
                if constant(value)? != 0 { return None; }
            } else if independent(value) {
                scalars.push((*binding, value));
            } else { return None; }
        }
        let bound = scalars.iter().find(|(id, _)| *id == limit)?.1;
        let max = constant(bound).or_else(|| constant(split_binary(bound, Token::BitAnd)?.1))?;
        if max > u32::MAX / 128 || !scalars.iter().any(|(id, _)| *id == period) { return None; }
        let available = |v: &Value| {
            let mut valid = true;
            analysis::visit(v, &mut |e| {
                if let Expr::Local(id) = e {
                    valid &= *id == index || *id == chunk || scalars.iter().any(|(key, _)| key == id);
                }
            });
            valid
        };
        if !available(width) || !fields.iter().all(available)
            || call.is_some_and(|args| !args[..2].iter().all(available)) { return None; }
        Some(Self { scalars, limit, period, index, divisor, source: source?, offset, width, call, chunk, fields, summary })
    }
}

impl StridedRows<'_> {
    fn scalar_bound(&self, id: Local) -> Option<u32> {
        let init = self.scalars.iter().find(|(key, _)| *key == id)?.1;
        constant(init).or_else(|| constant(split_binary(init, Token::BitAnd)?.1))
    }

    fn width_bound(&self) -> Option<u32> {
        if let Some(n) = constant(self.width) { return Some(n); }
        if let Some(id) = local(self.width) { return self.scalar_bound(id); }
        let (max, rem) = split_binary(self.width, Token::Minus)?;
        let (_, modulus) = split_binary(rem, Token::Percent)?;
        let (base, one) = split_binary(modulus, Token::Plus)?;
        let id = local(max)?;
        if local(base)? != id || constant(one)? != 1 { return None; }
        self.scalar_bound(id)
    }

    fn checked_width(&self) -> Value {
        fn simplify(v: &mut Value, params: &[(Local, &Value)]) {
            analysis::children(v, |child| simplify(child, params));
            if let Expr::Binary { op: Token::Percent | Token::Slash, right, check_divisor, .. } = &mut v.value
                && let Some((x, y)) = split_binary(right, Token::Plus)
                && let Some(id) = local(x)
                && constant(y) == Some(1)
                && let Some((_, init)) = params.iter().find(|(key, _)| *key == id)
                && split_binary(init, Token::BitAnd).and_then(|(_, mask)| constant(mask)).is_some()
            {
                *check_divisor = false;
            }
        }
        let mut width = self.width.clone();
        simplify(&mut width, &self.scalars);
        width
    }
}

impl Asm {
    fn row_prefix(&self, value: Reg, bound: Option<u32>) {
        let significant = 4 - bound.unwrap_or(u32::MAX).leading_zeros() / 8;
        for i in 0..significant { self.pair(value + 31 - i, 1, DUP); }
        if significant < 4 { self.push(&[0; 4][significant as usize..]); }
    }
}

struct RowBatch {
    count: Reg,
    saved: Reg,
    table: Reg,
    stream: Reg,
    total: Reg,
    fixed: u32,
}

const ROW_DESCRIPTOR_BYTES: u32 = 4 * 32;

impl Generator<'_> {
    fn summary_branch(&self, test: &Value, to: Label) -> Result<()> {
        if let Some((left, right)) = split_binary(test, Token::NotEq)
            && left.ty == Ty::Uint && constant(right) == Some(0)
        {
            if let Some((v, shift)) = split_binary(left, Token::Shr)
                && let Some(bits) = constant(shift) && bits < 256
            {
                self.stack(&Scope::default(), v, 32, 0)?;
                let mask = (BigUint::from(1u32) << bits) - 1u32;
                let bytes = mask.to_bytes_be();
                self.a.push_parts(&[0; 32][bytes.len()..], &bytes);
                self.a.op(GT);
            } else {
                self.a.push_word(0);
                self.stack(&Scope::default(), left, 32, 32)?;
                self.a.op(LT);
            }
        } else {
            self.stack(&Scope::default(), test, 1, 0)?;
        }
        self.a.branch_top(to);
        Ok(())
    }

    fn compact_rows(&self, plan: &StridedRows<'_>, fail: Label) -> Result<bool> {
        if plan.call.is_some_and(|args| !matches!(&args[0].value, Expr::Constant(to) if external::is_identity(to))
            || constant(&args[1]) != Some(0))
        { return Ok(false); }
        let Some(count_bound @ 1..=255) = plan.scalar_bound(plan.limit) else { return Ok(false) };
        if plan.scalar_bound(plan.period).is_none_or(|n| n > 255) { return Ok(false); }
        let size = u32::try_from(plan.source.len())?;
        let Some(offset_bound) = constant(plan.offset).or_else(|| plan.scalar_bound(local(plan.offset)?))
            else { return Ok(false) };
        let width_bound = plan.width_bound().unwrap_or(size).min(size);
        if offset_bound > size || width_bound > 255 { return Ok(false); }
        let width_expr = plan.checked_width();
        let Some((width, cut)) = split_binary(&width_expr, Token::Minus) else { return Ok(false) };
        let Some((mul, _)) = split_binary(cut, Token::Percent) else { return Ok(false) };
        let Some((trim, i)) = split_binary(mul, Token::Star) else { return Ok(false) };
        let (Some(max_width), Some(factor)) = (local(width), local(trim)) else { return Ok(false) };
        if local(i) != Some(plan.index) || plan.width_bound().is_none_or(|m| m > 255)
            || plan.scalar_bound(factor).is_none_or(|m| m > 255)
            || plan.fields.iter().any(|field| analysis::references(field, plan.chunk)
                && !matches!(split_binary(field, Token::Plus), Some((left,right))
                    if !analysis::references(left, plan.chunk) && local(right)==Some(plan.chunk)))
        { return Ok(false); }
        let a = &self.a;
        let mut scope = Scope::default();
        let init = |id| plan.scalars.iter().find(|(key, _)| *key == id).unwrap().1;
        let raw = a.peak();
        a.op(CALLVALUE);
        let word = |v: &Value| -> Result<()> {
            if let Some(lane) = abi_fold::input_byte(v) {
                a.push(&[0; 31]);
                a.pair(raw + lane, 1, DUP);
                Ok(())
            } else { self.stack(&Scope::default(), v, 32, 0) }
        };
        let empty = a.label();
        let active = a.label();
        word(init(plan.limit))?;
        word(init(plan.period))?;
        a.op(LT);
        a.branch_top(empty);
        word(init(plan.limit))?;
        a.push_word(0);
        a.op(GT);
        a.branch_top(active);
        a.mark(empty);
        let zero = a.label();
        let mut empty_at = raw + 32;
        if let Some(test) = plan.summary {
            if let Some((left,right)) = split_binary(test, Token::NotEq)
                && constant(right) == Some(0)
                && let Some((v,shift)) = split_binary(left, Token::Shr)
                && matches!(v.value, Expr::Call { target: Target::Builtin(Builtin::CallValue), .. })
                && let Some(bits @ 0..256) = constant(shift)
            {
                let mask = (BigUint::from(1u32) << bits) - 1u32;
                let bytes = mask.to_bytes_be();
                a.push_parts(&[0;32][bytes.len()..], &bytes);
                a.op(GT);
                a.branch_top(zero);
                empty_at = raw;
            } else { self.summary_branch(test, zero)?; }
        }
        a.push_parts(&12u32.to_le_bytes(), &[0; 12]);
        a.pair(empty_at, 16, RETURN);
        a.mark(zero);
        a.push_parts(&[0;32], &[empty_at.to_be_bytes(),32u32.to_be_bytes()].concat());
        a.op(RETURN);
        a.mark(active);
        a.push(&[0;96]);
        let mut next = raw + 128;
        for (id, v) in &plan.scalars {
            word(v)?;
            scope.vars.insert(*id, next);
            next += 32;
        }
        let period = scope.vars[&plan.period];
        let limit = scope.vars[&plan.limit];
        let selected = a.label();
        a.branch(period, selected);
        a.jump(fail);
        a.mark(selected);
        let count = next;
        let saved = count + 32;
        a.dup(limit, 32);
        a.dup(period, 32);
        a.op(DIV);
        a.dup(count, 32);
        a.push_word(plan.divisor);
        a.op(DIV);
        let available = saved + 32;
        a.push_word(size);
        self.stack(&scope, plan.offset, 32, 0)?;
        a.op(SUB);
        let data = available + 32;
        let index = data + 32;
        let width = index + 32;
        let payload = width + 32;
        let source = payload + 32;
        let output = source + size;
        a.push_word(source);
        self.stack(&scope, plan.offset, 32, 0)?;
        a.op(ADD);
        a.dup(period, 32);
        a.dup(available, 32);
        a.push_word(0);
        scope.vars.insert(plan.index, index);
        scope.vars.insert(plan.chunk, width);
        a.push(plan.source);
        let summary = a.label();
        if let Some(test) = plan.summary { self.summary_branch(test, summary)?; }
        let call = || {
            if plan.call.is_some() {
                let mut operands = [0; 52];
                operands[19] = 4;
                a.push(&operands);
                a.dup(width, 4);
                a.op(CALL);
                a.require_top();
            }
        };
        let step = || {
            a.dup(index, 32);
            a.dup(period, 32);
            a.op(ADD);
        };
        let check = || -> Result<()> {
            self.stack(&scope, &width_expr, 32, 0)?;
            a.pair(width, 32, SWAP);
            a.dup(width, 32);
            a.op(LT);
            a.branch_top(fail);
            Ok(())
        };
        let fixed = 4 + plan.fields.iter().map(|v| values::width(&v.ty).unwrap()).sum::<u32>();
        let bound = width_bound + fixed;
        let total_bound = width_bound * count_bound;
        let live_bound = count_bound * (bound + 4);
        let stride = output;
        let arena = stride + 32;
        let table = arena + 32;
        let end = table + 32;
        let operands = end + 32;
        let state = operands + 92;
        let origin = state + 32;
        let headers = origin + 32;
        let workspace = headers + 32;
        let n = scope.vars[&max_width];
        let t = scope.vars[&factor];
        let lanes = |input: [u32;8]| input.map(u32::to_be_bytes).concat();
        a.dup(n, 32);
        a.push_word(1);
        a.op(ADD);
        const INLINE: u32 = 8;
        a.dup(count, 32);
        a.push_word(INLINE+1);
        a.op(ADD);
        a.push_word(32);
        a.op(MUL);
        a.dup(arena, 32);
        a.push_word(workspace);
        a.op(ADD);
        a.dup(count, 32);
        a.dup(period, 32);
        a.op(MUL);
        a.push_word(224);
        a.op(SHL);
        a.dup(n, 32);
        a.dup(t, 32);
        a.push(&[0; 32]);
        a.dup(count, 1);
        a.push(&[0; 3]);
        a.push(&(workspace-32).to_be_bytes());
        a.push(&(workspace+32).to_be_bytes());
        a.push(&32u32.to_be_bytes());
        a.push(&[0; 4]);
        a.dup(data, 4);
        a.push(&[0; 4]);
        a.dup(period,32);
        a.push_word(1);
        a.op(SUB);
        a.pair(FRAME,32,SWAP);
        a.pair(origin,32,POP);
        a.dup(FRAME,4);
        a.push(&lanes([0,0xff00_0000+fixed+4,32,32,0,fixed,0,0])[4..]);
        a.dup(table, 32);
        a.push_word(8);
        a.op(ADD);
        a.op(ADDRESS);
        a.push(&u32::MAX.to_be_bytes());
        a.dup(arena,4);
        a.op(EXTCODECOPY);
        a.push(&[0;4]);
        a.row_prefix(count, Some(count_bound));
        let head = a.label();
        a.mark(head);
        a.pair(operands,96,DUP);
        a.dup(period,32);
        a.op(ADD);
        a.dup(stride,32);
        a.op(MULMOD);
        a.op(SUB);
        a.push(&lanes([0,1,0,0,0,1,0,1]));
        a.op(MUL);
        a.dup(state,32);
        let keep = u32::MAX;
        a.push(&lanes([keep,keep,keep,keep,keep,0,keep,0]));
        a.op(AND);
        a.dup(origin,32);
        a.op(ADD);
        a.op(ADD);
        a.pair(state,32,SWAP);
        a.pair(state+8,4,DUP);
        a.push(&32u32.to_be_bytes());
        a.op(SWAP);
        a.dup(state,32);
        a.op(OR);
        a.push_word(255);
        a.op(AND);
        a.dup(available,32);
        a.op(GT);
        a.branch_top(fail);
        a.row_prefix(state-8, Some(bound));
        let mut fields = scope.clone();
        fields.vars.insert(plan.index, state-28);
        for field in &plan.fields {
            let size = values::width(&field.ty).unwrap();
            if analysis::references(field, plan.chunk) {
                let (left, _) = split_binary(field, Token::Plus).unwrap();
                self.stack(&fields, left, 32, 0)?;
                a.push(&[0;31]);
                a.dup(state,1);
                a.op(ADD);
            } else {
                self.stack(&fields, field, size, 0)?;
            }
        }
        a.row_prefix(state, Some(width_bound));
        a.pair(state+24, 8, DUP);
        a.op(DUP);
        if plan.call.is_some() {
            let mut operands = [0; 52];
            operands[19] = 4;
            a.push(&operands);
            a.dup(state, 4);
            a.op(CALL);
            a.require_top();
            a.dup(headers,32);
            a.push(&[0;29]);
            a.pair(state+5,3,DUP);
            a.op(ADD);
            a.pair(HP,32,SWAP);
            a.pop_top(36);
        }
        a.pair(state+4,1,DUP);
        a.branch_top(head);
        a.dup(arena,32);
        a.push_word(workspace-32*(INLINE+1));
        a.op(ADD);
        a.pair(LINK,32,SWAP);
        a.dup(state,32);
        a.dup(LINK,4);
        a.push(&32u32.to_be_bytes());
        a.op(SWAP);
        a.push(&[0;29]);
        a.pair(state+5,3,DUP);
        a.pair(SCRATCH,32,SWAP);
        a.push(&[0;29]);
        a.dup(saved,32);
        a.push_word(32);
        a.op(MUL);
        a.push_word(workspace+5);
        a.op(ADD);
        a.push(&3u32.to_be_bytes());
        a.op(DUP);
        a.pair(LINK,32,SWAP);
        a.dup(SCRATCH,32);
        a.dup(count,32);
        a.push_word(fixed+4);
        a.op(MUL);
        a.op(SUB);
        a.pair(FRAME,32,SWAP);
        a.dup(SCRATCH,32);
        a.dup(LINK,32);
        a.op(ADD);
        a.dup(FRAME,32);
        a.op(ADD);
        a.push_word(12);
        a.op(ADD);
        a.pair(HP,32,SWAP);
        a.row_prefix(HP, Some(12 + 2*live_bound + total_bound));
        a.dup(table,4);
        a.push(&4u32.to_be_bytes());
        a.op(SWAP);
        a.pair(workspace+32*(INLINE+1),32,DUP);
        a.pair(state,32,SWAP);
        a.dup(HP,32);
        a.push_word(4);
        a.op(ADD);
        a.pair(HP,32,SWAP);
        a.dup(headers,32);
        a.dup(SCRATCH,32);
        a.op(ADD);
        a.push(&316u32.to_be_bytes());
        a.op(POP);
        a.row_prefix(saved,Some(count_bound));
        a.dup(headers,4);
        a.dup(LINK,4);
        a.op(DUP);
        a.row_prefix(FRAME,Some(total_bound));
        let done = a.label();
        a.dup(FRAME,32);
        a.push_word(0);
        a.op(EQ);
        a.branch_top(done);
        for i in 1..=INLINE {
            a.pair(workspace+i*32+24,8,DUP);
            a.op(DUP);
        }
        a.dup(count,32);
        a.push_word(INLINE+1);
        a.op(LT);
        a.branch_top(done);
        let copy = a.label();
        a.mark(copy);
        a.pair(state+24,8,DUP);
        a.op(DUP);
        a.pair(state+12,8,DUP);
        a.op(DUP);
        a.pair(state,32,SWAP);
        a.dup(end,32);
        a.op(LT);
        a.branch_top(copy);
        a.mark(done);
        a.dup(table,4);
        a.dup(HP,4);
        a.op(RETURN);
        if plan.summary.is_some() {
            a.mark(summary);
            a.pair(count, 64, DUP);
            a.op(ADD);
            let loop_ = a.label();
            a.mark(loop_);
            check()?;
            a.dup(width, 32);
            a.op(ADD);
            if plan.call.is_some() {
                a.dup(data, 4);
                a.dup(width, 4);
                a.op(DUP);
                call();
                a.push(&(output+32).to_be_bytes());
                a.dup(width, 4);
                a.op(POP);
                a.pair(output+32, 4, POP);
            }
            step();
            a.dup(available, 32);
            a.pair(index, 64, SWAP);
            a.pair(output+32, 64, POP);
            a.dup(index, 32);
            a.dup(limit, 32);
            a.op(GT);
            let done = a.label();
            a.branch_top(done);
            a.jump(loop_);
            a.mark(done);
            a.pair(output, 32, RETURN);
        }
        Ok(true)
    }

    pub(super) fn strided_rows(&self, body: &[Stmt]) -> Result<bool> {
        let Some(plan) = StridedRows::parse(body) else { return Ok(false) };
        let a = &self.a;
        let mut scope = Scope::default();
        let fail = a.label();
        if !self.compact_rows(&plan, fail)? {
            a.reserve_prefix(ARGS);
            self.guard_empty_batch(&plan)?;
            let batch = self.collect_row_batch(&mut scope, &plan, fail)?;
            self.emit_row_batch(&mut scope, &plan, batch)?;
        }
        a.mark(fail);
        a.pair(0, 0, REVERT);
        Ok(true)
    }

    fn guard_empty_batch(&self, plan: &StridedRows<'_>) -> Result<()> {
        let a = &self.a;
        let scope = Scope::default();
        let init = |id| plan.scalars.iter().find(|(key, _)| *key == id).unwrap().1;
        let empty = a.label();
        let active = a.label();
        self.stack(&scope, init(plan.limit), 32, 0)?;
        self.stack(&scope, init(plan.period), 32, 32)?;
        a.op(LT);
        a.branch_top(empty);
        self.stack(&scope, init(plan.limit), 32, 0)?;
        a.push_word(0);
        a.op(EQ);
        a.branch_top(empty);
        a.jump(active);
        a.mark(empty);
        let length = plan.summary.map(|_| a.label());
        if let (Some(test), Some(label)) = (plan.summary, length) {
            self.summary_branch(test, label)?;
        }
        a.push_parts(&12u32.to_le_bytes(), &[0; 12]);
        a.dup(HP, 4);
        a.push(&16u32.to_be_bytes());
        a.op(RETURN);
        if let Some(label) = length {
            a.mark(label);
            a.pair(LINK, 32, RETURN);
        }
        a.mark(active);
        Ok(())
    }

    fn collect_row_batch(&self, scope: &mut Scope, plan: &StridedRows<'_>, fail: Label) -> Result<RowBatch> {
        let a = &self.a;
        for (_, value) in &plan.scalars { self.stack(scope, value, 32, 0)?; }
        let base = a.store_words(plan.scalars.len() as u32);
        for (i, (id, _)) in plan.scalars.iter().enumerate() {
            scope.vars.insert(*id, base + i as u32 * 32);
        }
        let period = scope.vars[&plan.period];
        a.push_word(0);
        a.dup(period, 32);
        a.op(LT);
        a.require_top();
        let count = a.reg_group(2);
        a.dup(scope.vars[&plan.limit], 32);
        a.dup(period, 32);
        a.op(DIV);
        a.pair(count, 32, SWAP);
        a.dup(count, 32);
        a.push_word(plan.divisor);
        a.op(DIV);
        let saved = count + 32;
        a.pair(saved, 32, SWAP);
        a.pop_top(64);
        let offset = self.read_operand(scope, plan.offset)?;
        let size = u32::try_from(plan.source.len())?;
        let start_bound = constant(plan.offset).or_else(|| plan.scalar_bound(local(plan.offset)?));
        if start_bound.is_none_or(|n| n > size) {
            a.dup(offset, 32);
            a.push_word(size);
            a.op(GT);
            a.branch_top(fail);
        }
        a.push_word(size);
        a.dup(offset, 32);
        a.op(SUB);
        a.dup(HP, 32);
        a.dup(offset, 32);
        a.op(ADD);
        a.dup(HP, 32);
        a.push_word(size);
        a.op(ADD);
        a.dup(count, 32);
        a.push_word(ROW_DESCRIPTOR_BYTES);
        a.op(MUL);
        let available = a.store_words(4);
        let (data, table, workspace) = (available+32, available+64, available+96);
        a.push(plan.source);
        a.op(ADDRESS);
        a.push(&u32::MAX.to_be_bytes());
        a.dup(workspace, 4);
        a.op(EXTCODECOPY);
        a.dup(table, 32);
        a.dup(workspace, 32);
        a.op(ADD);
        a.dup(available, 32);
        a.dup(table, 32);
        a.dup(period, 32);
        a.pair(HP, 128, SWAP);
        a.pop_top(128);
        let stream = a.copy(HP);
        let (width, cursor, index) = (SCRATCH, LINK, FRAME);
        scope.vars.insert(plan.index, index);
        let fixed = 4 + plan.fields.iter().map(|v| values::width(&v.ty).unwrap()).sum::<u32>();
        let head = a.label();
        a.mark(head);
        self.stack(scope, &plan.checked_width(), 32, 0)?;
        a.pair(width, 32, SWAP);
        a.dup(width, 32);
        a.op(LT);
        a.branch_top(fail);
        a.dup(data, 4);
        a.dup(width, 4);
        a.op(DUP);
        if let Some(args) = plan.call {
            self.stack(scope, &args[0], 20, 0)?;
            self.stack(scope, &args[1], 32, 20)?;
            a.dup(width, 4);
            a.op(CALL);
            a.require_top();
            a.pair(width + 28, 4, SWAP);
        }
        a.pair(HP, 64, DUP);
        a.dup(index, 32);
        a.dup(width, 32);
        a.push_word(fixed);
        a.op(ADD);
        a.dup(cursor, 4);
        a.push(&ROW_DESCRIPTOR_BYTES.to_be_bytes());
        a.op(SWAP);
        a.pair(HP, 64, DUP);
        a.op(ADD);
        a.dup(available, 32);
        a.dup(cursor, 32);
        a.push_word(ROW_DESCRIPTOR_BYTES);
        a.op(ADD);
        a.dup(index, 32);
        a.dup(period, 32);
        a.op(ADD);
        a.pair(HP, 128, SWAP);
        let trailer = if plan.call.is_some() { 4 } else { 0 };
        a.pop_top(128 + ROW_DESCRIPTOR_BYTES + trailer);
        a.dup(cursor, 32);
        a.dup(stream, 32);
        a.op(LT);
        a.branch_top(head);
        let total = a.bin(HP, SUB, stream);
        Ok(RowBatch { count, saved, table, stream, total, fixed })
    }

    fn emit_row_batch(&self, scope: &mut Scope, plan: &StridedRows<'_>, batch: RowBatch) -> Result<()> {
        let a = &self.a;
        let RowBatch { count, saved, table, stream, total, fixed } = batch;
        if let Some(test) = plan.summary {
            let length = a.label();
            let output = a.label();
            self.summary_branch(test, length)?;
            a.jump(output);
            a.mark(length);
            a.pair(count, 64, DUP);
            a.op(ADD);
            a.dup(total, 32);
            a.op(ADD);
            a.dup(HP, 4);
            a.push(&32u32.to_be_bytes());
            a.op(RETURN);
            a.mark(output);
        }
        a.dup(HP, 32);
        a.push_word(8);
        a.op(ADD);
        a.dup(HP, 32);
        let count_bound = plan.scalar_bound(plan.limit);

        a.dup(saved, 32);
        a.push_word(ROW_DESCRIPTOR_BYTES);
        a.op(MUL);
        a.dup(table, 32);
        a.op(ADD);
        let rows = a.store_words(3);
        let (output, end) = (rows+32, rows+64);
        a.load_word(end);
        a.dup(stream, 32);
        a.op(SUB);
        a.dup(saved, 32);
        a.push_word(fixed+4);
        a.op(MUL);
        a.op(ADD);
        let prefix = a.take();
        a.push(&[0; 4]);
        a.row_prefix(count, count_bound);
        let cursor = SCRATCH;
        a.dup(rows, 32);
        a.dup(table, 32);
        a.dup(stream, 32);
        a.pair(HP, 96, SWAP);
        a.pop_top(96);
        let bytes = a.reg_group(4);
        let (width, index, payload) = (bytes + 32, bytes + 64, bytes + 96);
        scope.vars.insert(plan.index, index);
        scope.vars.insert(plan.chunk, width);
        let head = a.label();
        a.mark(head);
        a.dup(cursor, 4);
        a.push(&ROW_DESCRIPTOR_BYTES.to_be_bytes());
        a.op(DUP);
        a.pair(bytes, ROW_DESCRIPTOR_BYTES, SWAP);
        a.pop_top(ROW_DESCRIPTOR_BYTES);
        let row_bound = plan.width_bound().filter(|_| plan.call.is_none());
        a.row_prefix(payload, row_bound.and_then(|n| n.checked_add(fixed)));
        let mut depth = 4;
        for field in &plan.fields {
            let size = values::width(&field.ty).unwrap();
            self.stack(scope, field, size, depth)?;
            depth += size;
        }
        a.row_prefix(width, row_bound);
        a.dup(bytes, 4);
        a.dup(width, 4);
        a.op(DUP);
        a.dup(HP, 32);
        a.dup(payload, 32);
        a.op(ADD);
        a.push_word(4);
        a.op(ADD);
        a.dup(cursor, 32);
        a.push_word(ROW_DESCRIPTOR_BYTES);
        a.op(ADD);
        a.pair(HP, 64, SWAP);
        a.pop_top(64);
        a.pair(cursor, 64, DUP);
        a.op(LT);
        a.branch_top(head);
        a.row_prefix(saved, count_bound);
        a.dup(rows, 4);
        a.dup(prefix, 4);
        a.op(DUP);
        a.row_prefix(total, row_bound.and_then(|n| n.checked_mul(count_bound?)));
        a.dup(stream, 4);
        a.dup(total, 4);
        a.op(DUP);
        a.dup(HP, 32);
        a.dup(output, 32);
        a.op(SUB);
        a.dup(prefix, 32);
        a.op(ADD);
        a.dup(total, 32);
        a.op(ADD);
        a.push_word(4);
        a.op(ADD);
        a.pair(SCRATCH, 32, SWAP);
        a.push_prefix(SCRATCH);
        a.dup(output, 4);
        a.push(&4u32.to_be_bytes());
        a.op(SWAP);
        a.dup(SCRATCH, 32);
        a.push_word(4);
        a.op(ADD);
        a.pair(SCRATCH, 32, SWAP);
        a.dup(output, 4);
        a.dup(SCRATCH, 4);
        a.op(RETURN);
        Ok(())
    }
}
