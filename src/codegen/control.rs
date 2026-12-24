use super::*;
use crate::ir::Builtin;

fn scalar_lifetimes(body: &[Stmt]) -> HashMap<usize, Vec<Local>> {
    let mut last = HashMap::new();
    for (index, stmt) in body.iter().enumerate() {
        if let Stmt::Decl { binding, value } = stmt && expressions::stackable(value) {
            last.insert(*binding, std::cell::Cell::new(index));
        }
        analysis::any_value(std::slice::from_ref(stmt), &|value, _| {
            analysis::visit(value, &mut |expr| {
                if let Expr::Local(id) = expr && let Some(end) = last.get(id) {
                    end.set(index);
                }
            });
            false
        });
    }
    let mut ends = HashMap::<usize, Vec<Local>>::new();
    for (id, index) in last { ends.entry(index.get()).or_default().push(id); }
    ends
}

struct Arm<'a> {
    selector: &'a Value,
    tag: &'a Value,
    action: &'a Stmt,
    output: Option<Local>,
}

impl<'a> Arm<'a> {
    fn parse(stmt: &'a Stmt) -> Option<Self> {
        let Stmt::If { condition, then_body, else_branch: None } = stmt else { return None };
        let Expr::Binary { op: Token::EqEq, left, right, .. } = &condition.value else { return None };
        let (selector, tag) = match (&left.value, &right.value) {
            (_, Expr::Constant(_)) => (left.as_ref(), right.as_ref()),
            (Expr::Constant(_), _) => (right.as_ref(), left.as_ref()),
            _ => return None,
        };
        if !expressions::stackable(selector) || !analysis::repeatable(selector)
            || !analysis::discardable(selector, &Default::default()) { return None; }
        let [action] = then_body.as_slice() else { return None };
        let output = match action {
            Stmt::Return(_) | Stmt::Halt(_) | Stmt::Revert(_) => None,
            Stmt::Assign { target, value } => {
                let id = analysis::local(target)?;
                if analysis::references(selector, id) || analysis::references(value, id)
                    || !expressions::stackable(value) || !analysis::repeatable(value)
                    || !analysis::discardable(value, &Default::default()) { return None; }
                Some(id)
            }
            _ => return None,
        };
        Some(Self { selector, tag, action, output })
    }
}

