use super::*;

#[derive(Clone, Copy)]
struct Progression {
    first: u32,
    step: u32,
}

impl Progression {
    fn parse(index: Local, body: &[Stmt]) -> Option<(Self, &[Stmt])> {
        let (test, selected) = match body {
            [Stmt::If { condition, then_body, else_branch: None }] => {
                (split_binary(condition, Token::EqEq)?, then_body.as_slice())
            }
            [Stmt::If { condition, then_body, else_branch: None }, rest @ ..]
                if matches!(then_body.as_slice(), [Stmt::Continue]) => {
                    (split_binary(condition, Token::NotEq)?, rest)
                }
            [Stmt::Block(items)] => return Some((Self { first: 1, step: 1 }, items)),
            items => return Some((Self { first: 1, step: 1 }, items)),
        };
        let (pos, divisor) = split_binary(test.0, Token::Percent)?;
        let step = constant(divisor)?;
        let phase = constant(test.1)?;
        if local(pos)? != index || phase >= step { return None; }
        Some((Self { first: if phase == 0 { step } else { phase }, step }, selected))
    }

    fn count(&self, a: &Asm, limit: Reg) -> Reg {
        if self.step == 1 { return limit; }
        a.dup(limit, 32);
        a.push_word(self.step);
        a.op(DIV);
        if self.first < self.step {
            a.push(&[0; 31]);
            a.dup(limit, 32);
            a.push_word(self.step);
            a.op(MOD);
            a.push_word(self.first - 1);
            a.op(GT);
            a.op(ADD);
        }
        a.take()
    }

    fn position(&self, a: &Asm, ordinal: Reg, index: Reg) {
        a.dup(ordinal, 32);
        if self.step != 1 {
            a.push_word(self.step);
            a.op(MUL);
        }
        a.push_word(self.first);
        a.op(ADD);
        a.store(index);
    }
}

struct Remote<'a> {
    address: &'a Value,
    amount: &'a Value,
    failure: &'a [u8],
}

struct Payload<'a> {
    id: Local,
    pool: Option<Local>,
    data: &'a [u8],
    width: &'a Value,
    remote: Option<Remote<'a>>,
}

type Bindings<'a> = HashMap<Local, &'a Value>;

fn resolve<'a>(v: &'a Value, init: &Bindings<'a>) -> &'a Value {
    local(v).and_then(|id| init.get(&id).copied()).unwrap_or(v)
}

fn scalar_input(v: &Value, index: Local) -> bool {
    let mut valid = mutation::scalar(v);
    analysis::visit(v, &mut |node| {
        if let Expr::Local(id) = node { valid &= *id == index; }
    });
    valid
}

impl<'a> Payload<'a> {
    fn parse(steps: &'a [Stmt], init: &Bindings<'a>, index: Local) -> Option<(Self, &'a [Stmt])> {
        let (input, body) = match steps {
            [Stmt::Decl { binding, value }, rest @ ..] => (Some((*binding, value)), rest),
            _ => (None, steps),
        };
        let (id, value, remote, tail) = match body {
            [Stmt::TupleDecl { bindings, value }, Stmt::If {
                condition, then_body, else_branch: None,
            }, rest @ ..] => {
                let Expr::Call { target: Target::Builtin(Builtin::Call), args, .. } = &value.value
                    else { return None };
                let [ok, reply] = bindings.as_slice() else { return None };
                let Expr::Unary { op: Token::Not, operand } = &condition.value else { return None };
                let [Stmt::Revert(Some(reason))] = then_body.as_slice() else { return None };
                let Expr::Constant(failure) = &reason.value else { return None };
                if local(operand)? != *ok || reason.ty != Ty::Bytes
                    || !args[..2].iter().all(|arg| scalar_input(arg, index)) { return None; }
                let remote = Remote { address: &args[0], amount: &args[1], failure };
                let source = if let Some((id, src)) = input {
                    if local(&args[2])? != id { return None; }
                    src
                } else { &args[2] };
                match rest {
                    [Stmt::Assign { target, value }, tail @ ..]
                        if local(value) == Some(*reply) && local(target) == input.map(|t| t.0) =>
                            (local(target)?, source, Some(remote), tail),
                    _ => (*reply, source, Some(remote), rest),
                }
            }
            _ => {
                let (id, value) = input?;
                (id, value, None, body)
            }
        };
        let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &value.value
            else { return None };
        let [pool, start, width] = args.as_slice() else { return None };
        let Expr::Constant(data) = &resolve(pool, init).value else { return None };
        if pool.ty != Ty::Bytes || !scalar_input(width, index) { return None; }
        let data = data.get(constant(start)? as usize..)?;
        Some((Self { id, pool: local(pool), data, width, remote }, tail))
    }

