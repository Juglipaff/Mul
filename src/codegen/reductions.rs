use super::*;

fn simple(value: &Value) -> bool {
    mutation::scalar(value) && expressions::stackable(value)
}

fn reduction<'a>(steps: &'a [Stmt], condition: &Value) -> Option<(Local, Local, u8, &'a Value)> {
    let [Stmt::Assign { target, value }, Stmt::Assign { target: cursor, value: next }] = steps
        else { return None };
    let acc = analysis::local(target)?;
    let index = analysis::local(cursor)?;
    if acc == index || !matches!(target.ty, Ty::Uint | Ty::Sint) || target.ty != cursor.ty
        || analysis::references(condition, acc) || analysis::references(next, acc) || !simple(next) {
        return None;
    }
    let Expr::Binary { op, left, right, .. } = &value.value else { return None };
    if analysis::local(left) != Some(acc) || analysis::local(right) != Some(index) {
        return None;
    }
    let opcode = match op {
        Token::Plus => ADD,
        Token::Star => MUL,
        Token::BitAnd => AND,
        Token::BitOr => OR,
        Token::BitXor => XOR,
        _ => return None,
    };
    Some((acc, index, opcode, next))
}

fn simultaneous<'a>(scope: &Scope, steps: &'a [Stmt]) -> Option<Vec<(Reg, &'a Value)>> {
    let (saved, steps) = match steps {
        [Stmt::Decl { binding, value }, rest @ ..] if simple(value) => (Some((*binding, value)), rest),
        _ => (None, steps),
    };
    if !(2..=16).contains(&steps.len()) { return None; }
    let mut writes = Vec::new();
    let mut group = Vec::new();
    let mut used = false;
    for step in steps {
        let Stmt::Assign { target, value } = step else { return None };
        let id = analysis::local(target)?;
        if writes.contains(&id) || !simple(value) { return None; }
        let rhs = if let Some((temp, original)) = saved && analysis::local(value) == Some(temp) {
            if used { return None; }
            used = true;
            original
        } else {
            if saved.is_some_and(|(temp, _)| analysis::references(value, temp))
                || writes.iter().any(|&prior| analysis::references(value, prior)) {
                return None;
            }
            value
        };
        writes.push(id);
        group.push((*scope.vars.get(&id)?, rhs));
    }
    if saved.is_some() && !used { return None; }
    group.sort_unstable_by_key(|&(reg, _)| reg);
    group.windows(2).all(|pair| pair[0].0 + 32 == pair[1].0).then_some(group)
}

fn literal(value: &Value, n: u8) -> bool {
    matches!(&value.value, Expr::Constant(data) if data.len() == 32
        && data[..31] == [0;31] && data[31] == n)
}

fn zero_guard(scope: &Scope, condition: &Value) -> Option<Reg> {
    let (left, right) = match &condition.value {
        Expr::Binary { op: Token::EqEq | Token::Le, left, right, .. } => (left, right),
        Expr::Unary { op: Token::Not, operand } => match &operand.value {
            Expr::Binary { op: Token::Gt, left, right, .. } => (left, right),
            _ => return None,
        },
        _ => return None,
    };
    if left.ty != Ty::Uint || !literal(right, 0) { return None; }
    Some(scope.vars[&analysis::local(left)?])
}

fn sum_powers(scope: &Scope, index: Reg, group: &[(Reg, &Value)]) -> Option<Vec<(Reg, u32)>> {
    if group.len() < 3 || group.len() > 5 { return None; }
    let local = |v: &Value| analysis::local(v).and_then(|id| scope.vars.get(&id).copied());
    let mut sums = Vec::new();
    for &(reg, value) in group {
        if value.ty != Ty::Uint { return None; }
        let Expr::Binary { op, left, right, .. } = &value.value else { return None };
        if local(left) != Some(reg) { return None; }
        if reg == index {
            if *op != Token::Minus || !literal(right,1) { return None; }
        } else if *op != Token::Plus {
            return None;
        } else if local(right) == Some(index) {
            sums.push((reg,1));
        } else if let Expr::Binary { op: Token::Star, left, right, .. } = &right.value
            && local(left) == Some(index) && local(right) == Some(index)
        {
            sums.push((reg,2));
        } else {
            return None;
        }
    }
    (sums.len()+1 == group.len()).then_some(sums)
}