impl Generator<'_> {
    fn selection(&self, scope: &mut Scope, body: &[Stmt]) -> Result<usize> {
        let Some(first) = Arm::parse(&body[0]) else { return Ok(0) };
        let mut arms = vec![first];
        for arm in body[1..].iter().map_while(Arm::parse) {
            if arms[0].output != arm.output || !dce::same_scalar(arms[0].selector, arm.selector) { break; }
            arms.push(arm);
        }
        let consumed = arms.len();
        if consumed < 2 { return Ok(0); }
        let a = &self.a;
        let mark = a.checkpoint();
        let selector = self.read_operand(scope, arms[0].selector)?;
        let last_write = arms[0].output.is_some();
        if last_write { arms.reverse(); }
        let mut seen = std::collections::HashSet::new();
        let mut branches = Vec::new();
        for arm in arms {
            let Expr::Constant(tag) = &arm.tag.value else { unreachable!() };
            if !seen.insert(tag.as_slice()) { continue; }
            let label = a.label();
            a.dup(selector, 32);
            self.stack(scope, arm.tag, 32, 32)?;
            a.op(EQ);
            a.branch_top(label);
            branches.push((label, arm.action));
        }
        a.release(mark, &[]);
        let end = a.label();
        a.jump(end);
        for (label, action) in branches {
            a.mark(label);
            self.statement(scope, action)?;
            if last_write { a.jump(end); }
        }
        a.mark(end);
        Ok(consumed)
    }

    fn input_lanes(&self, scope: &mut Scope, body: &[Stmt]) -> usize {
        let lanes: Vec<_> = body.iter().take(32).map_while(|stmt| {
            let Stmt::Decl { binding, value } = stmt else { return None };
            Some((*binding, abi_fold::input_byte(value)?))
        }).collect();
        if lanes.len() < 3 { return 0; }
        let a = &self.a;
        a.op(CALLVALUE);
        a.store(SCRATCH);
        for &(_, offset) in &lanes {
            a.push(&[0; 31]);
            a.pair(SCRATCH + offset, 1, DUP);
        }
        let first = a.store_words(lanes.len() as u32);
        for (i, &(id, _)) in lanes.iter().enumerate() {
            scope.vars.insert(id, first + 32 * i as u32);
        }
        lanes.len()
    }

    pub(super) fn block(&self, parent: &Scope, body: &Block) -> Result<()> {
        self.guarded_block(parent, body, None)
    }

    pub(super) fn guarded_block(&self, parent: &Scope, body: &Block,
        guard: Option<abi_fold::EmptyRowExit<'_>>) -> Result<()>
    {
        let mark = self.a.checkpoint();
        let mut scope = parent.clone();
        let lifetimes = scalar_lifetimes(body);
        let mut index = if guard.is_none() { self.input_lanes(&mut scope, body) } else { 0 };
        if let Some(plan) = &guard {
            let a = &self.a;
            scope.vars.insert(plan.index, a.zeroed_reg());
            if let Some(seed @ Stmt::Decl {
                value: Value { ty: Ty::Bytes, value: Expr::Constant(_), .. }, ..
            }) = body.first() {
                self.statement(&mut scope, seed)?;
                index += 1;
            }
            let count = self.expr(&scope, plan.initializer)?;
            scope.vars.insert(plan.count, count);
            let live = a.label();
            a.branch(count, live);
            a.push(&plan.bytes);
            a.dup(HP, 4);
            a.push(&(plan.bytes.len() as u32).to_be_bytes());
            a.op(plan.op);
            a.mark(live);
            scope.nonempty_batch = Some(plan.count);
        }
        while let Some(stmt) = body.get(index) {
            if let (Some(plan), Stmt::Decl { binding, .. }) = (&guard, stmt)
                && (*binding == plan.count || *binding == plan.index)
            {
                index += 1;
                continue;
            }
            let tail = &body[index..];
            if scope.jumps.is_some() && self.hash_appended_bytes(&mut scope, tail)? {
                index += 2;
                continue;
            }
            if self.fixed_record_loop(&scope, tail)? || self.word_array_loop(&scope, tail)? { break; }
            if self.static_roots(&scope, tail)? { break; }
            if self.native_record_snapshot(&scope, tail)? { break; }
            if let Some(consumed) = self.selected_input(&mut scope, tail)? {
                index += consumed;
                continue;
            }
            let consumed = self.record_view(&mut scope, tail)?;
            if consumed != 0 {
                index += consumed;
                continue;
            }
            if let Some(count) = self.replacements(&mut scope, tail)? {
                index += count;
                continue;
            }
            if self.range_builder(&mut scope, tail)? {
                index += 3;
                continue;
            }
            if self.projected_statement(&mut scope, stmt)? {
                index += 1;
                continue;
            }
            if self.checked_boolean_call(&scope, tail)? {
                index += 2;
                continue;
            }
            if self.call_exit(&scope, tail)? { break; }
            if self.checked_bytes_call(&mut scope, tail)? {
                index += 2;
                continue;
            }
            if let Stmt::While(inner) = stmt {
                let prefix = &body[..index];
                if self.pack_loop(&scope, prefix, inner, &tail[1..])? { break; }
                if let Some(steps) = dce::forwarded_append(inner)
                    && self.pack_loop(&scope, prefix, &steps, &tail[1..])? { break; }
                if self.record_loop(&scope, inner)? || self.mutation_loop(&scope, prefix, inner)? || self.buffer_loop(&scope, prefix, inner)?
                    || self.capacity_loop(&scope, inner)?
                    || self.growing_loop(&scope, prefix, inner, &tail[1..])? {
                    index += 1;
                    continue;
                }
            }
            let selected = self.selection(&mut scope, tail)?;
            if selected == 0 && !self.edit_inserted(&scope, &body[..index], stmt)? {
                self.statement(&mut scope, stmt)?;
            }
            for _ in 0..selected.max(1) {
                if let Some(expired) = lifetimes.get(&index) {
                    for id in expired {
                        if let Some(reg) = scope.vars.remove(id) {
                            self.a.retire(mark, reg);
                        }
                    }
                }
                index += 1;
            }
        }
        self.a.release(mark, &[]);
        Ok(())
    }

    pub(super) fn projected_statement(&self, scope: &mut Scope, stmt: &Stmt) -> Result<bool> {
        let Stmt::TupleDecl { bindings, value } = stmt else { return Ok(false) };
        let [status, data] = bindings.as_slice() else { return Ok(false) };
        let Some(&plan) = scope.responses.get(data) else { return Ok(false) };
        self.project_call(scope, value, *status, *data, plan)?;
        Ok(true)
    }

    pub(super) fn statement(&self, scope: &mut Scope, stmt: &Stmt) -> Result<()> {
        let a = &self.a;
        let mark = a.checkpoint();
        match stmt {
            Stmt::Reserve(binding) => {
                scope.reserved.insert(*binding);
                scope.vars.insert(*binding, a.zeroed_reg());
                return Ok(());
            }
            Stmt::Decl { binding, value } => {
                let result = if let Some((ready, saved)) = scope.lazy_scalars.remove(binding) {
                    let done = a.label();
                    a.branch(ready, done);
                    a.set(saved, self.expr(scope, value)?);
                    a.push_word(1);
                    a.store(ready);
                    a.mark(done);
                    a.release(mark, &[]);
                    saved
                } else if values::width(&value.ty).is_some()
                    && matches!(&value.value, Expr::Constant(bytes) if bytes.iter().all(|&b| b == 0))
                {
                    a.zeroed_reg()
                } else {
                    self.expr(scope, value)?
                };
                scope.vars.insert(*binding, result);
                return Ok(());
            }
            Stmt::TupleDecl { bindings, value } => {
                let results = self.invoke(scope, value)?;
                ensure!(results.len() == bindings.len(), "tuple arity");
                a.release(mark, &results);
                scope.vars.extend(bindings.iter().copied().zip(results));
                return Ok(());
            }
            Stmt::Assign { target, value } => self.assign(scope, target, value)?,
            Stmt::Expr(value) => match &value.value {
                Expr::Call { target: Target::Builtin(Builtin::Pop), args, .. }
                    if let Some(id) = analysis::local(&args[0]) && scope.record_views.contains_key(&id) =>
                {
                    let ptr = scope.vars[&id];
                    a.push_word(0);
                    a.load_word(ptr);
                    a.op(LT);
                    a.require_top();
                    a.adjust_length(ptr, SUB, 1);
                }
                Expr::Call { target: Target::Builtin(Builtin::Call), args, .. } =>
                    self.discard_call(scope, args)?,
                Expr::Constant(_) => (),
                Expr::Call { .. } => { self.invoke(scope, value)?; }
                _ => { self.expr(scope, value)?; }
            },
            Stmt::Block(body) => self.scoped_block(scope, body)?,
            Stmt::If { condition, then_body, else_branch } =>
                self.conditional(scope, condition, then_body, else_branch.as_deref())?,
            Stmt::While(body) => self.emit_loop(scope, body)?,
            Stmt::Continue => a.jump(scope.jumps.context("continue outside loop")?.0),
            Stmt::Break => a.jump(scope.jumps.context("break outside loop")?.1),
            Stmt::Return(values) => self.emit_return(scope, values)?,
            Stmt::Halt(value) => self.emit_exit(scope, value.as_ref(), RETURN)?,
            Stmt::Revert(value) => self.emit_exit(scope, value.as_ref(), REVERT)?,
        }
        a.release(mark, &[]);
        Ok(())
    }

    fn assign(&self, scope: &Scope, target: &Value, value: &Value) -> Result<()> {
        if let Some(address) = self.record_address(scope, target, true)? {
            return self.write_record_field(scope, address, target, value);
        }
        if let Expr::Index { base, index, check_bounds: false } = &target.value
            && let Some(id) = analysis::local(base)
            && !scope.record_views.contains_key(&id)
            && expressions::stackable(index) && expressions::stackable(value)
        {
            let a = &self.a;
            let ptr = scope.vars[&id];
            self.stack(scope, index, 32, 0)?;
            a.word_address(HP);
            let dest = a.take();
            let item = self.read_operand(scope, value)?;
            a.load_word(ptr);
            a.push_word(1);
            a.op(ADD);
            a.push_word(32);
            a.op(MUL);
            let size = a.take();
            a.dup(ptr, 4);
            a.dup(size, 4);
            a.op(DUP);
            a.dup(HP, 32);
            a.dup(size, 32);
            a.op(ADD);
            a.pair(HP, 32, SWAP);
            a.store(ptr);
            a.write(dest, item, 32);
            return Ok(());
        }
        let place = self.place(scope, target)?;
        if place.path.is_empty() && expressions::stackable(value) {
            self.stack(scope, value, 32, 0)?;
            self.a.store(place.root);
        } else {
            self.replace(place, self.expr(scope, value)?);
        }
        Ok(())
    }

    fn conditional(&self, scope: &Scope, condition: &Value, yes: &Block, no: Option<&Stmt>) -> Result<()> {
        let a = &self.a;
        let mark = a.checkpoint();
        if no.is_none() && let Expr::Unary { op: Token::Not, operand } = &condition.value
            && expressions::stackable(operand)
        {
            let end = a.label();
            self.stack(scope, operand, 1, 0)?;
            a.branch_top(end);
            self.block(scope, yes)?;
            a.mark(end);
            return Ok(());
        }
        if no.is_none() && let Expr::Binary { op, left, right, .. } = &condition.value
            && matches!(op, Token::Ge | Token::Le | Token::NotEq)
            && expressions::stackable(condition)
        {
            let end = a.label();
            self.stack(scope, left, 32, 0)?;
            self.stack(scope, right, 32, 32)?;
            a.op(opcode::binary(op, &left.ty)?);
            a.branch_top(end);
            self.block(scope, yes)?;
            a.mark(end);
            return Ok(());
        }
        if no.is_none() && let Some((next, end)) = scope.jumps
            && matches!(yes.as_slice(), [Stmt::Break] | [Stmt::Continue])
            && expressions::stackable(condition)
        {
            self.stack(scope, condition, 1, 0)?;
            a.branch_top(if matches!(yes[0], Stmt::Break) { end } else { next });
            return Ok(());
        }
        if no.is_none() && let Some((index, sequence)) = buffers::length_guard(condition) {
            let end = a.label();
            self.stack(scope, index, 32, 0)?;
            a.load_word(scope.vars[&sequence]);
            a.op(LT);
            a.branch_top(end);
            self.block(scope, yes)?;
            a.mark(end);
            return Ok(());
        }
        let then_label = a.label();
        let end = a.label();
        if expressions::stackable(condition) {
            self.stack(scope, condition, 1, 0)?;
            a.branch_top(then_label);
        } else {
            a.branch(self.expr(scope, condition)?, then_label);
        }
        a.release(mark, &[]);
        if let Some(other) = no {
            self.statement(&mut scope.clone(), other)?;
            a.release(mark, &[]);
        }
        a.jump(end);
        a.mark(then_label);
        if frames::local_results(yes) {
            self.scoped_block(scope, yes)?;
        } else {
            self.block(scope, yes)?;
        }
        a.mark(end);
        Ok(())
    }
}