    fn width_bound(&self) -> Option<u32> {
        constant(self.width).or_else(|| {
            let (_, modulus) = split_binary(self.width, Token::Percent)?;
            constant(modulus)?.checked_sub(1)
        })
    }
}

enum Output {
    Lengths(Value),
    Sequences { framed: bool, parts: Vec<Local> },
}

impl Output {
    fn parse(result: &Value, valid: impl Fn(Local) -> bool) -> Option<Self> {
        if result.ty == Ty::Uint {
            let mut lengths = result.clone();
            fn replace(v: &mut Value, valid: &impl Fn(Local) -> bool) -> bool {
                if let Some(id) = length_of(v) {
                    if !valid(id) { return false; }
                    v.value = Expr::Local(id);
                    return true;
                }
                if local(v).is_some() { return false; }
                let mut ok = true;
                analysis::children(v, |child| ok &= replace(child, valid));
                ok
            }
            return (replace(&mut lengths, &valid) && mutation::scalar(&lengths))
                .then_some(Self::Lengths(lengths));
        }
        let (framed, fields) = match &result.value {
            Expr::Call { target: Target::Constructor, args, .. } => (true, args.as_slice()),
            _ => (false, std::slice::from_ref(result)),
        };
        let parts = fields.iter().map(local).collect::<Option<Vec<_>>>()?;
        if parts.is_empty() || !parts.iter().copied().all(valid) { return None; }
        Some(Self::Sequences { framed, parts })
    }
}

struct Builder<'a> {
    index: Local,
    limit: &'a Value,
    domain: Progression,
    payload: Payload<'a>,
    fields: Vec<Value>,
    fixed: u32,
    rows: Local,
    snapshots: BTreeMap<Local, u32>,
    stream: Option<Local>,
    output: Output,
}

