use super::*;
use crate::ir::Builtin;

#[derive(Clone, Copy)]
enum Escape {
    Bytes,
    Words,
    Pinned,
}

#[derive(Default)]
struct Region {
    allocates: bool,
    roots: BTreeMap<Reg, Escape>,
    exit_allocates: bool,
    can_continue: bool,
    always_pinned: bool,
}

pub(super) fn heap_neutral(scope: &Scope, body: &Block) -> bool {
    !Region::analyze(scope,body).allocates
}

impl Region {
    fn analyze(scope: &Scope, body: &Block) -> Self {
        let mut region = Self::default();
        for stmt in body {
            region.scan(scope, stmt);
            if !region.can_continue
                && let Stmt::Expr(Value { value: Expr::Call {
                    target: Target::Builtin(Builtin::Push | Builtin::Pop), args, ..
                }, .. }) = stmt
                && let Expr::Local(id) = args[0].value
                && let Some(ptr) = scope.vars.get(&id)
                && matches!(region.roots.get(ptr), Some(Escape::Pinned))
            {
                region.always_pinned = true;
            }
        }
        region
    }

    fn write(&mut self, scope: &Scope, mut target: &Value) {
        while let Expr::Index { base, .. } | Expr::Field { base, .. } = &target.value {
            target = base;
        }
        let Some(id) = analysis::root(target) else { return };
        if values::width(&target.ty).is_some() { return; }
        self.allocates = true;
        let Some(&reg) = scope.vars.get(&id) else { return };
        let escape = match &target.ty {
            _ if scope.reserved.contains(&id) => Escape::Pinned,
            Ty::Bytes => Escape::Bytes,
            Ty::Array(elem, _) if values::width(elem).is_some() => Escape::Words,
            _ => Escape::Pinned,
        };
        self.roots.insert(reg, escape);
    }

    fn inspect(&mut self, v: &Value) {
        if self.allocates || expressions::stackable(v) { return; }
        match &v.value {
            Expr::Local(_) => (),
            Expr::Constant(_) => self.allocates = v.ty == Ty::Bytes,
            Expr::Array(_) | Expr::Call { .. } => self.allocates = true,
            Expr::Cast { value, .. } if v.ty != Ty::Bytes => self.inspect(value),
            Expr::Cast { .. } => self.allocates = true,
            Expr::Unary { operand, .. } => self.inspect(operand),
            Expr::Field { base, .. } => self.inspect(base),
            Expr::Index { base, index, .. } => {
                self.inspect(base);
                self.inspect(index);
            }
            Expr::Binary { left, right, .. } => {
                self.allocates = values::width(&left.ty).is_none();
                self.inspect(left);
                self.inspect(right);
            }
        }
    }

    fn inspect_inputs(&mut self, args: &[Value]) {
        for arg in &args[..2] { self.inspect(arg); }
        if !matches!(args[2].value, Expr::Local(_) | Expr::Constant(_))
            && abi_fold::layout(&args[2]).is_none()
        {
            self.inspect(&args[2]);
        }
    }

    fn scan(&mut self, scope: &Scope, stmt: &Stmt) {
        match stmt {
            Stmt::TupleDecl { bindings, value }
                if bindings.get(1).is_some_and(|id| scope.responses.contains_key(id)) => {
                if let Expr::Call { args, .. } = &value.value {
                    self.inspect_inputs(args);
                }
            }
            Stmt::Decl { value, .. } | Stmt::TupleDecl { value, .. } => self.inspect(value),
            Stmt::Assign { target, value } => {
                self.write(scope, target);
                self.inspect(value);
            }
            Stmt::Expr(value) => match &value.value {
                Expr::Call { target: Target::Builtin(Builtin::Push | Builtin::Pop), args, .. } =>
                    self.write(scope, &args[0]),
                Expr::Call { target: Target::Builtin(Builtin::Call), args, .. } => self.inspect_inputs(args),
                _ => self.inspect(value),
            },
            Stmt::If { condition, then_body, else_branch } => {
                self.inspect(condition);
                for s in then_body { self.scan(scope, s); }
                if let Some(other) = else_branch { self.scan(scope, other); }
            }
            Stmt::While(body) | Stmt::Block(body) => {
                for s in body { self.scan(scope, s); }
            }
            Stmt::Break => self.exit_allocates |= self.allocates,
            Stmt::Continue => self.can_continue = true,
            Stmt::Reserve(_) | Stmt::Halt(_)
            | Stmt::Revert(_) | Stmt::Return(_) => (),
        }
    }

