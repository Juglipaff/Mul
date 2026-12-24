use super::*;

pub(super) fn word(n: u32) -> Rc<Object> {
    let mut raw = vec![0;32];
    raw[28..].copy_from_slice(&n.to_be_bytes());
    Rc::new(Object::Scalar(Rc::new(Value {
        value: Expr::Constant(raw), ty: Ty::Uint, origin: None,
    })))
}

impl Object {
    pub(super) fn fixed_length(&self) -> Option<u32> {
        match self {
            Self::Group { array: true, members } => members.len().try_into().ok(),
            Self::Bytes(parts) => {
                let mut size = Size::default();
                for part in parts { size.add(part.size())?; }
                (size.spans == 0).then_some(size.fixed)
            }
            _ => None,
        }
    }
}

impl History {
    pub(super) fn array_slice(&mut self, args: &[Value]) -> Option<Object> {
        let source = self.eval(&args[0])?;
        let Object::Group { array: true, members } = source.as_ref() else { return None };
        let start = self.number(&args[1])? as usize;
        let length = self.number(&args[2])? as usize;
        self.charge(length)?;
        let selected = members.get(start..start.checked_add(length)?)?;
        Some(Object::Group { array: true, members: selected.to_vec() })
    }

    fn update_array(&mut self, args: &[Value]) -> Option<()> {
        let id = analysis::local(&args[0])?;
        let item = if let Some(value) = args.get(1) { Some(self.eval(value)?) } else { None };
        let group = self.locals.get_mut(&id)?;
        let Object::Group { array: true, members } = Rc::make_mut(group) else { return None };
        match item {
            Some(value) => members.push(value),
            None => { members.pop()?; }
        }
        let work = members.len();
        self.charge(work)
    }

    fn sequence(&mut self, body: &[Stmt]) -> Option<()> {
        for stmt in body {
            match stmt {
                Stmt::Expr(Value { value: Expr::Call {
                    target: Target::Builtin(Builtin::Push | Builtin::Pop), args, ..
                }, .. }) => self.update_array(args)?,
                _ if matches!(self.execute(std::slice::from_ref(stmt))?, Flow::Next) => (),
                _ => return None,
            }
        }
        Some(())
    }
}

struct Bounded<'a> {
    before: &'a [Stmt],
    after: &'a [Stmt],
    loop_body: &'a [Stmt],
    tail: &'a [Stmt],
    counter: Local,
    limit: Local,
    requested: Rc<Value>,
    maximum: u32,
    result: &'a Value,
    opcode: u8,
}

impl<'a> Bounded<'a> {
    fn parse(body: &'a [Stmt]) -> Option<(Self, History)> {
        let (exit, body) = body.split_last()?;
        let (result, opcode) = match exit {
            Stmt::Halt(Some(v)) => (v, RETURN),
            Stmt::Revert(Some(v)) => (v, REVERT),
            _ => return None,
        };
        let pos = body.iter().position(|s| matches!(s, Stmt::While(_)))?;
        let (setup, rest) = body.split_at(pos);
        let [Stmt::While(inner), tail @ ..] = rest else { return None };
        let counted = mutation::Counted::parse(inner)?;
        let limit = analysis::local(counted.limit)?;
        if limit == counted.id || !setup.iter().any(|s| matches!(s,
            Stmt::Decl { value: Value { value: Expr::Array(_), ty: Ty::Array(elem, None), .. }, .. }
                if matches!(elem.as_ref(), Ty::Struct { .. }))) { return None; }
        let mut guard = None;
        let mut initial = History::default();
        for stmt in setup {
            match stmt {
                Stmt::Decl { .. } => initial.sequence(std::slice::from_ref(stmt))?,
                Stmt::If { condition, then_body, else_branch: None }
                    if guard.is_none() && matches!(then_body.as_slice(), [Stmt::Revert(None)]) => {
                    let Expr::Binary { op: Token::Gt, left, right, .. } = &condition.value
                        else { return None };
                    if analysis::local(left)? != limit { return None; }
                    guard = Some(initial.number(right)?);
                }
                _ => return None,
            }
        }
        let mut maximum = guard;
        for step in counted.steps {
            match step {
                Stmt::Decl { .. } => (),
                Stmt::Assign { target, .. } if values::width(&target.ty).is_some()
                    && ![counted.id,limit].contains(&analysis::local(target)?) => (),
                Stmt::Expr(Value { value: Expr::Call { target: Target::Builtin(Builtin::Pop), args, .. }, .. }) => {
                    let len = initial.locals.get(&analysis::local(&args[0])?)?.fixed_length()?;
                    maximum = Some(maximum.map_or(len, |old| old.min(len)));
                }
                _ => return None,
            }
        }
        let maximum = maximum?;
        let requested = initial.locals.get(&limit)?.scalar()?.clone();
        if maximum > MAX_STEPS as u32 || literal_word(&requested).is_some()
            || initial.span.is_some() || !initial.hashes.is_empty() { return None; }
        let decl = setup.iter().position(|s| matches!(s, Stmt::Decl { binding, .. } if *binding == limit))?;
        Some((Self {
            before: &setup[..decl], after: &setup[decl+1..], loop_body: &inner[1..], tail,
            counter: counted.id, limit, requested, maximum, result, opcode,
        }, initial))
    }