impl Asm {
    pub(super) fn rolling_digest(&self, count: Reg, width: Reg, pool: u32, digest: Reg, scratch: u32) {
        let cursor = pool - 32;
        debug_assert_eq!(cursor, digest + 32);
        let range = scratch + 96;
        let next = self.label();
        let hash = self.label();
        self.push_word(1);
        self.pair(cursor, 32, SWAP);
        for prefix in [32, 64] {
            self.dup(width, 32);
            self.push_word(prefix);
            self.op(ADD);
        }
        self.push(&digest.to_be_bytes());
        self.dup(scratch + 64, 4);
        self.push(&cursor.to_be_bytes());
        self.dup(scratch + 32, 4);
        let batch = self.label();
        let tail = self.label();
        self.dup(count, 32);
        self.push_word(4);
        self.op(LT);
        self.branch_top(hash);
        self.mark(batch);
        for i in 0..4 {
            if i != 0 { self.pair(range, 8, DUP); }
            self.op(SHA3);
            self.dup(cursor, 32);
            self.push_word(1);
            self.op(ADD);
            self.pair(digest, 64, SWAP);
        }
        self.pair(range + 8, 256, POP);
        self.dup(cursor, 32);
        self.push_word(3);
        self.op(ADD);
        self.dup(count, 32);
        self.op(GT);
        self.branch_top(tail);
        self.pair(range, 8, DUP);
        self.jump(batch);
        self.mark(tail);
        self.dup(cursor, 32);
        self.dup(count, 32);
        self.op(GT);
        let done = self.label();
        self.branch_top(done);
        self.mark(next);
        self.pair(range, 8, DUP);
        self.mark(hash);
        self.op(SHA3);
        self.dup(cursor, 32);
        self.push_word(1);
        self.op(ADD);
        self.pair(digest, 64, SWAP);
        self.pair(range + 8, 32, POP);
        self.dup(count, 32);
        self.op(LT);
        self.branch_top(next);
        self.mark(done);
        self.pair(scratch, 104, POP);
    }
}