impl<'a> Builder<'a> {
    fn parse(body: &'a [Stmt]) -> Option<Self> {
        let [setup @ .., Stmt::While(inner), Stmt::Halt(Some(out))] = body else { return None };
        let mut init = HashMap::new();
        for stmt in setup {
            let Stmt::Decl { binding, value } = stmt else { return None };
            if !empty(value) && !independent(value) && !matches!(value.value, Expr::Constant(_)) {
                return None;
            }
            init.insert(*binding, value);
        }
        let [Stmt::If { condition, then_body, else_branch: None }, rest @ ..] = inner.as_slice()
            else { return None };
        if !matches!(then_body.as_slice(), [Stmt::Break]) { return None; }
        let (i, stop) = split_binary(condition, Token::EqEq)?;
        let index = local(i)?;
        let limit = resolve(stop, &init);
        if i.ty != Ty::Uint || constant(init.get(&index)?)? != 0 || !independent(limit) {
            return None;
        }
        let at = rest.iter().position(|s| matches!(s, Stmt::Assign { .. }))?;
        let (captures, steps) = rest.split_at(at);
        let [Stmt::Assign { target, value }, select @ ..] = steps else { return None };
        let (previous, delta) = split_binary(value, Token::Plus)?;
        if local(target)? != index || local(previous)? != index || constant(delta)? != 1 {
            return None;
        }
        let (domain, selected) = Progression::parse(index, select)?;
        let (payload, actions) = Payload::parse(selected, &init, index)?;
        let (insert, append) = match actions {
            [push] => (push, None),
            [push, append] if resize(push, Builtin::Push).is_some() => (push, Some(append)),
            [append, push] => (push, Some(append)),
            _ => return None,
        };
        let [array, row] = resize(insert, Builtin::Push)? else { return None };
        let rows = local(array)?;
        if !empty(init.get(&rows)?) { return None; }
        let fields = row_fields(row, payload.id)?;
        if !fields.iter().all(|v| scalar_input(v, index)) { return None; }
        let fixed = fields.iter().try_fold(4u32, |sum, field| sum.checked_add(values::width(&field.ty)?))?;
        let stream = if let Some(Stmt::Assign { target, value }) = append {
            let Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } = &value.value
                else { return None };
            let id = local(target)?;
            if target.ty != Ty::Bytes || local(&args[0])? != id || local(&args[1])? != payload.id
                || !empty(init.get(&id)?) { return None; }
            Some(id)
        } else if append.is_none() { None } else { return None };
        if stream.is_some() && stream == payload.pool { return None; }
        let mut snapshots = BTreeMap::new();
        for capture in captures {
            let Stmt::If { condition, then_body, else_branch: None } = capture else { return None };
            let [Stmt::Assign { target, value }] = then_body.as_slice() else { return None };
            let (when, threshold) = split_binary(condition, Token::EqEq)?;
            let (bound, divisor) = split_binary(threshold, Token::Slash)?;
            let divisor = constant(divisor)?;
            let id = local(target)?;
            if id == rows || local(value)? != rows || !empty(init.get(&id)?) || divisor < 2
                || local(when)? != index || !dce::same_scalar(bound, stop)
                || snapshots.insert(id, divisor).is_some() { return None; }
        }
        let output = Output::parse(out, |id|
            id == rows || Some(id) == stream || snapshots.contains_key(&id))?;
        if matches!(output, Output::Lengths(_)) && payload.remote.is_some() { return None; }
        Some(Self { index, limit, domain, payload, fields, fixed, rows, snapshots, stream, output })
    }
}

#[derive(Clone, Copy)]
struct Segment {
    start: Reg,
    count: Reg,
    bytes: Reg,
}

fn uint(n: u32) -> Value {
    let mut word = vec![0; 32];
    word[28..].copy_from_slice(&n.to_be_bytes());
    Value { origin: None, ty: Ty::Uint, value: Expr::Constant(word) }
}

