use super::*;
use crate::ir::Builtin;

#[path = "history.rs"]
mod history;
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
        if scope.record_views.contains_key(&id) {
            self.inspect(target);
            return;
        }
        let Some(mut escape) = Escape::for_type(ty) else { return };
        self.allocates = true;
        let Some(&reg) = scope.vars.get(&id) else { return };
        if let Some(&(_, latest)) = scope.owned_records.get(&id) {
            self.roots.insert(latest, Escape::Pinned);
            return;
        }
        if scope.reserved.contains(&id) {
            escape = Escape::Pinned;
        }
        self.layouts.entry(reg).or_insert_with(|| ty.clone());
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

struct SnapshotWrite<'a> {
    table: Local,
    target: &'a Value,
    value: &'a Value,
    condition: &'a Value,
    saved: Local,
}

fn snapshot_pair(body: &[Stmt]) -> Option<SnapshotWrite<'_>> {
    let [Stmt::Assign { target, value }, Stmt::If { condition, then_body, else_branch: None }, ..] = body
        else { return None };
    let Expr::Index { base, .. } = &target.value else { return None };
    let table = analysis::local(base)?;
    let [Stmt::Assign { target: dest, value: source }] = then_body.as_slice() else { return None };
    let saved = analysis::local(dest)?;
    if table == saved || analysis::local(source)? != table || !mutation::scalar(condition)
        || !matches!(target.ty, Ty::Struct { .. })
    { return None; }
    Some(SnapshotWrite { table, target, value, condition, saved })
}

fn snapshot_write<'a>(scope: &Scope, body: &'a [Stmt]) -> Option<SnapshotWrite<'a>> {
    let pair = snapshot_pair(body)?;
    if !scope.vars.contains_key(&pair.saved) { return None; }
    let writes = std::iter::once(&body[0]).chain(&body[2..]).cloned().collect();
    (private_table(scope, &writes)? == pair.table).then_some(pair)
}

fn literal_word(v: &Value) -> Option<u32> {
    let Expr::Constant(bytes) = &v.value else { return None };
    if bytes.len() != 32 || bytes[..28] != [0; 28] { return None; }
    Some(u32::from_be_bytes(bytes[28..].try_into().ok()?))
}

fn indexed_word(v: &Value) -> Option<(Local, &Value, usize)> {
    let Expr::Field { base, index: column } = &v.value else { return None };
    let Expr::Index { base, index, .. } = &base.value else { return None };
    (v.ty == Ty::Uint).then_some((analysis::local(base)?, index, *column))
}

fn length_of(v: &Value, id: Local) -> bool {
    matches!(&v.value, Expr::Call { target: Target::Builtin(Builtin::Len), args, .. }
        if analysis::local(&args[0]) == Some(id))
}

pub(super) enum WordFold {
    AddIndex,
    SumTail { accumulator: Local, pop: bool },
}

impl WordFold {
    pub(super) fn parse(stmts: &[Stmt], counter: Local) -> Option<(Local, usize, Self)> {
        use analysis::local;
        match stmts {
            [Stmt::Decl { binding, value: offset }, Stmt::Assign { target, value }] => {
                let (table, index, field) = indexed_word(target)?;
                let Expr::Binary { op: Token::Percent, left, right, .. } = &offset.value else { return None };
                if local(index)? != *binding || local(left)? != counter || !length_of(right, table) { return None; }
                let Expr::Binary { op: Token::Plus, left, right, .. } = &value.value else { return None };
                let (source, read, column) = indexed_word(left)?;
                (source == table && column == field && local(read)? == *binding && local(right)? == counter)
                    .then_some((table, field, Self::AddIndex))
            }
            [Stmt::Assign { target, value }, tail @ ..] => {
                let accumulator = local(target)?;
                let Expr::Binary { op: Token::Plus, left, right, .. } = &value.value else { return None };
                if accumulator == counter || local(left)? != accumulator { return None; }
                let (table, index, field) = indexed_word(right)?;
                let last = match tail {
                    [Stmt::Expr(Value { value: Expr::Call { target: Target::Builtin(Builtin::Pop), args, .. }, .. })]
                        if local(&args[0])? == table => index,
                    [] => {
                        let Expr::Binary { op: Token::Minus, left, right, .. } = &index.value else { return None };
                        if local(right)? != counter { return None; }
                        left.as_ref()
                    }
                    _ => return None,
                };
                let Expr::Binary { op: Token::Minus, left, right, .. } = &last.value else { return None };
                (length_of(left, table) && literal_word(right)? == 1)
                    .then_some((table, field, Self::SumTail { accumulator, pop: !tail.is_empty() }))
            }
            _ => None,
        }
    }
}

fn counter_bound(scope: &Scope, counter: Local, v: &Value) -> Option<Reg> {
    let Expr::Binary { op: Token::EqEq, left, right, .. } = &v.value else { return None };
    let bound = analysis::local(right)?;
    if counter == bound || analysis::local(left)? != counter { return None; }
    scope.vars.get(&bound).copied()
}

impl Asm {
    fn add_round_at(&self, base: Reg, i: Reg, delta: impl FnOnce()) {
        self.push(&32u32.to_be_bytes());
        self.op(DUP);
        self.dup(base, 32);
        self.op(ADD);
        self.pair(SCRATCH, 32, SWAP);
        self.load_word(SCRATCH);
        self.dup(i, 32);
        self.push_word(1);
        self.op(ADD);
        self.pair(i, 32, SWAP);
        delta();
        self.op(ADD);
        self.dup(SCRATCH, 4);
        self.push(&32u32.to_be_bytes());
        self.op(SWAP);
        self.pop_top(28 + 32 + 32);
    }

    fn advance_slot(&self, cursor: Reg) {
        self.dup(cursor, 32);
        self.push_word(32);
        self.op(ADD);
        self.pair(cursor, 32, SWAP);
    }

    fn require_rows(&self, count: Reg) {
        self.dup(count, 32);
        self.push_word(0);
        self.op(GT);
        self.require_top();
    }

    fn add_rounds(&self, ptr: Reg, count: Reg, base: Reg, i: Reg, stop: Reg) {
        let zero = self.label();
        let done = self.label();
        self.dup(i, 32);
        self.push_word(0);
        self.op(EQ);
        self.branch_top(zero);
        self.require_rows(count);
        let direct = self.label();
        self.mark(direct);
        self.dup(i, 32);
        self.dup(count, 32);
        self.op(MOD);
        self.word_address(ptr);
        self.add_round_at(base, i, || {});
        self.dup(i, 32);
        self.dup(stop, 32);
        self.op(EQ);
        self.branch_top(done);
        self.jump(direct);
        self.mark(zero);
        self.add_rounds_from_zero(ptr, count, base, i, stop);
        self.mark(done);
    }