    fn result(&mut self, ptr: Reg, ty: &Ty) {
        let kind = match ty {
            Ty::Bytes => Escape::Bytes,
            Ty::Array(elem, _) if values::width(elem).is_some() => Escape::Words,
            _ if values::width(ty).is_some() => return,
            _ => Escape::Pinned,
        };
        self.roots.insert(ptr,kind);
    }

    fn reclaim(&self, a: &Asm, base: Reg) {
        let mark = a.checkpoint();
        let pinned = a.label();
        let done = a.label();
        let mut compact = false;
        for (&ptr, kind) in &self.roots {
            if matches!(kind, Escape::Pinned) {
                a.dup(ptr,32);
                a.dup(base,32);
                a.op(LT);
                let safe = a.label();
                a.branch_top(safe);
                a.jump(pinned);
                a.mark(safe);
            } else {
                compact = true;
            }
        }
        if compact {
            let discard = a.bin(HP,SUB,base);
            let dest = a.copy(base);
            for (&ptr, kind) in &self.roots {
                if matches!(kind, Escape::Pinned) { continue; }
                let skip = a.label();
                a.dup(ptr,32);
                a.dup(base,32);
                a.op(LT);
                a.branch_top(skip);
                a.temporaries(|| {
                    let size = a.add(a.scale(a.length(ptr),matches!(kind, Escape::Words)),32);
                    a.append_mem(ptr,size);
                    a.set(ptr,dest);
                    a.set(dest,a.bin(dest,ADD,size));
                });
                a.mark(skip);
            }
            a.dup(base,4);
            a.dup(discard,4);
            a.op(POP);
            a.set(HP,dest);
        } else {
            a.rewind(base);
        }
        if self.roots.values().any(|kind| matches!(kind, Escape::Pinned)) {
            a.jump(done);
            a.mark(pinned);
            a.set(base,HP);
            a.mark(done);
        }
        a.release(mark,&[]);
    }
}

impl Asm {
    pub(super) fn reclaim_call(&self, base: Reg, ty: &Ty) {
        let mut region = Region::default();
        match ty {
            Ty::Void => (),
            Ty::Tuple(types) => {
                for (i,ty) in types.iter().enumerate() {
                    region.result(ARGS+32*i as u32,ty);
                }
            }
            _ => region.result(ARGS,ty),
        }
        region.reclaim(self,base);
    }

    fn pop_bias(&self, base: Reg) -> Reg {
        let operand_bytes = 2 * std::mem::size_of::<u32>() as u32;
        self.dup(base,32);
        self.push_word(u32::MAX);
        self.op(MUL);
        self.push_word(32 - operand_bytes);
        self.op(ADD);
        self.take()
    }

    fn rewind_loop(&self, base: Reg, bias: Reg) {
        self.dup(base,32);
        self.pair(HP, 32, SWAP);
        self.dup(bias,32);
        self.op(ADD);
        self.op(POP);
    }

    pub(super) fn rewind(&self, base: Reg) {
        self.dup(base,32);
        self.pair(HP, 32, SWAP);
        self.dup(HP,32);
        self.op(SUB);
        self.pair(SCRATCH, 32, SWAP);
        self.dup(HP,4);
        self.dup(SCRATCH,4);
        self.op(POP);
        self.pop_top(32);
    }
}

impl Generator<'_> {
    pub(super) fn scoped_block(&self, scope: &Scope, body: &Block) -> Result<()> {
        let region = Region::analyze(scope,body);
        let base = (region.allocates && region.roots.is_empty()).then(|| self.a.copy(HP));
        self.block(scope,body)?;
        if let Some(base) = base { self.a.rewind(base); }
        Ok(())
    }

    pub(super) fn emit_loop(&self, scope: &Scope, body: &Block) -> Result<()> {
        let a = &self.a;
        let region = Region::analyze(scope,body);
        let base = (region.allocates && !region.always_pinned).then(|| a.copy(HP));
        let reset = base.filter(|_| region.roots.is_empty()).map(|start| (start,a.pop_bias(start)));
        let head = a.label();
        let next = a.label();
        let end = a.label();
        let mut inner = scope.clone();
        inner.jumps = Some((if base.is_some() { next } else { head },end));
        a.mark(head);
        self.block(&inner,body)?;
        a.mark(next);
        if let Some((start,bias)) = reset {
            a.rewind_loop(start,bias);
        } else if let Some(start) = base {
            region.reclaim(a,start);
        }
        a.jump(head);
        a.mark(end);
        if region.exit_allocates && let Some((start,bias)) = reset { a.rewind_loop(start,bias); }
        Ok(())
    }
}
