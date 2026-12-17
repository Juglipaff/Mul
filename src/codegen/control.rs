use super::*;
use crate::ir::Builtin;

impl Generator<'_> {
    pub(super) fn block(&self, parent: &Scope, body: &Block) -> Result<()> {
        let mark = self.a.checkpoint();
        let mut scope = parent.clone();
        let mut index = 0;
        while let Some(stmt) = body.get(index) {
            let tail = &body[index..];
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
            if self.call_exit(&scope, tail)? { break; }
            if let Stmt::While(inner) = stmt {
                let prefix = &body[..index];
                if self.pack_loop(&scope, prefix, inner, &tail[1..])? { break; }
                if self.mutation_loop(&scope, prefix, inner)? || self.buffer_loop(&scope, prefix, inner)? {
                    index += 1;
                    continue;
                }
            }
            self.statement(&mut scope, stmt)?;
            index += 1;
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
                scope.vars.insert(*binding, a.reg());
                return Ok(());
            }
            Stmt::Decl { binding, value } => {
                let result = self.expr(scope, value)?;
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
