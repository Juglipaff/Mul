use super::*;
use crate::ir::Builtin;

#[path = "reductions.rs"]
mod reductions;

#[derive(Clone, Copy)]
enum Escape {
    Bytes,
    Words,
    Pinned,
}

impl Escape {
    fn for_type(ty: &Ty) -> Option<Self> {
        match ty {
            Ty::Bytes => Some(Self::Bytes),
            Ty::Array(elem, _) if values::width(elem).is_some() => Some(Self::Words),
            _ if values::width(ty).is_some() => None,
            _ => Some(Self::Pinned),
        }
    }
}

#[derive(Default)]
struct Region {
    allocates: bool,
    roots: BTreeMap<Reg, Escape>,
    layouts: BTreeMap<Reg, Ty>,
    resizes: bool,
    exit_allocates: bool,
    can_continue: bool,
    always_pinned: bool,
}

pub(super) fn heap_neutral(scope: &Scope, body: &Block) -> bool {
    !Region::analyze(scope,body).allocates
}

fn private_table(scope: &Scope, body: &Block) -> Option<Local> {
    let id = body.iter().find_map(|stmt| {
        let Stmt::Assign { target, .. } = stmt else { return None };
        let Expr::Index { base, .. } = &target.value else { return None };
        if !matches!(target.ty, Ty::Struct { .. }) { return None; }
        analysis::local(base)
    })?;
    if !scope.vars.contains_key(&id) || scope.record_views.contains_key(&id)
        || scope.reserved.contains(&id) || scope.owned_records.contains_key(&id) {
        return None;
    }
    for stmt in body {
        let direct = matches!(stmt, Stmt::Assign { target, .. }
            if matches!(&target.value, Expr::Index { base, .. } if analysis::local(base) == Some(id)));
        if analysis::any_value(std::slice::from_ref(stmt), &|value, write| {
            if write && analysis::root(value) == Some(id) && !direct { return true; }
            let mut reads = 0;
            let mut supported = 0;
            analysis::visit(value, &mut |expr| match expr {
                Expr::Local(k) if *k == id => reads += 1,
                Expr::Index { base, .. } if analysis::local(base) == Some(id) => supported += 1,
                Expr::Call { target: Target::Builtin(Builtin::Len), args, .. }
                    if analysis::local(&args[0]) == Some(id) => supported += 1,
                _ => (),
            });
            reads != supported
        }) { return None; }
    }
    Some(id)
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

    fn write(&mut self, scope: &Scope, target: &Value) {
        let Some((id, ty)) = analysis::storage_root(target) else { return };
        let Some(mut escape) = Escape::for_type(ty) else { return };
        self.allocates = true;
        let Some(&reg) = scope.vars.get(&id) else { return };
        if let Some(&(_, latest)) = scope.owned_records.get(&id) {
            self.roots.insert(latest, Escape::Pinned);
            return;
        }
        if scope.reserved.contains(&id) {
            escape = Escape::Pinned;
        } else if !scope.record_views.contains_key(&id) {
            self.layouts.entry(reg).or_insert_with(|| ty.clone());
        }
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
                if matches!(target.ty, Ty::Array(..)) && !matches!(value.value, Expr::Local(_))
                    && !analysis::byte_array(&target.ty)
                {
                    self.resizes = true;
                }
                self.write(scope, target);
                self.inspect(value);
            }
            Stmt::Expr(value) => match &value.value {
                Expr::Call { target: Target::Builtin(Builtin::Push | Builtin::Pop), args, .. } => {
                    self.resizes = true;
                    self.write(scope, &args[0]);
                }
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
        if let Some(kind) = Escape::for_type(ty) {
            self.roots.insert(ptr, kind);
        }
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

    fn movable_roots<'a>(&self, region: &'a Region) -> Option<&'a BTreeMap<Reg, Ty>> {
        if region.resizes || region.layouts.len() != region.roots.len()
            || !region.roots.values().any(|kind| matches!(kind, Escape::Pinned)) { return None; }
        for ty in region.layouts.values() {
            let row = match ty {
                Ty::Bytes => continue,
                Ty::Array(elem, _) if values::width(elem).is_some() || analysis::byte_array(ty) => continue,
                Ty::Array(elem, _) => elem.as_ref(),
                _ => ty,
            };
            let fields = self.fields.get(row)?;
            if fields.len() > 16 || fields.iter().any(|t| *t != Ty::Bytes && values::width(t).is_none()) {
                return None;
            }
        }
        Some(&region.layouts)
    }

    fn copy_record(&self, ptr: Reg, ty: &Ty, discard: Reg, base: Reg) {
        let a = &self.a;
        let fields = &self.fields[ty];
        let size = (fields.len() as u32 + 1) * 32;
        let copy = a.copy(HP);
        a.dup(ptr, 4);
        a.push(&size.to_be_bytes());
        a.op(DUP);
        a.bump(size);
        for (index, field) in fields.iter().enumerate() {
            if *field != Ty::Bytes { continue; }
            a.temporaries(|| {
                let slot = a.add(copy, (index as u32 + 1) * 32);
                let bytes = a.length(slot);
                let stable = a.label();
                a.dup(bytes, 32);
                a.dup(base, 32);
                a.op(LT);
                a.branch_top(stable);
                a.dup(HP, 32);
                a.dup(discard, 32);
                a.op(SUB);
                a.store_at(slot);
                a.load_word(bytes);
                a.push_word(32);
                a.op(ADD);
                a.append_mem(bytes, a.take());
                a.mark(stable);
            });
        }
    }

    fn compact_roots(&self, roots: &BTreeMap<Reg, Ty>, base: Reg, progress: Reg, by_size: bool) -> Result<()> {
        let a = &self.a;
        let mark = a.checkpoint();
        let skip = a.label();
        if by_size {
            a.dup(HP, 32);
            a.dup(progress, 32);
            a.op(SUB);
            a.push_word(4096);
            a.op(LT);
            a.branch_top(skip);
        } else {
            a.dup(progress, 32);
            a.push_word(1);
            a.op(ADD);
            a.store(progress);
            a.dup(progress, 32);
            let interval = if roots.values().any(analysis::byte_array) { 2 } else { 8 };
            a.push_word(interval);
            a.op(LT);
            a.branch_top(skip);
            a.push_word(0);
            a.store(progress);
        }
        let discard = a.bin(HP, SUB, base);
        for (&ptr, ty) in roots {
            let temp = a.checkpoint();
            let stable = a.label();
            a.dup(ptr, 32);
            a.dup(base, 32);
            a.op(LT);
            a.branch_top(stable);
            let copy = a.copy(HP);
            let dest = a.bin(copy, SUB, discard);
            match ty {
                Ty::Bytes => a.append_mem(ptr, a.add(a.length(ptr), 32)),
                Ty::Array(elem, _) => {
                    let count = a.length(ptr);
                    a.dup(count, 32);
                    a.push_word(32);
                    a.op(MUL);
                    a.push_word(32);
                    a.op(ADD);
                    a.append_mem(ptr, a.take());
                    if values::width(elem).is_none() {
                        a.each_slot(copy, count, |slot| {
                            let row = a.length(slot);
                            let keep = a.label();
                            a.dup(row, 32);
                            a.dup(base, 32);
                            a.op(LT);
                            a.branch_top(keep);
                            a.dup(HP, 32);
                            a.dup(discard, 32);
                            a.op(SUB);
                            a.store_at(slot);
                            if elem.as_ref() == &Ty::Bytes {
                                a.append_mem(row, a.add(a.length(row), 32));
                            } else {
                                self.copy_record(row, elem, discard, base);
                            }
                            a.mark(keep);
                            Ok(())
                        })?;
                    }
                }
                _ => self.copy_record(ptr, ty, discard, base),
            }
            a.set(ptr, dest);
            a.mark(stable);
            a.release(temp, &[]);
        }
        a.dup(base, 4);
        a.dup(discard, 4);
        a.op(POP);
        a.dup(HP, 32);
        a.dup(discard, 32);
        a.op(SUB);
        a.store(HP);
        if by_size { a.set(progress, HP); }
        a.mark(skip);
        a.release(mark, &[]);
        Ok(())
    }

    pub(super) fn emit_loop(&self, scope: &Scope, body: &Block) -> Result<()> {
        if self.scalar_updates(scope, body)? { return Ok(()); }
        let a = &self.a;
        let region = Region::analyze(scope,body);
        let base = (region.allocates && !region.always_pinned).then(|| a.copy(HP));
        let roots = self.movable_roots(&region);
        let private = roots.and_then(|_| private_table(scope, body));
        if let Some(id) = private { a.detach(scope.vars[&id], false); }
        let movable = base.and_then(|start| roots
            .map(|roots| (roots, start, if private.is_some() { a.copy(HP) } else { a.num(0) })));
        let reset = base.filter(|_| region.roots.is_empty()).map(|start| (start,a.pop_bias(start)));
        let head = a.label();
        let next = a.label();
        let end = a.label();
        let mut inner = scope.clone();
        inner.jumps = Some((if base.is_some() { next } else { head },end));
        a.mark(head);
        if let Some(id) = private {
            let mark = a.checkpoint();
            for stmt in body {
                if let Stmt::Assign { target, value } = stmt
                    && analysis::root(target) == Some(id)
                    && self.replace_child(&inner, &[], target, value, Some(id))? {
                    continue;
                }
                if !self.projected_statement(&mut inner, stmt)? {
                    self.statement(&mut inner, stmt)?;
                }
            }
            a.release(mark, &[]);
        } else {
            self.block(&inner,body)?;
        }
        a.mark(next);
        if let Some((start,bias)) = reset {
            a.rewind_loop(start,bias);
        } else if let Some((roots, start, rounds)) = movable {
            self.compact_roots(roots, start, rounds, private.is_some())?;
        } else if let Some(start) = base {
            region.reclaim(a,start);
        }
        a.jump(head);
        a.mark(end);
        if region.exit_allocates && let Some((start,bias)) = reset { a.rewind_loop(start,bias); }
        Ok(())
    }
}