impl Generator<'_> {
    fn grouped_value(&self, scope: &Scope, value: &Value, depth: u32) -> Result<()> {
        if let Expr::Binary { op: op @ (Token::Plus | Token::Minus | Token::Star), left, right, .. } = &value.value
            && matches!(value.ty, Ty::Uint | Ty::Sint)
            && let (Some(x), Some(y)) = (analysis::local(left), analysis::local(right))
            && scope.vars[&x]+32 == scope.vars[&y]
        {
            self.a.pair(scope.vars[&x], 64, DUP);
            self.a.op(opcode::binary(op, &value.ty)?);
            return Ok(());
        }
        self.stack(scope, value, 32, depth)
    }

    fn finite_sums(&self, index: Reg, sums: &[(Reg,u32)], done: Label) {
        let a = &self.a;
        let fallback = a.label();
        a.dup(index, 32);
        a.push_word(0);
        a.op(EQ);
        a.branch_top(done);
        a.dup(index, 32);
        a.push_word(80);
        a.op(SHR);
        a.push_word(0);
        a.op(GT);
        a.branch_top(fallback);
        for &(reg, power) in sums {
            a.dup(reg, 32);
            a.dup(index, 32);
            a.dup(index, 32);
            a.push_word(1);
            a.op(ADD);
            a.op(MUL);
            if power == 2 {
                a.dup(index, 32);
                a.push_word(2);
                a.op(MUL);
                a.push_word(1);
                a.op(ADD);
                a.op(MUL);
            }
            a.push_word(if power == 1 { 2 } else { 6 });
            a.op(DIV);
            a.op(ADD);
            a.store(reg);
        }
        a.push_word(0);
        a.store(index);
        a.jump(done);
        a.mark(fallback);
    }

    pub(super) fn scalar_updates(&self, scope: &Scope, body: &Block) -> Result<bool> {
        let [Stmt::If { condition, then_body, else_branch: None }, steps @ ..] = body.as_slice()
            else { return Ok(false) };
        if !matches!(then_body.as_slice(), [Stmt::Break]) || !simple(condition) {
            return Ok(false);
        }
        let a = &self.a;
        let head = a.label();
        let done = a.label();
        let guard = zero_guard(scope, condition);
        if let Some((acc, index, op, next)) = reduction(steps, condition) {
            if let Some(counter) = guard {
                self.stack(scope, condition, 1, 0)?;
                a.branch_top(done);
                a.dup(scope.vars[&acc], 32);
                a.mark(head);
                self.stack(scope, next, 32, 32)?;
                a.pair(scope.vars[&index], 32, SWAP);
                a.op(op);
                a.dup(counter, 32);
                a.push_word(0);
                a.op(GT);
                a.branch_top(head);
                a.store(scope.vars[&acc]);
                a.mark(done);
                return Ok(true);
            }
            a.dup(scope.vars[&acc], 32);
            a.mark(head);
            self.stack(scope, condition, 1, 32)?;
            a.branch_top(done);
            self.stack(scope, next, 32, 32)?;
            a.pair(scope.vars[&index], 32, SWAP);
            a.op(op);
            a.jump(head);
            a.mark(done);
            a.store(scope.vars[&acc]);
        } else if let Some(group) = simultaneous(scope, steps) {
            if let Some(counter) = guard && let Some(sums) = sum_powers(scope, counter, &group) {
                self.finite_sums(counter, &sums, done);
            }
            if guard.is_none() { a.mark(head); }
            self.stack(scope, condition, 1, 0)?;
            a.branch_top(done);
            if guard.is_some() { a.mark(head); }
            for (i, &(_, rhs)) in group.iter().enumerate() {
                self.grouped_value(scope, rhs, i as u32 * 32)?;
            }
            let bytes = group.len() as u32 * 32;
            a.pair(group[0].0, bytes, SWAP);
            a.pop_top(bytes);
            if let Some(counter) = guard {
                a.dup(counter, 32);
                a.push_word(0);
                a.op(GT);
                a.branch_top(head);
            } else {
                a.jump(head);
            }
            a.mark(done);
        } else {
            return Ok(false);
        }
        Ok(true)
    }
}

#[derive(Clone, Copy)]
enum Storage {
    Scalar,
    Bytes(u32),
    Rows { count: u32, width: u32 },
}

impl Storage {
    fn size(self) -> u32 {
        match self {
            Storage::Scalar => 32,
            Storage::Bytes(n) => n,
            Storage::Rows { count, width } => 4 + count * (4 + width),
        }
    }
}

#[derive(Default)]
struct ByteFrame {
    scope: Scope,
    layout: HashMap<Local, Storage>,
    has_hash: bool,
}

impl ByteFrame {
    fn scalar(&self, value: &Value) -> Option<Value> {
        let mut v = value.clone();
        self.fold_lengths(&mut v)?;
        expressions::stackable(&v).then_some(v)
    }

    fn fold_lengths(&self, v: &mut Value) -> Option<()> {
        match &v.value {
            Expr::Call { target: Target::Builtin(Builtin::Len), args, .. } => {
                let len = match *self.layout.get(&analysis::local(&args[0])?)? {
                    Storage::Rows { count, .. } => count,
                    Storage::Bytes(n) => n,
                    _ => return None,
                };
                let mut word = vec![0; 32];
                word[28..].copy_from_slice(&len.to_be_bytes());
                v.value = Expr::Constant(word);
            }
            Expr::Local(id) if !matches!(self.layout.get(id), Some(Storage::Scalar)) => return None,
            Expr::Index { .. } | Expr::Field { .. } => return None,
            _ => {
                let mut ok = Some(());
                analysis::children(v, |part| ok = ok.and_then(|_| self.fold_lengths(part)));
                ok?;
            }
        }
        Some(())
    }