    pub(super) fn add_rounds_from_zero(&self, ptr: Reg, count: Reg, base: Reg, i: Reg, stop: Reg) {
        let repeated = self.label();
        let done = self.label();
        self.dup(stop, 32);
        self.dup(count, 32);
        self.op(GT);
        self.branch_top(repeated);
        self.push_word(1);
        self.store(i);
        self.dup(stop, 32);
        self.push_word(1);
        self.op(EQ);
        self.branch_top(done);
        let cursor = self.add(ptr, 64);
        let first = self.label();
        self.mark(first);
        self.advance_slot(cursor);
        self.add_round_at(base, i, || {});
        self.dup(i, 32);
        self.dup(stop, 32);
        self.op(LT);
        self.branch_top(first);
        self.jump(done);
        self.mark(repeated);
        self.require_rows(count);
        let cycles = self.bin(stop, DIV, count);
        let extra = self.bin(stop, MOD, count);
        self.dup(stop, 32);
        self.dup(extra, 32);
        self.op(SUB);
        self.push_word(1);
        self.op(SUB);
        let before_extra = self.take();
        self.dup(cycles, 32);
        self.push_word(2);
        self.op(DIV);
        self.dup(cycles, 32);
        self.dup(cycles, 32);
        self.push_word(1);
        self.op(AND);
        self.op(ADD);
        self.push_word(1);
        self.op(SUB);
        self.op(MUL);
        self.dup(count, 32);
        self.op(MUL);
        let initial = self.take();
        self.dup(ptr, 32);
        self.push_word(32);
        self.op(ADD);
        self.store(cursor);
        let next = self.label();
        self.mark(next);
        self.advance_slot(cursor);
        self.add_round_at(base, i, || {
            self.dup(cycles, 32);
            self.op(MUL);
            self.dup(initial, 32);
            self.op(ADD);
            let save = self.label();
            self.dup(i, 32);
            self.dup(extra, 32);
            self.op(GT);
            self.branch_top(save);
            self.dup(before_extra, 32);
            self.op(ADD);
            self.dup(i, 32);
            self.op(ADD);
            self.mark(save);
        });
        self.dup(i, 32);
        self.dup(count, 32);
        self.op(LT);
        self.branch_top(next);
        self.set(i, stop);
        self.mark(done);
    }

    fn check_cyclic_range(&self, first: Reg, end: Reg, table: Reg, period: u32) {
        let ready = self.label();
        self.load_word(table);
        self.push_word(period - 1);
        self.op(GT);
        self.branch_top(ready);
        self.temporaries(|| {
            self.dup(first, 32);
            self.push_word(1);
            self.op(ADD);
            self.push_word(period - 1);
            self.op(AND);
            let index = self.take();
            self.dup(index, 32);
            self.load_word(table);
            self.op(LT);
            self.require_top();
            self.dup(end, 32);
            self.dup(first, 32);
            self.op(SUB);
            self.load_word(table);
            self.dup(index, 32);
            self.op(SUB);
            self.push_word(1);
            self.op(ADD);
            self.op(LT);
            self.require_top();
        });
        self.mark(ready);
    }
}

struct CyclicWrites<'a> {
    period: u32,
    selected: &'a Value,
    skip: bool,
    output: Local,
    append: &'a Stmt,
}

fn cyclic_writes<'a>(plan: &SnapshotWrite<'_>, chunk: &RollingChunk<'_>, counter: Local,
    advance: &Value, rest: &'a [Stmt]) -> Option<CyclicWrites<'a>>
{
    let Expr::Binary { op: Token::Plus, left, right, .. } = &advance.value else { return None };
    if advance.ty != Ty::Uint || analysis::local(left)? != counter || literal_word(right)? != 1 {
        return None;
    }
    let period_of = |v: &Value| {
        let Expr::Index { base, index, .. } = &v.value else { return None };
        let Expr::Binary { op: Token::Percent, left, right, .. } = &index.value else { return None };
        if analysis::local(base)? != plan.table || analysis::local(left)? != counter { return None; }
        literal_word(right)
    };
    let period = period_of(plan.target)?;
    if !period.is_power_of_two() || period > 16 { return None; }
    let Expr::Call { target: Target::Constructor, args, .. } = &plan.value.value else { return None };
    let (tail, head) = args.split_last()?;
    if !head.iter().all(mutation::scalar) { return None; }
    let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &tail.value else { return None };
    if analysis::local(&args[0])? != chunk.binding || literal_word(&args[1])? != chunk.width { return None; }
    let Expr::Binary { op: Token::Percent, left, right, .. } = &args[2].value else { return None };
    if !mutation::scalar(left) { return None; }
    let Expr::Binary { op: Token::Plus, left, right, .. } = &right.value else { return None };
    let Expr::Call { args: slice, .. } = &chunk.suffix.value else { return None };
    if analysis::local(left)? != analysis::local(&slice[2])? || literal_word(right)? != 1 { return None; }
    let [Stmt::If { condition, then_body, else_branch: None }, body @ ..] = rest else { return None };
    if !mutation::scalar(condition) { return None; }
    let skip = matches!(then_body.as_slice(), [Stmt::Continue]);
    let actions = if skip { body } else if body.is_empty() { then_body.as_slice() } else { return None };
    let [Stmt::Assign { target, value }, append @ Stmt::Assign { target: field, value: concat }] = actions
        else { return None };
    let output = analysis::local(target)?;
    if period_of(value)? != period || field.ty != Ty::Bytes { return None; }
    let Expr::Field { base, index } = &field.value else { return None };
    let Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } = &concat.value else { return None };
    let Expr::Field { base: src, index: other } = &args[0].value else { return None };
    if analysis::local(base)? != output || analysis::local(src)? != output || index != other
        || !matches!(args[1].value, Expr::Constant(_)) { return None; }
    Some(CyclicWrites { period, selected: condition, skip, output, append })
}

struct RollingChunk<'a> {
    digest: Local,
    binding: Local,
    prefix: &'a Value,
    width: u32,
    suffix: &'a Value,
}

