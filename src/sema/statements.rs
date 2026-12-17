use super::*;

#[derive(Clone, Copy)]
struct Flow {
    falls_through: bool,
    breaks: bool,
}

const NEXT: Flow = Flow { falls_through: true, breaks: false };
const STOP: Flow = Flow { falls_through: false, breaks: false };

impl Checker<'_> {
    pub(super) fn available(&self, name: &str, span: &Span) -> Result<()> {
        if calls::builtin(name) {
            return Err(self.error(ReservedName, span, name));
        }
        if self.module().imports.contains_key(name) || self.module().structs.contains_key(name)
            || self.module().functions.contains_key(name)
        {
            return Err(self.error(DuplicateName, span, name));
        }
        Ok(())
    }

    fn bind(&mut self, binding: &Binding, ty: Ty) -> Result<()> {
        let name = &binding.name;
        let end = binding.span.end;
        let span = end.saturating_sub(name.len())..end;
        self.available(name, &span)?;
        if self.scopes.last().unwrap().contains_key(name) {
            return Err(self.error(DuplicateName, &span, name));
        }
        if self.scopes.iter().any(|s| s.contains_key(name)) {
            return Err(self.error(Shadowing, &span, name));
        }
        self.scopes.last_mut().unwrap().insert(name.clone(), (binding.span.start, ty));
        Ok(())
    }

    pub(super) fn bodies(&mut self, program: &Program) -> Result<()> {
        for item in &program.items {
            match &item.value {
                Item::Statement(stmt) => {
                    self.statement(stmt, &item.span)?;
                }
                Item::Function { name, params, body, .. } => {
                    let outer = std::mem::replace(&mut self.scopes, vec![HashMap::new()]);
                    let signature = self.declarations[&item.span.start].clone();
                    for (binding, ty) in params.iter().zip(signature.params) {
                        self.bind(binding, ty)?;
                    }
                    self.returns = Some(signature.result);
                    let flow = self.block(body)?;
                    if flow.falls_through && self.returns != Some(Ty::Void) {
                        return Err(self.error(MissingReturn, &item.span, name));
                    }
                    self.returns = None;
                    self.scopes = outer;
                }
                _ => (),
            }
        }
        Ok(())
    }

    fn block(&mut self, body: &Block) -> Result<Flow> {
        self.scopes.push(HashMap::new());
        let mut flow = NEXT;
        for stmt in body {
            let next = self.statement(&stmt.value, &stmt.span)?;
            if flow.falls_through {
                flow.breaks |= next.breaks;
                flow.falls_through = next.falls_through;
            }
        }
        self.scopes.pop();
        Ok(flow)
    }

    fn statement(&mut self, stmt: &Stmt, span: &Span) -> Result<Flow> {
        match stmt {
            Stmt::Decl { binding, value } => {
                let ty = self.resolve(&binding.ty)?;
                self.check(value, &ty)?;
                self.bind(binding, ty)?;
            }
            Stmt::TupleDecl { bindings, value } => {
                let types = self.bindings(bindings)?;
                self.check(value, &Ty::Tuple(types.clone()))?;
                for (binding, ty) in bindings.iter().zip(types) {
                    self.bind(binding, ty)?;
                }
            }
            Stmt::Assign { target, value } => {
                let ty = self.infer(target, None)?.ty;
                self.check(value, &ty)?;
            }
            Stmt::Expr(value) => {
                if !matches!(value.value, Expr::Call { .. }) {
                    return Err(self.error(InvalidStatement, span, "expected a call"));
                }
                self.infer(value, None)?;
            }
            Stmt::Block(body) => return self.block(body),
            Stmt::If { condition, then_body, else_branch } => {
                self.check(condition, &Ty::Bool)?;
                let yes = self.block(then_body)?;
                let no = match else_branch {
                    Some(other) => self.statement(&other.value, &other.span)?,
                    None => NEXT,
                };
                return Ok(Flow {
                    falls_through: yes.falls_through || no.falls_through,
                    breaks: yes.breaks || no.breaks,
                });
            }
            Stmt::While(body) => {
                self.loops += 1;
                let flow = self.block(body)?;
                self.loops -= 1;
                return Ok(if flow.breaks { NEXT } else { STOP });
            }
            Stmt::Break | Stmt::Continue => {
                if self.loops == 0 {
                    return Err(self.error(InvalidControlFlow, span, "loop control outside while"));
                }
                return Ok(Flow { breaks: matches!(stmt, Stmt::Break), ..STOP });
            }
            Stmt::Return(values) => {
                let types = match self.returns.clone() {
                    None => return Err(self.error(InvalidControlFlow, span, "return outside function")),
                    Some(Ty::Void) => vec![],
                    Some(Ty::Tuple(types)) => types,
                    Some(ty) => vec![ty],
                };
                self.arguments(values, &types, span)?;
                return Ok(STOP);
            }
            Stmt::Halt(value) | Stmt::Revert(value) => {
                if let Some(value) = value {
                    self.single(value, None)?;
                }
                return Ok(STOP);
            }
        }
        Ok(NEXT)
    }
}