    fn width(&self, value: &Value) -> Option<u32> {
        let width = match &value.value {
            Expr::Constant(bytes) => u32::try_from(bytes.len()).ok()?,
            Expr::Cast { value, .. } => values::width(&value.ty)?,
            Expr::Local(id) => match self.layout.get(id)? {
                Storage::Bytes(n) => *n,
                _ => return None,
            },
            Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } =>
                self.width(&args[0])?.checked_add(self.width(&args[1])?)?,
            Expr::Call { target: Target::Builtin(Builtin::Keccak), .. } => 32,
            _ => return None,
        };
        (width <= 4096).then_some(width)
    }

    fn layout(&self, value: &Value) -> Option<Storage> {
        if values::width(&value.ty).is_some() { return Some(Storage::Scalar); }
        if value.ty == Ty::Bytes { return Some(Storage::Bytes(self.width(value)?)); }
        if !analysis::byte_array(&value.ty) { return None; }
        match &value.value {
            Expr::Local(id) => self.layout.get(id).copied(),
            Expr::Array(rows) => {
                let width = self.width(rows.first()?)?;
                let count = u32::try_from(rows.len()).ok()?;
                if count > 1024 || rows.iter().any(|v| self.width(v) != Some(width)) { return None; }
                Some(Storage::Rows { count, width })
            }
            _ => None,
        }
    }

    fn bytes(&self, g: &Generator<'_>, value: &Value) -> Option<()> {
        let a = &g.a;
        match &value.value {
            Expr::Constant(data) => if !data.is_empty() { a.push(data); },
            Expr::Cast { value, .. } => {
                g.stack(&self.scope, &self.scalar(value)?, values::width(&value.ty)?, 0).ok()?;
            }
            Expr::Local(id) => {
                let n = self.layout.get(id)?.size();
                if n != 0 { a.pair(self.scope.vars[id], n, DUP); }
            }
            Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } => {
                for part in args { self.bytes(g, part)?; }
            }
            _ => return None,
        }
        Some(())
    }

    fn store(&mut self, g: &Generator<'_>, id: Local, value: &Value) -> Option<()> {
        let a = &g.a;
        let dst = *self.scope.vars.get(&id)?;
        let layout = self.layout[&id];
        let size = layout.size();
        let mut pop = size;
        match layout {
            Storage::Scalar => g.stack(&self.scope, &self.scalar(value)?, 32, 0).ok()?,
            Storage::Rows { count, width } => match &value.value {
                Expr::Array(rows) => {
                    a.push(&count.to_le_bytes());
                    for row in rows {
                        a.push(&width.to_le_bytes());
                        self.bytes(g, row)?;
                    }
                }
                Expr::Local(other) if matches!(self.layout[other], Storage::Rows { count: n, width: w }
                    if n == count && w == width) => a.pair(self.scope.vars[other], size, DUP),
                _ => return None,
            },
            Storage::Bytes(n) => {
                if self.width(value)? != n { return None; }
                if let Expr::Call { target: Target::Builtin(Builtin::Keccak), args, .. } = &value.value {
                    let len = self.width(&args[0])?;
                    self.bytes(g, &args[0])?;
                    a.dup(HP, 4);
                    a.push(&len.to_be_bytes());
                    a.op(SHA3);
                    self.has_hash = true;
                    pop += len;
                } else {
                    self.bytes(g, value)?;
                }
            }
        }
        if size > 0 {
            a.pair(dst, size, SWAP);
            a.pop_top(pop);
        }
        Some(())
    }

    fn write(&self, g: &Generator<'_>, base: &Value, index: &Value, rhs: &Value) -> Option<()> {
        let id = analysis::local(base)?;
        let Storage::Rows { count, width } = self.layout[&id] else { return None };
        if self.width(rhs)? != width || width == 0 { return None; }
        let a = &g.a;
        let index = self.scalar(index)?;
        g.stack(&self.scope, &index, 32, 0).ok()?;
        let bounded = matches!(&index.value, Expr::Binary { op: Token::Percent, right, .. }
            if index.ty == Ty::Uint && literal_word(right).is_some_and(|n| n > 0 && n <= count));
        if !bounded {
            a.store(SCRATCH);
            a.dup(SCRATCH, 32);
            a.push_word(count);
            a.op(LT);
            a.require_top();
            a.dup(SCRATCH, 32);
        }
        a.push_word(width + 4);
        a.op(MUL);
        a.push_word(self.scope.vars[&id] + 8);
        a.op(ADD);
        a.store(SCRATCH);
        let source = analysis::local(rhs)?;
        a.pair(self.scope.vars[&source], width, DUP);
        a.dup(SCRATCH, 4);
        a.push(&width.to_be_bytes());
        a.op(SWAP);
        a.pop_top(width);
        Some(())
    }

    fn statements(&mut self, g: &Generator<'_>, body: &[Stmt]) -> Option<()> {
        let a = &g.a;
        for stmt in body {
            match stmt {
                Stmt::Decl { binding, value } => {
                    let layout = self.layout(value)?;
                    let size = layout.size();
                    if size > 16384 || a.top() + size > 65536 { return None; }
                    let addr = a.reg_group(size.div_ceil(32));
                    self.layout.insert(*binding, layout);
                    self.scope.vars.insert(*binding, addr);
                    self.store(g, *binding, value)?;
                }
                Stmt::Assign { target, value } => match &target.value {
                    Expr::Local(id) => self.store(g, *id, value)?,
                    Expr::Index { base, index, .. } => self.write(g, base, index, value)?,
                    _ => return None,
                },
                Stmt::If { condition, then_body, else_branch: None } => {
                    let yes = a.label();
                    let skip = a.label();
                    g.stack(&self.scope, &self.scalar(condition)?, 1, 0).ok()?;
                    a.branch_top(yes);
                    a.jump(skip);
                    a.mark(yes);
                    self.statements(g, then_body)?;
                    a.mark(skip);
                }
                _ => return None,
            }
        }
        Some(())
    }

    fn result(&self, a: &Asm, result: &Value) -> Option<u32> {
        let (fields, record) = match &result.value {
            Expr::Call { target: Target::Constructor, args, .. } => (args.as_slice(), true),
            _ => (std::slice::from_ref(result), false),
        };
        let mut size = 0u32;
        for field in fields {
            let layout = self.layout.get(&analysis::local(field)?)?;
            let len = match layout {
                Storage::Bytes(n) => n + 4,
                Storage::Rows { .. } => layout.size(),
                _ => return None,
            };
            size = size.checked_add(len)?;
        }
        if record { a.push(&size.to_le_bytes()); }
        for field in fields {
            let id = analysis::local(field)?;
            let layout = self.layout[&id];
            if let Storage::Bytes(n) = layout { a.push(&n.to_le_bytes()); }
            if layout.size() > 0 { a.pair(self.scope.vars[&id], layout.size(), DUP); }
        }
        size.checked_add(if record { 4 } else { 0 })
    }
}