    fn variants(&self, max_variant_bytes: usize) -> Option<Vec<Output>> {
        let mut budget = MAX_BYTES;
        let mut work = 32 * 1024usize;
        let mut results = Vec::new();
        for count in 0..=self.maximum {
            let mut state = History::default();
            state.sequence(self.before)?;
            state.locals.insert(self.limit, word(count));
            state.sequence(self.after)?;
            if literal_word(state.locals.get(&self.counter)?.scalar()?)? != 0 { return None; }
            for _ in 0..count { state.sequence(self.loop_body)?; }
            state.sequence(self.tail)?;
            let mut parts = Vec::new();
            let (size, _) = state.eval(self.result)?.layout(&mut parts, 0)?;
            if state.span.is_some() || !state.hashes.is_empty() || size.spans != 0 { return None; }
            work = work.checked_sub(state.work)?;
            let available = budget;
            budget = budget.checked_sub(90)?;
            charge_parts(&mut budget, &parts)?;
            if available - budget > max_variant_bytes { return None; }
            results.push(Output { parts, size, opcode: self.opcode });
        }
        Some(results)
    }
}

fn scalar_cost(value: &Value) -> usize {
    let mut n = 0;
    analysis::visit(value, &mut |_| n += 1);
    37 * n
}

fn charge_parts(budget: &mut usize, parts: &[Part]) -> Option<()> {
    for part in parts {
        let cost = match part {
            Part::Scalar(value) => scalar_cost(value),
            Part::Header(_) => 9,
            Part::Literal(bytes) => bytes.len() + 5,
            _ => return None,
        };
        *budget = budget.checked_sub(cost)?;
    }
    Some(())
}

fn difference(left: &Value, right: &Value) -> Value {
    Value {
        ty: Ty::Uint, origin: None,
        value: Expr::Binary {
            op: Token::Minus, left: Box::new(left.clone()), right: Box::new(right.clone()),
            check_divisor: false,
        },
    }
}

enum Field {
    Original,
    Prefix,
    Fixed(Vec<Part>),
}

#[derive(Default)]
struct RowLayout {
    parts: Vec<Part>,
    ends: Vec<u32>,
    bytes: u32,
}

impl RowLayout {
    fn append(&mut self, row: &Object) -> Option<()> {
        let (size, _) = row.layout(&mut self.parts, 0)?;
        if size.spans != 0 { return None; }
        self.bytes = self.bytes.checked_add(size.fixed)?;
        self.ends.push(self.bytes);
        Some(())
    }
}

struct PrefixFold {
    forward: bool,
    accumulator: Local,
    seed: Rc<Value>,
    updates: Vec<Rc<Value>>,
    original: RowLayout,
    appended: RowLayout,
    fields: Vec<Field>,
    framed: bool,
    fixed_size: u32,
    prefixes: u32,
}

