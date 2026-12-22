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
    fn parse(body: &'a [Stmt]) -> Option<Self> {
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
        Some(Self {
            before: &setup[..decl], after: &setup[decl+1..], loop_body: &inner[1..], tail,
            counter: counted.id, limit, requested, maximum, result, opcode,
        })
    }

    fn variants(&self) -> Option<Vec<Output>> {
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
            budget = budget.checked_sub(90)?;
            for part in &parts {
                let cost = match part {
                    Part::Scalar(value) => {
                        let mut n = 0;
                        analysis::visit(value, &mut |_| n += 1);
                        37 * n
                    }
                    Part::Header(_) => 9,
                    Part::Literal(bytes) => bytes.len() + 5,
                    _ => return None,
                };
                budget = budget.checked_sub(cost)?;
            }
            results.push(Output { parts, size, opcode: self.opcode });
        }
        Some(results)
    }
}

impl Generator<'_> {
    pub(super) fn bounded_exit(&self, body: &[Stmt]) -> Result<bool> {
        let Some(plan) = Bounded::parse(body) else { return Ok(false) };
        let Some(variants) = plan.variants() else { return Ok(false) };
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