impl<'a> RollingChunk<'a> {
    fn parse(scope: &Scope, body: &'a [Stmt]) -> Option<Self> {
        let [Stmt::Decl { binding, value: chunk }, Stmt::Assign { target, value }, ..] = body
            else { return None };
        let Expr::Call { target: Target::Builtin(Builtin::Concat), args: parts, .. } = &chunk.value
            else { return None };
        let Expr::Cast { value: prefix, .. } = &parts[0].value else { return None };
        let width = values::width(&prefix.ty)?;
        let Expr::Call { target: Target::Builtin(Builtin::Keccak), args, .. } = &value.value
            else { return None };
        let Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } = &args[0].value
            else { return None };
        let id = analysis::local(target)?;
        if chunk.ty != Ty::Bytes || !mutation::scalar(prefix) || id == *binding
            || analysis::local(&args[0]) != Some(id) || analysis::local(&args[1]) != Some(*binding)
            || scope.reserved.contains(&id) { return None; }
        Some(Self { digest: id, binding: *binding, prefix, width, suffix: &parts[1] })
    }

    fn stable(&self, advance: Local, rest: &[Stmt]) -> bool {
        let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &self.suffix.value
            else { return false };
        if !args.iter().all(|v| matches!(v.value, Expr::Local(_) | Expr::Constant(_)))
            || analysis::references(self.suffix, self.digest)
            || analysis::references(self.suffix, advance)
            || analysis::escapes(rest, &[self.digest])
        { return false; }
        !analysis::any_value(rest, &|v, write| {
            if write && analysis::root(v).is_some_and(|id| analysis::references(self.suffix, id)) {
                return true;
            }
            let mut reads = 0;
            analysis::visit(v, &mut |expr| {
                if let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = expr
                    && analysis::local(&args[0]) == Some(self.binding)
                    && matches!(&args[1].value, Expr::Constant(data) if data.last().is_some_and(|&n| u32::from(n) >= self.width))
                { reads += 1; }
            });
            reads != analysis::uses(v, self.binding)
        })
    }
}

struct StaticRow<'a> {
    fields: &'a [Value],
    len: u32,
    framed: bool,
}

impl<'a> StaticRow<'a> {
    fn parse(v: &'a Value) -> Option<Self> {
        let Expr::Call { target: Target::Constructor, args, .. } = &v.value else { return None };
        let mut len = 0u32;
        let mut framed = false;
        for arg in args {
            let n = match &arg.value {
                Expr::Constant(data) if arg.ty == Ty::Bytes => {
                    framed = true;
                    u32::try_from(data.len()).ok()?.checked_add(4)?
                }
                Expr::Constant(_) | Expr::Call { target: Target::Builtin(
                    Builtin::SelfAddress | Builtin::Caller | Builtin::CallValue), .. } => values::width(&arg.ty)?,
                _ => return None,
            };
            len = len.checked_add(n)?;
        }
        (len <= 1024).then_some(Self { fields: args, len, framed })
    }

    fn emit(&self, a: &Asm) {
        if self.framed { a.push(&self.len.to_le_bytes()); }
        for v in self.fields {
            match &v.value {
                Expr::Constant(data) => {
                    if v.ty == Ty::Bytes { a.push(&(data.len() as u32).to_le_bytes()); }
                    if !data.is_empty() { a.push(data); }
                }
                Expr::Call { target: Target::Builtin(op), .. } => a.op(opcode::builtin(*op).unwrap()),
                _ => unreachable!(),
            }
        }
    }
}

struct RowHistory<'a> {
    pick: &'a Value,
    period: u32,
    factor: u32,
    suffix: &'a [u8],
}

struct RetainedDigest<'a> {
    pool: &'a [u8],
    count: &'a Value,
    width: &'a Value,
    history: Option<RowHistory<'a>>,
}

fn row_fields(row: &Value) -> Option<(&Value, &Value)> {
    let Expr::Call { target: Target::Constructor, args, .. } = &row.value else { return None };
    let [owner, index, memo] = args.as_slice() else { return None };
    if !matches!(owner.value, Expr::Call { target: Target::Builtin(Builtin::SelfAddress), .. })
        || index.ty != Ty::Uint || memo.ty != Ty::Bytes { return None; }
    Some((index, memo))
}

fn short_bytes(v: &Value) -> Option<&[u8]> {
    let Expr::Constant(data) = &v.value else { return None };
    (v.ty == Ty::Bytes && data.len() <= u16::MAX as usize).then_some(data)
}

fn byte_bound(v: &Value) -> bool {
    let small = |x| literal_word(x).is_some_and(|n| n <= u8::MAX as u32);
    small(v) || matches!(&v.value, Expr::Binary { op: Token::BitAnd, left, right, .. }
        if small(left) || small(right))
}