impl Bounded<'_> {
    fn prefix_fold(&self, mut state: History) -> Option<PrefixFold> {
        if self.maximum == 0 || literal_word(state.locals.get(&self.counter)?.scalar()?)? != 0 {
            return None;
        }
        let (_, steps) = self.loop_body.split_last()?;
        let mut table = None;
        let mut accumulator = None;
        for stmt in steps {
            match stmt {
                Stmt::Assign { target, .. } if accumulator.is_none() && target.ty == Ty::Uint =>
                    accumulator = Some(analysis::local(target)?),
                Stmt::Expr(Value { value: Expr::Call { target: Target::Builtin(Builtin::Pop), args, .. }, .. })
                    if table.is_none() => table = Some(analysis::local(&args[0])?),
                Stmt::Decl { .. } => (),
                _ => return None,
            }
        }
        let forward = table.is_none();
        let mut tail = self.tail;
        if forward && let [Stmt::Assign { target, value }, rest @ ..] = tail {
            let id = analysis::local(target)?;
            let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &value.value
                else { return None };
            if analysis::local(&args[0])? != id || state.number(&args[1])? != 0 { return None; }
            let len = state.locals.get(&id)?.fixed_length()?;
            let kept = state.eval(&args[2])?;
            if len < self.maximum || !dce::same_scalar(
                kept.scalar()?, &difference(word(len).scalar()?, &self.requested),
            ) { return None; }
            table = Some(id);
            tail = rest;
        }
        let source = table.and_then(|id| state.locals.get(&id).cloned());
        let accumulator = accumulator?;
        let seed = state.locals.get(&accumulator)?.scalar()?.clone();
        let current = Rc::new(Object::Scalar(Rc::new(Value {
            ty: Ty::Uint, value: Expr::Local(accumulator), origin: None,
        })));
        let mut budget = MAX_BYTES.checked_sub(512 + 128 * self.maximum as usize)?;
        budget = budget.checked_sub(scalar_cost(&seed) + scalar_cost(&self.requested))?;
        let mut updates = Vec::new();
        for n in 1..=self.maximum {
            let index = if forward {
                Rc::new(Object::Scalar(Rc::new(difference(&self.requested, word(n).scalar()?))))
            } else {
                word(n - 1)
            };
            state.locals.insert(self.counter, index);
            state.locals.insert(accumulator, current.clone());
            state.sequence(steps)?;
            let update = state.locals.get(&accumulator)?.scalar()?.clone();
            budget = budget.checked_sub(scalar_cost(&update))?;
            updates.push(update);
        }
        state.locals.insert(self.counter, Rc::new(Object::Scalar(self.requested.clone())));
        state.locals.insert(accumulator, current);
        if let Some(id) = table { state.locals.remove(&id); }
        let mut appended = RowLayout::default();
        for stmt in tail {
            match stmt {
                Stmt::Expr(Value { value: Expr::Call { target: Target::Builtin(Builtin::Push), args, .. }, .. })
                    if analysis::local(&args[0])? == table? => appended.append(state.eval(&args[1])?.as_ref())?,
                Stmt::Decl { .. } => state.sequence(std::slice::from_ref(stmt))?,
                _ => return None,
            }
        }
        let (outputs, record) = match &self.result.value {
            Expr::Call { target: Target::Constructor, args, .. } => (args.as_slice(), true),
            _ => (std::slice::from_ref(self.result), false),
        };
        let mut fields = Vec::new();
        let mut original = RowLayout::default();
        let mut prefixes = 0u32;
        let mut copies = 0u32;
        let mut framed = false;
        let mut fixed_size = 0u32;
        for field in outputs {
            if table.is_some() && analysis::local(field) == table {
                prefixes += 1;
                framed = record;
                fixed_size = fixed_size.checked_add(4 + appended.bytes)?;
                budget = budget.checked_sub(48)?;
                charge_parts(&mut budget, &appended.parts)?;
                fields.push(Field::Prefix);
            } else {
                let object = state.eval(field)?;
                if source.as_ref().is_some_and(|s| Rc::ptr_eq(&object, s)) {
                    copies += 1;
                    framed = record;
                    budget = budget.checked_sub(14)?;
                    fields.push(Field::Original);
                } else {
                    let mut parts = Vec::new();
                    let (size, dynamic) = object.layout(&mut parts, 0)?;
                    if size.spans != 0 { return None; }
                    charge_parts(&mut budget, &parts)?;
                    framed |= record && dynamic;
                    fixed_size = fixed_size.checked_add(size.fixed)?;
                    fields.push(Field::Fixed(parts));
                }
            }
        }
        if state.span.is_some() || !state.hashes.is_empty() { return None; }
        if copies != 0 || prefixes != 0 {
            let Object::Group { array: true, members } = source.as_deref()? else { return None };
            for member in members { original.append(member)?; }
            charge_parts(&mut budget, &original.parts)?;
            fixed_size = fixed_size.checked_add(copies.checked_mul(4 + original.bytes)?)?;
            fixed_size.checked_add(prefixes.checked_mul(original.bytes)?)?.checked_add(4)?;
        }
        Some(PrefixFold {
            forward, accumulator, seed, updates, original, appended, fields, framed, fixed_size, prefixes,
        })
    }
}

impl PrefixFold {
    fn update(&self, g: &Generator<'_>, scope: &Scope, update: &Value) -> Result<()> {
        let a = &g.a;
        if let Expr::Binary { op, left, right, .. } = &update.value
            && analysis::local(left) == Some(self.accumulator)
            && matches!(op, Token::Plus | Token::Minus | Token::Star | Token::BitAnd | Token::BitOr | Token::BitXor)
        {
            g.stack(scope, right, 32, 64)?;
            a.op(opcode::binary(op, &left.ty)?);
        } else {
            g.stack(scope, update, 32, 64)?;
            a.pair(32, 32, SWAP);
            a.pair(64, 32, POP);
        }
        Ok(())
    }