impl Generator<'_> {
    pub(in crate::codegen) fn fixed_byte_loop(&mut self, body: &[Stmt]) -> bool {
        let [init @ .., Stmt::While(steps), Stmt::Halt(Some(result))] = body else { return false };
        let [Stmt::If { condition, then_body, else_branch: None }, rest @ ..] = steps.as_slice()
            else { return false };
        if !matches!(then_body.as_slice(), [Stmt::Break])
            || !analysis::any_value(rest, &|v, _| matches!(v.value,
                Expr::Call { target: Target::Builtin(Builtin::Keccak), .. })) { return false; }
        let emit = || -> Option<()> {
            let mut frame = ByteFrame::default();
            let a = &self.a;
            a.reserve_prefix(64);
            frame.statements(self, init)?;
            let head = a.label();
            let end = a.label();
            a.mark(head);
            self.stack(&frame.scope, &frame.scalar(condition)?, 1, 0).ok()?;
            a.branch_top(end);
            frame.statements(self, rest)?;
            if !frame.has_hash { return None; }
            a.jump(head);
            a.mark(end);
            let len = frame.result(a, result)?;
            a.dup(HP, 4);
            a.push(&len.to_be_bytes());
            a.op(RETURN);
            Some(())
        };
        if emit().is_some() { return true; }
        self.a = Asm::default();
        false
    }
}