impl Builder<'_> {
    fn literal_rows(&self, g: &Generator<'_>) -> Result<bool> {
        let Output::Sequences { framed: false, parts } = &self.output else { return Ok(false) };
        let Some(limit) = constant(self.limit) else { return Ok(false) };
        if parts != &[self.rows] { return Ok(false); }
        let a = &g.a;
        if self.domain.first > limit {
            a.push(&[0; 4]);
            a.pair(0, 4, RETURN);
            return Ok(true);
        }
        if self.payload.remote.is_some() { return Ok(false); }
        let Some(width) = constant(self.payload.width) else { return Ok(false) };
        let count = (limit - self.domain.first) / self.domain.step + 1;
        let Some(size) = self.fixed.checked_add(width) else { return Ok(false) };
        let Some(bytes) = u64::from(count).checked_mul(u64::from(size) + 4) else { return Ok(false) };
        if count > 64 || bytes > 4096 { return Ok(false); }
        let Some(data) = self.payload.data.get(..width as usize) else {
            a.pair(0, 0, REVERT);
            return Ok(true);
        };
        a.push(&count.to_le_bytes());
        let scope = Scope::default();
        for ordinal in 0..count {
            let pos = uint(ordinal * self.domain.step + self.domain.first);
            a.push(&size.to_le_bytes());
            for v in &self.fields {
                let mut field = v.clone();
                inline::substitute(&mut field, &[self.index], std::slice::from_ref(&pos));
                g.stack(&scope, &field, values::width(&v.ty).unwrap(), 0)?;
            }
            a.push_parts(&width.to_le_bytes(), data);
        }
        a.pair(0, bytes as u32 + 4, RETURN);
        Ok(true)
    }

    fn append(&self, g: &Generator<'_>, scope: &Scope, source: Reg, width: Reg,
        failure: Option<Reg>) -> Result<()> {
        let a = &g.a;
        let bound = self.payload.width_bound();
        let length = a.add(width, self.fixed);
        let remote = self.payload.remote.as_ref();
        if remote.is_some() {
            a.push(&[0; 4]);
        } else {
            a.row_prefix(length, bound.and_then(|n| n.checked_add(self.fixed)));
        }
        for field in &self.fields {
            g.stack(scope, field, values::width(&field.ty).unwrap(), 0)?;
        }
        if remote.is_some() { a.push(&[0; 4]); } else { a.row_prefix(width, bound); }
        a.dup(source, 4);
        a.dup(width, 4);
        a.op(DUP);
        if let Some(call) = remote {
            g.stack(scope, call.address, 20, 0)?;
            g.stack(scope, call.amount, 32, 0)?;
            a.dup(width, 4);
            a.op(CALL);
            let success = a.label();
            a.branch_top(success);
            a.dup(failure.unwrap(), 4);
            a.push(&(4 + u32::try_from(call.failure.len())?).to_be_bytes());
            a.op(REVERT);
            a.mark(success);
            a.pair(width + 28, 4, SWAP);
            a.dup(HP, 32);
            a.dup(width, 32);
            a.op(ADD);
            a.push_word(self.fixed + 4);
            a.op(ADD);
            a.pair(HP, 32, SWAP);
            a.pop_top(36);
            let payload = a.bin(HP, SUB, width);
            let header = a.bin(payload, SUB, a.num(self.fixed + 4));
            let prefix = a.bin(payload, SUB, a.num(4));
            for (slot, value) in [(header, a.add(width, self.fixed)), (prefix, width)] {
                a.row_prefix(value, None);
                a.dup(slot, 4);
                a.push(&4u32.to_be_bytes());
                a.op(SWAP);
                a.pop_top(4);
            }
        } else {
            a.dup(HP, 32);
            a.dup(length, 32);
            a.op(ADD);
            a.push_word(4);
            a.op(ADD);
            a.store(HP);
        }
        Ok(())
    }

    fn collect_stream(&self, a: &Asm, rows: Reg, width: Reg) -> Segment {
        let start = a.copy(HP);
        let cursor = a.copy(rows);
        let head = a.label();
        let end = a.label();
        a.mark(head);
        a.dup(cursor, 32);
        a.dup(start, 32);
        a.op(EQ);
        a.branch_top(end);
        a.dup(cursor, 32);
        a.push_word(self.fixed);
        a.op(ADD);
        a.store(cursor);
        a.push(&[0; 28]);
        a.dup(cursor, 4);
        a.push(&4u32.to_be_bytes());
        a.op(DUP);
        a.store(width);
        a.push(&[0; 28]);
        a.row_prefix(width, None);
        a.store(width);
        let payload = a.add(cursor, 4);
        a.append_mem(payload, width);
        a.dup(payload, 32);
        a.dup(width, 32);
        a.op(ADD);
        a.store(cursor);
        a.jump(head);
        a.mark(end);
        let bytes = a.bin(HP, SUB, start);
        Segment { start, count: bytes, bytes }
    }

    fn emit(&self, g: &Generator<'_>) -> Result<()> {
        let a = &g.a;
        a.reserve_prefix(64);
        let ordinal = a.reg_group(2 + u32::try_from(self.snapshots.len())?);
        let total = ordinal + 32;
        let mut saved_bytes = ordinal + 64;
        let mut scope = Scope::default();
        let limit = g.expr(&scope, self.limit)?;
        let count = self.domain.count(a, limit);
        let mut lengths = Scope::default();
        lengths.vars.insert(self.rows, count);
        let mut segments = HashMap::new();
        let lengths_only = matches!(self.output, Output::Lengths(_));
        let source = if lengths_only { HP } else {
            let start = a.copy(HP);
            a.push(self.payload.data);
            a.bump(u32::try_from(self.payload.data.len())?);
            start
        };
        let failure = if let Some(call) = &self.payload.remote {
            let start = a.copy(HP);
            let length = u32::try_from(call.failure.len())?;
            a.push_parts(&length.to_le_bytes(), call.failure);
            a.bump(length + 4);
            Some(start)
        } else { None };
        let rows = a.copy(HP);
        for (&id, &divisor) in &self.snapshots {
            a.dup(limit, 32);
            a.push_word(divisor);
            a.op(DIV);
            let prefix = self.domain.count(a, a.take());
            lengths.vars.insert(id, prefix);
            segments.insert(id, Segment { start: rows, count: prefix, bytes: saved_bytes });
            saved_bytes += 32;
        }
        let position = a.reg();
        let width = a.reg();
        scope.vars.insert(self.index, position);
        if let Some(stream) = self.stream { lengths.vars.insert(stream, total); }
        let head = a.label();
        let done = a.label();
        a.mark(head);
        a.dup(ordinal, 32);
        a.dup(count, 32);
        a.op(EQ);
        a.branch_top(done);
        self.domain.position(a, ordinal, position);
        g.stack(&scope, self.payload.width, 32, 0)?;
        a.store(width);
        let max = u32::try_from(self.payload.data.len())?;
        if self.payload.width_bound().is_none_or(|w| w > max) {
            a.dup(width, 32);
            a.push_word(max + 1);
            a.op(LT);
            a.require_top();
        }
        if lengths_only {
            if self.stream.is_some() {
                a.dup(total, 32);
                a.dup(width, 32);
                a.op(ADD);
                a.store(total);
            }
        } else {
            self.append(g, &scope, source, width, failure)?;
        }
        a.dup(ordinal, 32);
        a.push_word(1);
        a.op(ADD);
        a.store(ordinal);
        if !lengths_only {
            for id in self.snapshots.keys() {
                let saved = segments[id];
                let hit = a.label();
                let next = a.label();
                a.dup(ordinal, 32);
                a.dup(saved.count, 32);
                a.op(EQ);
                a.branch_top(hit);
                a.jump(next);
                a.mark(hit);
                a.dup(HP, 32);
                a.dup(rows, 32);
                a.op(SUB);
                a.store(saved.bytes);
                a.mark(next);
            }
        }
        a.jump(head);
        a.mark(done);
        match &self.output {
            Output::Lengths(value) => {
                g.stack(&lengths, value, 32, 0)?;
                a.dup(HP, 4);
                a.push(&32u32.to_be_bytes());
                a.op(RETURN);
            }
            Output::Sequences { framed, parts } => {
                segments.insert(self.rows, Segment { start: rows, count, bytes: a.bin(HP, SUB, rows) });
                if let Some(id) = self.stream && parts.contains(&id) {
                    segments.insert(id, self.collect_stream(a, rows, width));
                }
                a.push_word(4 * parts.len() as u32);
                for id in parts {
                    a.dup(segments[id].bytes, 32);
                    a.op(ADD);
                }
                let size = a.take();
                let len = if *framed { a.add(size, 4) } else { size };
                if *framed { a.row_prefix(size, None); }
                for id in parts {
                    let segment = segments[id];
                    a.row_prefix(segment.count, None);
                    a.dup(segment.start, 4);
                    a.dup(segment.bytes, 4);
                    a.op(DUP);
                }
                a.dup(HP, 4);
                a.dup(len, 4);
                a.op(RETURN);
            }
        }
        Ok(())
    }
}

pub(super) fn emit(g: &Generator<'_>, body: &[Stmt]) -> Result<bool> {
    let Some(builder) = Builder::parse(body) else { return Ok(false) };
    if !builder.literal_rows(g)? { builder.emit(g)?; }
    Ok(true)
}