    fn select(&self, g: &Generator<'_>, scope: &Scope) -> Result<()> {
        let a = &g.a;
        let done = a.label();
        let mut starts = Vec::new();
        for (i, update) in self.updates.iter().enumerate() {
            a.dup(0, 32);
            a.push_word(i as u32);
            a.op(EQ);
            a.branch_top(starts.last().copied().unwrap_or(done));
            if self.forward {
                starts.push(a.label());
            } else {
                self.update(g, scope, update)?;
            }
        }
        a.dup(0, 32);
        a.push_word(self.updates.len() as u32);
        a.op(EQ);
        a.require_top();
        for (label, update) in starts.into_iter().zip(&self.updates).rev() {
            a.mark(label);
            self.update(g, scope, update)?;
        }
        a.mark(done);
        Ok(())
    }

    fn descriptor(&self, a: &Asm) -> Reg {
        let mut table = Vec::new();
        for removed in 0..=self.updates.len() {
            let kept = self.original.ends.len() - removed;
            let prefix = if kept == 0 { 0 } else { self.original.ends[kept - 1] };
            let len = self.fixed_size + self.prefixes * prefix;
            let count = (kept + self.appended.ends.len()) as u32;
            table.extend_from_slice(&(len + 4 * u32::from(self.framed)).to_be_bytes());
            table.extend_from_slice(&len.to_le_bytes());
            table.extend_from_slice(&count.to_le_bytes());
            table.extend_from_slice(&prefix.to_be_bytes());
        }
        a.push(&table);
        let address = 64 + table.len() as u32;
        a.dup(0, 32);
        a.push_word(16);
        a.op(MUL);
        a.push_word(64);
        a.op(ADD);
        a.dup(address, 4);
        a.push(&16u32.to_be_bytes());
        a.op(DUP);
        address + 32
    }

    fn emit(&self, g: &Generator<'_>, plan: &Bounded<'_>) -> Result<()> {
        let a = &g.a;
        let mut scope = Scope::default();
        scope.vars.insert(self.accumulator, 32);
        g.stack(&scope, &plan.requested, 32, 0)?;
        g.stack(&scope, &self.seed, 32, 32)?;
        self.select(g, &scope)?;
        let emit_parts = |parts: &[Part]| -> Result<()> {
            for part in parts {
                match part {
                    Part::Scalar(v) => g.stack(&scope, v, part.size().fixed, 0)?,
                    _ => Workspace::default().emit(g, part)?,
                }
            }
            Ok(())
        };
        let variable = self.prefixes != 0;
        let desc = if variable { self.descriptor(a) } else { 0 };
        let rows = if variable { desc + 16 } else { 64 };
        let mut start = rows;
        if !self.original.ends.is_empty() {
            a.push(&(self.original.ends.len() as u32).to_le_bytes());
            emit_parts(&self.original.parts)?;
            start += 4 + self.original.bytes;
        }
        if self.framed {
            if variable { a.pair(desc + 4, 4, DUP); } else { a.push(&self.fixed_size.to_le_bytes()); }
        }
        for field in &self.fields {
            match field {
                Field::Fixed(parts) => emit_parts(parts)?,
                Field::Original => a.pair(rows, 4 + self.original.bytes, DUP),
                Field::Prefix => {
                    a.pair(desc + 8, 4, DUP);
                    a.push(&(rows + 4).to_be_bytes());
                    a.pair(desc + 12, 4, DUP);
                    a.op(DUP);
                    emit_parts(&self.appended.parts)?;
                }
            }
        }
        if variable {
            a.push(&start.to_be_bytes());
            a.pair(desc, 4, DUP);
            a.op(plan.opcode);
        } else {
            a.pair(start, self.fixed_size + 4 * u32::from(self.framed), plan.opcode);
        }
        Ok(())
    }
}

impl Generator<'_> {
    pub(super) fn bounded_exit(&self, body: &[Stmt]) -> Result<bool> {
        let Some((plan, initial)) = Bounded::parse(body) else { return Ok(false) };
        let fold = plan.prefix_fold(initial);
        let max_variant_bytes = if fold.is_some() {
            MAX_BYTES / (plan.maximum as usize + 1)
        } else {
            MAX_BYTES
        };
        let Some(variants) = plan.variants(max_variant_bytes) else {
            let Some(fold) = fold else { return Ok(false) };
            fold.emit(self, &plan)?;
            return Ok(true);
        };
        let a = &self.a;
        self.stack(&Scope::default(), &plan.requested, 32, 0)?;
        let frame = Workspace { top: 32, ..Default::default() };
        for (n, output) in variants.iter().enumerate() {
            let next = a.label();
            a.dup(0,32);
            a.push_word(n as u32);
            a.op(GT);
            a.branch_top(next);
            for part in &output.parts { frame.emit(self, part)?; }
            frame.range(a, output.size, output.opcode);
            a.mark(next);
        }
        a.pair(0,0,REVERT);
        Ok(true)
    }
}