impl<'a> RowHistory<'a> {
    fn parse(body: &'a [Stmt], chunk: &RollingChunk<'_>, counter: Local, advance: &Value,
        roots: [Local; 3], pick: (Local, &'a Value)) -> Option<Self>
    {
        use analysis::local;
        let write = snapshot_pair(body)?;
        let cycle = cyclic_writes(&write, chunk, counter, advance, &body[2..])?;
        if cycle.period != 2 || [write.table, write.saved, cycle.output] != roots { return None; }
        let Expr::Binary { op: Token::EqEq, left, right, .. } = &write.condition.value else { return None };
        if local(left)? != counter || local(right)? != pick.0 || !byte_bound(pick.1) { return None; }
        let Expr::Binary { op, left, right, .. } = &cycle.selected.value else { return None };
        if !matches!((cycle.skip, op), (true, Token::EqEq) | (false, Token::NotEq))
            || literal_word(right)? != 0 { return None; }
        let Expr::Binary { op: Token::Percent, left, right, .. } = &left.value else { return None };
        let period = literal_word(right)?;
        if local(left)? != counter || period < 2 { return None; }
        let (id, memo) = row_fields(write.value)?;
        if local(id)? != counter { return None; }
        let Expr::Call { args, .. } = &memo.value else { return None };
        let Expr::Binary { left: numerator, .. } = &args[2].value else { return None };
        let factor = match &numerator.value {
            Expr::Local(id) if *id == counter => 1,
            Expr::Binary { op: Token::Star, left, right, .. } if local(left)? == counter => literal_word(right)?,
            Expr::Binary { op: Token::Star, left, right, .. } if local(right)? == counter => literal_word(left)?,
            _ => return None,
        };
        let Stmt::Assign { value, .. } = cycle.append else { return None };
        let Expr::Call { args, .. } = &value.value else { return None };
        Some(Self { pick: pick.1, period, factor, suffix: short_bytes(&args[1])? })
    }
}

impl<'a> RetainedDigest<'a> {
    fn parse(body: &'a [Stmt]) -> Option<Self> {
        use analysis::local;
        let [inputs @ .., Stmt::Decl { binding: table, value: initial },
            Stmt::Decl { binding: saved, value: alias }, Stmt::Decl { binding: item, value: first },
            Stmt::Decl { binding: digest, value: seed }, Stmt::Decl { binding: i, value: start },
            Stmt::While(steps), Stmt::Halt(Some(out))] = body else { return None };
        let Expr::Array(rows) = &initial.value else { return None };
        if !matches!(initial.ty, Ty::Array(_, None)) || rows.len() != 2 || local(alias)? != *table
            || !short_bytes(seed)?.is_empty() || literal_word(start)? != 0 { return None; }
        for row in rows {
            let (id, memo) = row_fields(row)?;
            if literal_word(id)? != 0 || !short_bytes(memo)?.is_empty() { return None; }
        }
        let Expr::Index { base, index, .. } = &first.value else { return None };
        if local(base)? != *table || literal_word(index)? >= 2 { return None; }
        let Expr::Call { target: Target::Constructor, args, .. } = &out.value else { return None };
        if !args.iter().map(local).eq([*table, *saved, *item, *digest].map(Some)) { return None; }

        let [Stmt::If { condition, then_body, else_branch: None },
            Stmt::Assign { target, value: advance }, pair @ ..] = steps.as_slice() else { return None };
        let Expr::Binary { op: Token::EqEq, left, right: limit, .. } = &condition.value else { return None };
        if !matches!(then_body.as_slice(), [Stmt::Break]) || local(left)? != *i || local(target)? != *i
            || advance.ty != Ty::Uint { return None; }
        let Expr::Binary { op: Token::Plus, left, right, .. } = &advance.value else { return None };
        if local(left)? != *i || literal_word(right)? != 1 { return None; }
        let chunk = RollingChunk::parse(&Scope::default(), pair)?;
        if chunk.digest != *digest || chunk.width != 32 || local(chunk.prefix)? != *i { return None; }
        let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &chunk.suffix.value
            else { return None };
        if literal_word(&args[1])? != 0 { return None; }
        let pool_id = local(&args[0])?;
        let width_id = local(&args[2])?;
        let count_id = local(limit)?;
        let (mut pool, mut width, mut count, mut pick) = (None, None, None, None);
        for input in inputs {
            let Stmt::Decl { binding, value } = input else { return None };
            if *binding == pool_id {
                pool = Some(short_bytes(value)?);
                continue;
            }
            if value.ty != Ty::Uint || !mutation::scalar(value) || !expressions::stackable(value) {
                return None;
            }
            let mut dependent = false;
            analysis::visit(value, &mut |expr| dependent |= matches!(expr, Expr::Local(_)));
            if dependent { return None; }
            if *binding == width_id { width = Some(value); }
            else if *binding == count_id { count = Some(value); }
            else if pick.replace((*binding, value)).is_some() { return None; }
        }
        let count = count?;
        if !byte_bound(count) { return None; }
        let history = if pair.len() == 2 { None } else {
            Some(RowHistory::parse(&pair[2..], &chunk, *i, advance, [*table, *saved, *item], pick?)?)
        };
        Some(Self { pool: pool?, count, width: width?, history })
    }
}

impl Generator<'_> {
    pub(super) fn retained_digest(&self, body: &[Stmt]) -> Result<bool> {
        let Some(plan) = RetainedDigest::parse(body) else { return Ok(false) };
        let a = &self.a;
        let scope = Scope::default();
        let (count, width, pick) = (0, 32, 64);
        self.stack(&scope, plan.count, 32, 0)?;
        let nonempty = a.label();
        a.dup(count, 1);
        a.branch_top(nonempty);
        a.empty_retained_rows(None, 32);
        a.mark(nonempty);
        self.stack(&scope, plan.width, 32, 0)?;
        a.push_word(plan.pool.len() as u32 + 1);
        a.dup(width, 32);
        a.op(GT);
        a.require_top();
        let digest = if let Some(history) = &plan.history {
            self.stack(&scope, history.pick, 32, 0)?;
            pick + 32
        } else { pick };
        let pool = digest + 64;
        let scratch = pool + plan.pool.len() as u32;
        a.push_parts(&[0; 64], plan.pool);
        a.rolling_digest(count, width, pool, digest, scratch);
        if let Some(history) = plan.history {
            let ids = a.retained_indices(count, pick, history.period, scratch);
            a.emit_retained_rows(ids, digest, pool, width, history.factor, history.suffix, scratch + 160);
        } else {
            a.empty_retained_rows(Some(digest), scratch);
        }
        Ok(true)
    }

    pub(super) fn static_roots(&self, scope: &Scope, body: &[Stmt]) -> Result<bool> {
        if self.conditional_row_output(scope, body)? { return Ok(true); }
        let [Stmt::Decl { binding: table, value }, aliases @ .., seed @ Stmt::Decl { binding: digest, value: initial },
             counter @ Stmt::Decl { binding: i, value: start }, Stmt::While(steps), Stmt::Halt(Some(output))] = body
        else { return Ok(false) };
        let Expr::Array(items) = &value.value else { return Ok(false) };
        let Expr::Constant(bytes) = &initial.value else { return Ok(false) };
        let Expr::Call { target: Target::Constructor, args, .. } = &output.value else { return Ok(false) };
        let Some((last, fields)) = args.split_last() else { return Ok(false) };
        let [Stmt::If { condition, then_body, else_branch: None }, ..] = steps.as_slice() else { return Ok(false) };
        let Expr::Binary { op: Token::EqEq, left, right, .. } = &condition.value else { return Ok(false) };
        if !matches!(value.ty, Ty::Array(_, None)) || initial.ty != Ty::Bytes || bytes.len() > 1024
            || analysis::local(last) != Some(*digest) || literal_word(start).is_none()
            || analysis::local(left) != Some(*i) || !matches!(then_body.as_slice(), [Stmt::Break])
            || !mutation::scalar(right) || analysis::references(right, *i)
            || fields.len() > 8 || items.is_empty() || items.len() > 16
        { return Ok(false); }
        let Some(rows) = items.iter().map(StaticRow::parse).collect::<Option<Vec<_>>>() else { return Ok(false) };
        let mut roots = HashMap::from([(*table, None)]);
        for stmt in aliases {
            let Stmt::Decl { binding, value } = stmt else { return Ok(false) };
            let row = match &value.value {
                Expr::Local(id) if roots.contains_key(id) => roots[id],
                Expr::Index { base, index, .. } if analysis::local(base) == Some(*table) => {
                    let Some(k) = literal_word(index) else { return Ok(false) };
                    if k as usize >= rows.len() { return Ok(false); }
                    Some(k as usize)
                }
                _ => return Ok(false),
            };
            roots.insert(*binding, row);
        }
        let Some(parts) = fields.iter().map(|v| roots.get(&analysis::local(v)?).copied())
            .collect::<Option<Vec<_>>>() else { return Ok(false) };
        let row_len = |row: &StaticRow<'_>| row.len + if row.framed { 4 } else { 0 };
        let array_len = 4 + rows.iter().map(row_len).sum::<u32>();
        let fixed = 4 + parts.iter().map(|p| p.map_or(array_len, |k| row_len(&rows[k]))).sum::<u32>();
        if fixed > 4096 { return Ok(false); }
        let a = &self.a;
        let emit = || {
            for part in &parts {
                if let Some(k) = part {
                    rows[*k].emit(a);
                } else {
                    a.push(&(rows.len() as u32).to_le_bytes());
                    for row in &rows { row.emit(a); }
                }
            }
        };
        let ids = roots.keys().copied().collect::<Vec<_>>();
        let mark = a.checkpoint();
        let mut inner = scope.clone();
        if !analysis::escapes(steps, &ids) {
            self.statement(&mut inner, seed)?;
            self.statement(&mut inner, counter)?;
            self.emit_loop(&inner, steps)?;
            let ptr = inner.vars[digest];
            let n = a.length(ptr);
            let payload = a.add(ptr, 32);
            let len = a.add(n, fixed);
            let total = a.add(len, 4);
            a.push_prefix(len);
            emit();
            a.push_prefix(n);
            a.dup(payload, 4);
            a.dup(n, 4);
            a.op(DUP);
            a.dup(HP, 4);
            a.dup(total, 4);
            a.op(RETURN);
        } else {
            let normal = a.label();
            self.stack(scope, right, 32, 0)?;
            a.push_word(literal_word(start).unwrap());
            a.op(SUB);
            a.push_word(0);
            a.op(GT);
            a.branch_top(normal);
            let len = fixed + bytes.len() as u32;
            a.push(&len.to_le_bytes());
            emit();
            a.push(&(bytes.len() as u32).to_le_bytes());
            if !bytes.is_empty() { a.push(bytes); }
            a.dup(HP, 4);
            a.push(&(len + 4).to_be_bytes());
            a.op(RETURN);
            a.mark(normal);
            self.statement(&mut inner, &body[0])?;
            self.block(&inner, &body[1..].to_vec())?;
        }
        a.release(mark, &[]);
        Ok(true)
    }

    fn finish_cyclic_writes(&self, scope: &Scope, counter: Local, plan: &SnapshotWrite<'_>,
        cycle: &CyclicWrites<'_>, first: Reg, captured: Reg, selected: Reg) -> Result<()> {
        let a = &self.a;
        let live = scope.vars[&plan.table];
        let current = a.copy(live);
        let cursor = a.copy(captured);
        let mut replay = scope.clone();
        replay.vars.insert(counter, cursor);
        replay.vars.insert(plan.table, current);
        let final_pass = a.num(0);
        let latest = a.label();
        let begin = a.label();
        let next = a.label();
        let done = a.label();
        let commit = a.label();
        let exit = a.label();
        a.dup(captured, 32);
        a.dup(first, 32);
        a.op(EQ);
        a.branch_top(latest);
        a.mark(begin);
        a.detach(current, false);
        a.dup(cursor, 32);
        a.push_word(cycle.period);
        a.op(SUB);
        let limit = a.take();
        a.mark(next);
        ensure!(self.replace_child(&replay, &[], plan.target, plan.value, Some(plan.table))?,
            "expected private cyclic table");
        a.dup(cursor, 32);
        a.push_word(1);
        a.op(SUB);
        a.store(cursor);
        a.dup(cursor, 32);
        a.dup(first, 32);
        a.op(EQ);
        a.branch_top(done);
        a.dup(cursor, 32);
        a.dup(limit, 32);
        a.op(EQ);
        a.branch_top(done);
        a.jump(next);
        a.mark(done);
        a.branch(final_pass, commit);
        a.set(scope.vars[&plan.saved], current);
        a.mark(latest);
        a.set(current, live);
        a.set(cursor, scope.vars[&counter]);
        a.push_word(1);
        a.store(final_pass);
        a.jump(begin);
        a.mark(commit);
        a.set(live, current);
        a.dup(selected, 32);
        a.dup(first, 32);
        a.op(EQ);
        a.branch_top(exit);
        replay.vars.insert(counter, selected);
        let row = self.replacement_value(&replay, plan.value)?;
        a.set(scope.vars[&cycle.output], row);
        if !self.edit_inserted(&replay, &[], cycle.append)? {
            self.statement(&mut replay, cycle.append)?;
        }
        a.mark(exit);
        Ok(())
    }

    pub(super) fn hash_appended_bytes(&self, scope: &mut Scope, body: &[Stmt]) -> Result<bool> {
        let Some(RollingChunk { digest: id, binding, prefix, width, suffix }) = RollingChunk::parse(scope, body)
            else { return Ok(false) };
        let a = &self.a;
        let mark = a.checkpoint();
        let digest = scope.vars[&id];
        let (tail, count) = self.hash_range(scope, suffix)?;
        let previous = a.length(digest);
        let payload = a.add(digest, 32);
        let chunk = a.bin(HP, ADD, previous);
        let size = a.add(count, width);
        let total = a.bin(previous, ADD, size);
        let start = a.add(HP, 32);
        let result = a.bin(start, ADD, total);
        a.push_word(0);
        a.dup(payload, 4);
        a.dup(previous, 4);
        a.op(DUP);
        self.stack(scope, prefix, width, 0)?;
        a.dup(tail, 4);
        a.dup(count, 4);
        a.op(DUP);
        a.push_word(32);
        a.dup(start, 4);
        a.dup(total, 4);
        a.op(SHA3);
        a.dup(result, 32);
        a.push_word(64);
        a.op(ADD);
        a.store(HP);
        a.set(digest, result);
        a.write(chunk, size, 32);
        scope.vars.insert(binding, chunk);
        a.release(mark, &[chunk]);
        Ok(true)
    }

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
            if fields.len() > 16 || fields.iter().any(|t| *t != Ty::Bytes
                && !analysis::byte_array(t) && values::width(t).is_none()) {
                return None;
            }
        }
        Some(&region.layouts)
    }

    fn copy_record(&self, ptr: Reg, ty: &Ty, discard: Reg, base: Reg) -> Result<()> {
        let a = &self.a;
        let fields = &self.fields[ty];
        let size = (fields.len() as u32 + 1) * 32;
        let mut dynamic = fields.iter().enumerate().filter(|(_, ty)| **ty == Ty::Bytes);
        if let Some((index, _)) = dynamic.next() && dynamic.next().is_none()
            && !fields.iter().any(analysis::byte_array) {
            return a.isolated(|| {
                let first = a.read_words(ptr, size / 32);
                let offset = (index as u32 + 1) * 32;
                let bytes = first + offset;
                let stable = a.label();
                let done = a.label();
                a.dup(bytes, 32);
                a.dup(base, 32);
                a.op(LT);
                a.branch_top(stable);
                a.load_word(bytes);
                a.push_word(32);
                a.op(ADD);
                let length = a.take();
                a.pair(first, offset, DUP);
                a.dup(HP, 32);
                a.dup(discard, 32);
                a.op(SUB);
                a.push_word(size);
                a.op(ADD);
                if offset + 32 < size { a.pair(bytes + 32, size - offset - 32, DUP); }
                a.dup(bytes, 4);
                a.dup(length, 4);
                a.op(DUP);
                a.dup(HP, 32);
                a.dup(length, 32);
                a.op(ADD);
                a.push_word(size);
                a.op(ADD);
                a.store(HP);
                a.jump(done);
                a.mark(stable);
                a.pair(first, size, DUP);
                a.bump(size);
                a.mark(done);
                Ok(())
            });
        }
        let copy = a.copy(HP);
        a.dup(ptr, 4);
        a.push(&size.to_be_bytes());
        a.op(DUP);
        a.bump(size);
        for (index, field) in fields.iter().enumerate() {
            if analysis::byte_array(field) {
                let mark = a.checkpoint();
                let slot = a.add(copy, (index as u32 + 1) * 32);
                let array = a.length(slot);
                let stable = a.label();
                a.dup(array, 32);
                a.dup(base, 32);
                a.op(LT);
                a.branch_top(stable);
                a.dup(HP, 32);
                a.dup(discard, 32);
                a.op(SUB);
                a.store_at(slot);
                let start = a.copy(HP);
                let count = a.length(array);
                a.append_mem(array, a.add(a.scale(count, true), 32));
                a.each_slot(start, count, |child| {
                    let ptr = a.length(child);
                    let keep = a.label();
                    a.dup(ptr, 32);
                    a.dup(base, 32);
                    a.op(LT);
                    a.branch_top(keep);
                    a.dup(HP, 32);
                    a.dup(discard, 32);
                    a.op(SUB);
                    a.store_at(child);
                    a.append_mem(ptr, a.add(a.length(ptr), 32));
                    a.mark(keep);
                    Ok(())
                })?;
                a.mark(stable);
                a.release(mark, &[]);
                continue;
            }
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
        Ok(())
    }

    fn nested_buffers(&self, ty: &Ty) -> bool {
        let row = if let Ty::Array(elem, _) = ty { elem.as_ref() } else { ty };
        self.fields.get(row).is_some_and(|fields| fields.iter().any(analysis::byte_array))
    }

    fn collection_period(&self, roots: &BTreeMap<Reg, Ty>) -> Option<Reg> {
        let a = &self.a;
        let tables = roots.iter().filter(|(_, ty)|
            matches!(ty, Ty::Array(elem, _) if self.fields.contains_key(elem.as_ref())));
        if tables.clone().count() < 2 || roots.values().any(|t| self.nested_buffers(t)) {
            return None;
        }
        a.push_word(0);
        for (&ptr, _) in tables {
            let missing = a.label();
            a.dup(ptr, 32);
            a.push_word(0);
            a.op(EQ);
            a.branch_top(missing);
            a.load_word(ptr);
            a.op(ADD);
            a.mark(missing);
        }
        let count = a.take();
        let ready = a.label();
        a.dup(count, 32);
        a.push_word(8);
        a.op(GT);
        a.branch_top(ready);
        a.push_word(8);
        a.store(count);
        a.mark(ready);
        Some(count)
    }

    fn compact_roots(&self, roots: &BTreeMap<Reg, Ty>, base: Reg, progress: Reg, by_size: bool,
        period: Option<Reg>, snapshot: Option<(Reg, Reg, Reg)>) -> Result<()> {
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
            if let Some(interval) = period {
                a.dup(interval, 32);
            } else if roots.values().any(|ty| self.nested_buffers(ty)) {
                a.push_word(3);
                if let Some((ptr, _, promoted)) = snapshot && matches!(roots[&ptr], Ty::Array(..)) {
                    let ready = a.label();
                    a.branch(promoted, ready);
                    a.dup(ptr, 32);
                    a.push_word(0);
                    a.op(EQ);
                    a.branch_top(ready);
                    a.load_word(ptr);
                    a.op(ADD);
                    a.mark(ready);
                }
            } else if roots.values().any(analysis::byte_array) {
                a.push_word(2);
            } else {
                a.push_word(8);
            }
            a.op(LT);
            a.branch_top(skip);
            a.push_word(0);
            a.store(progress);
        }
        let discard = a.bin(HP, SUB, base);
        let mut order = roots.iter().collect::<Vec<_>>();
        if let Some((snapshot, _, _)) = snapshot {
            order.sort_by_key(|(reg, _)| **reg != snapshot);
        }
        for (&ptr, ty) in order {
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
                                self.copy_record(row, elem, discard, base)?;
                            }
                            a.mark(keep);
                            Ok(())
                        })?;
                    }
                }
                _ => self.copy_record(ptr, ty, discard, base)?,
            }
            a.set(ptr, dest);
            if let Some((first, watermark, promoted)) = snapshot && ptr == first {
                a.branch(promoted, stable);
                a.push_word(1);
                a.store(promoted);
                a.dup(HP, 32);
                a.dup(discard, 32);
                a.op(SUB);
                a.store(watermark);
            }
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
        if let Some((_, watermark, _)) = snapshot { a.set(base, watermark); }
        if by_size { a.set(progress, HP); }
        a.mark(skip);
        a.release(mark, &[]);
        Ok(())
    }

    fn rolling_loop(&self, scope: &Scope, body: &Block) -> Result<bool> {
        let [Stmt::If { condition, then_body, else_branch: None },
            step @ Stmt::Assign { target, value }, pair @ ..] = body.as_slice()
            else { return Ok(false) };
        let Some(counter) = analysis::local(target) else { return Ok(false) };
        let Some(chunk) = RollingChunk::parse(scope, pair) else { return Ok(false) };
        let rest = &pair[2..];
        if !matches!(then_body.as_slice(), [Stmt::Break]) || !mutation::scalar(condition)
            || !mutation::scalar(value) || chunk.width != 32 || !chunk.stable(counter, rest)
        { return Ok(false); }
        let tail = rest.to_vec();
        let region = Region::analyze(scope, &tail);
        let roots = self.movable_roots(&region);
        if !tail.is_empty() && roots.is_none() { return Ok(false); }
        let a = &self.a;
        let mark = a.checkpoint();
        let head = a.label();
        let work = a.label();
        let next = a.label();
        let end = a.label();
        let mut inner = scope.clone();
        inner.jumps = Some((next, end));
        self.stack(scope, condition, 1, 0)?;
        a.branch_top(end);
        let snapshot = snapshot_write(scope, rest);
        let bound = counter_bound(scope, counter, condition);
        let counted = if tail.is_empty() && analysis::local(chunk.prefix) == Some(counter)
            && let Some(limit) = bound
            && let Expr::Binary { op: Token::Plus, left, right, .. } = &value.value
            && analysis::local(left) == Some(counter) && literal_word(right) == Some(1)
        { Some((limit, a.label())) } else { None };
        let cycle = snapshot.as_ref().and_then(|plan| cyclic_writes(plan, &chunk, counter, value, &rest[2..]))
            .map(|cycle| {
                let first = a.copy(scope.vars[&counter]);
                (cycle, first, a.copy(first), a.copy(first), a.label())
            });
        self.statement(&mut inner, step)?;
        let digest = scope.vars[&chunk.digest];
        let (suffix, len) = self.hash_range(scope, chunk.suffix)?;
        let payload = a.add(digest, 32);
        let previous = a.length(digest);
        let size = a.add(len, 32);
        let initial = a.bin(previous, ADD, size);
        let total = a.add(size, 32);
        a.set(digest, HP);
        let start = a.add(digest, 32);
        let word = a.add(digest, 64);
        a.dup(payload, 4);
        a.dup(previous, 4);
        a.op(DUP);
        self.stack(scope, chunk.prefix, 32, 0)?;
        a.dup(suffix, 4);
        a.dup(len, 4);
        a.op(DUP);
        a.push_word(32);
        a.dup(digest, 4);
        a.dup(initial, 4);
        a.op(SHA3);
        if counted.is_some() { a.dup(scope.vars[&counter], 32); } else { a.push_word(0); }
        a.dup(suffix, 4);
        a.dup(len, 4);
        a.op(DUP);
        a.dup(digest, 4);
        a.dup(initial, 4);
        a.op(POP);
        a.dup(word, 32);
        a.dup(size, 32);
        a.op(ADD);
        a.store(HP);
        if analysis::escapes(rest, &[chunk.binding]) {
            inner.vars.insert(chunk.binding, a.copy(HP));
            a.dup(size, 32);
            a.dup(word, 4);
            a.dup(size, 4);
            a.op(DUP);
            a.advance(total);
        }
        let cleanup = roots.filter(|_| cycle.is_none()).map(|roots| (roots, a.copy(HP), a.copy(HP)));
        let mut known_capture = false;
        if let (Some(plan), Some((cycle, first, captured, _, _)), Some(limit)) = (&snapshot, &cycle, bound) {
            a.check_cyclic_range(*first, limit, scope.vars[&plan.table], cycle.period);
            if let Some(pick) = counter_bound(scope, counter, plan.condition) {
                let skip = a.label();
                a.dup(pick, 32);
                a.dup(*first, 32);
                a.op(SUB);
                a.dup(limit, 32);
                a.dup(*first, 32);
                a.op(SUB);
                a.op(GT);
                a.branch_top(skip);
                a.set(*captured, pick);
                a.mark(skip);
                known_capture = true;
            }
        }
        if let Some(plan) = &snapshot && cycle.is_none() { a.detach(inner.vars[&plan.table], false); }
        a.push(&[0; 8]);
        a.dup(word, 4);
        a.push(&32u32.to_be_bytes());
        a.dup(start, 4);
        a.dup(total, 4);
        a.dup(start, 4);
        a.push(&32u32.to_be_bytes());
        let ranges = a.take();
        if counted.is_none() { a.jump(work); }
        a.mark(head);
        if let Some((limit, sync)) = counted {
            a.pair(ranges + 8, 8, DUP);
            a.op(DUP);
            a.push_word(1);
            a.op(ADD);
            a.pair(ranges + 8, 8, DUP);
            a.op(SWAP);
            a.dup(limit, 32);
            a.op(EQ);
            a.branch_top(sync);
        } else {
            self.stack(scope, condition, 1, 0)?;
            a.branch_top(cycle.as_ref().map_or(end, |entry| entry.4));
            self.statement(&mut inner, step)?;
            self.stack(scope, chunk.prefix, 32, 0)?;
            a.pair(ranges + 8, 8, DUP);
            a.op(SWAP);
            a.pop_top(32);
        }
        a.pair(ranges + 16, 8, DUP);
        a.op(SHA3);
        a.dup(ranges, 8);
        a.op(SWAP);
        a.pop_top(32);
        a.mark(work);
        if let (Some(plan), Some((cycle, _, captured, selected, _))) = (&snapshot, &cycle) {
            let index = scope.vars[&counter];
            if bound.is_none() {
                a.dup(index, 32);
                a.push_word(cycle.period - 1);
                a.op(AND);
                a.load_word(scope.vars[&plan.table]);
                a.op(LT);
                a.require_top();
            }
            for (guard, dst, invert) in [(plan.condition, *captured, false), (cycle.selected, *selected, cycle.skip)] {
                if known_capture && dst == *captured { continue; }
                let skip = a.label();
                self.stack(scope, guard, 1, 0)?;
                if !invert {
                    let take = a.label();
                    a.branch_top(take);
                    a.jump(skip);
                    a.mark(take);
                } else {
                    a.branch_top(skip);
                }
                a.set(dst, index);
                a.mark(skip);
            }
        } else if let Some(plan) = &snapshot {
            ensure!(self.replace_child(&inner, &[], plan.target, plan.value, Some(plan.table))?,
                "expected private record table");
            let save = a.label();
            let skip = a.label();
            self.stack(&inner, plan.condition, 1, 0)?;
            a.branch_top(save);
            a.jump(skip);
            a.mark(save);
            let saved = inner.vars[&plan.saved];
            a.set(saved, inner.vars[&plan.table]);
            a.detach(saved, false);
            a.mark(skip);
            self.block(&inner, &rest[2..].to_vec())?;
        } else {
            self.block(&inner, &tail)?;
        }
        a.mark(next);
        if let Some((roots, base, progress)) = cleanup {
            self.compact_roots(roots, base, progress, true, None, None)?;
        }
        a.jump(head);
        if let Some((limit, sync)) = counted {
            a.mark(sync);
            a.set(scope.vars[&counter], limit);
        }
        if let (Some(plan), Some((cycle, first, captured, selected, finish))) = (&snapshot, cycle) {
            a.mark(finish);
            self.finish_cyclic_writes(&inner, counter, plan, &cycle, first, captured, selected)?;
        }
        a.mark(end);
        a.release(mark, &[]);
        Ok(true)
    }

    fn wire_fold(&self, scope: &Scope, body: &Block) -> Result<bool> {
        if scope.record_views.is_empty() { return Ok(false); }
        let [Stmt::If { condition, then_body, else_branch: None }, stmts @ ..,
            Stmt::Assign { target, value }] = body.as_slice() else { return Ok(false) };
        let Some(counter) = analysis::local(target) else { return Ok(false) };
        let Expr::Binary { op: Token::Plus, left, right, .. } = &value.value else { return Ok(false) };
        if value.ty != Ty::Uint || analysis::local(left) != Some(counter) || literal_word(right) != Some(1)
            || !matches!(then_body.as_slice(), [Stmt::Break]) { return Ok(false); }
        let Expr::Binary { op: Token::EqEq, left, right, .. } = &condition.value else { return Ok(false) };
        let Some((table, column, fold)) = WordFold::parse(stmts, counter) else { return Ok(false) };
        if !scope.record_views.contains_key(&table) || analysis::local(left) != Some(counter)
            || !mutation::scalar(right) || analysis::references(right, counter)
            || matches!(fold, WordFold::SumTail { accumulator, .. } if analysis::references(right, accumulator))
        { return Ok(false); }
        let a = &self.a;
        let mark = a.checkpoint();
        let i = scope.vars[&counter];
        let ptr = scope.vars[&table];
        let stop = self.read_operand(scope, right)?;
        let done = a.label();
        a.dup(i, 32);
        a.dup(stop, 32);
        a.op(EQ);
        a.branch_top(done);
        let count = a.length(ptr);
        let base = a.add(ptr, 32 * (column as u32 + 1));
        match fold {
            WordFold::AddIndex => a.add_rounds(ptr, count, base, i, stop),
            WordFold::SumTail { accumulator, pop } => {
                let sum = scope.vars[&accumulator];
                let steps = a.bin(stop, SUB, i);
                let upper = if pop { count } else {
                    a.dup(i, 32);
                    a.dup(count, 32);
                    a.op(LT);
                    a.require_top();
                    a.bin(count, SUB, i)
                };
                a.dup(steps, 32);
                a.dup(upper, 32);
                a.push_word(1);
                a.op(ADD);
                a.op(LT);
                a.require_top();
                let left = a.bin(upper, SUB, steps);
                if pop { a.write(ptr, left, 32); }
                a.sum_record_tail(ptr, left, steps, base, sum)?;
                a.set(i, stop);
            }
        }
        a.mark(done);
        a.release(mark, &[]);
        Ok(true)
    }

    pub(super) fn emit_loop(&self, scope: &Scope, body: &Block) -> Result<()> {
        if self.wire_fold(scope, body)? { return Ok(()); }
        if self.scalar_updates(scope, body)? || self.rolling_loop(scope, body)? { return Ok(()); }
        let a = &self.a;
        let region = Region::analyze(scope,body);
        let base = (region.allocates && !region.always_pinned).then(|| a.copy(HP));
        let roots = self.movable_roots(&region);
        let private = roots.and_then(|_| private_table(scope, body));
        if let Some(id) = private { a.detach(scope.vars[&id], false); }
        let movable = base.and_then(|start| roots
            .map(|roots| (roots, start, if private.is_some() { a.copy(HP) } else { a.num(0) })));
        let period = roots.filter(|_| private.is_none()).and_then(|r| self.collection_period(r));
        let snapshot = movable.and_then(|(roots, start, _)| {
            if private.is_some() { return None; }
            roots.iter().find_map(|(&reg, ty)| {
                if !self.nested_buffers(ty) { return None; }
                let whole = |v: &Value, write: bool| write && analysis::local(v)
                    .is_some_and(|id| scope.vars.get(&id) == Some(&reg));
                analysis::any_value(body, &whole).then(|| (reg, a.copy(start), a.num(0)))
            })
        });
        let reset = base.filter(|_| region.roots.is_empty()).map(|start| (start,a.pop_bias(start)));
        let head = a.label();
        let next = a.label();
        let end = a.label();
        let mut inner = scope.clone();
        inner.jumps = Some((if base.is_some() { next } else { head },end));
        for id in invariants::guarded_scalars(body, scope) {
            inner.lazy_scalars.insert(id, (a.zeroed_reg(), a.reg()));
        }
        let exit_test = match body.as_slice() {
            [Stmt::If { condition, then_body, else_branch: None }, ..]
                if snapshot.is_some() && matches!(then_body.as_slice(), [Stmt::Break])
                    && mutation::scalar(condition) => Some(condition),
            _ => None,
        };
        if let Some(condition) = exit_test {
            self.stack(scope, condition, 1, 0)?;
            a.branch_top(end);
        }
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
        } else if exit_test.is_some() {
            self.block(&inner, &body[1..].to_vec())?;
        } else {
            self.block(&inner,body)?;
        }
        a.mark(next);
        if let Some(condition) = exit_test {
            self.stack(scope, condition, 1, 0)?;
            a.branch_top(end);
        }
        if let Some((start,bias)) = reset {
            a.rewind_loop(start,bias);
        } else if let Some((roots, start, rounds)) = movable {
            self.compact_roots(roots, start, rounds, private.is_some(), period, snapshot)?;
        } else if let Some(start) = base {
            region.reclaim(a,start);
        }
        a.jump(head);
        a.mark(end);
        if region.exit_allocates && let Some((start,bias)) = reset { a.rewind_loop(start,bias); }
        Ok(())
    }
}
