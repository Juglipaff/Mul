use super::*;
use std::borrow::Cow;

fn inline_index(rest: &[Stmt]) -> Cow<'_, [Stmt]> {
    let [Stmt::Decl { binding, value }, tail @ ..] = rest else { return Cow::Borrowed(rest) };
    if !independent(value) || !matches!(tail, [_] | [Stmt::Assign { .. }, _])
        || analysis::any_value(tail, &|v, write| write && analysis::root(v) == Some(*binding))
    {
        return Cow::Borrowed(rest);
    }
    let mut normalized = tail.to_vec();
    for stmt in &mut normalized {
        analysis::values_mut(stmt, &mut |v|
            inline::substitute(v, &[*binding], std::slice::from_ref(value)));
    }
    Cow::Owned(normalized)
}

impl Projection<'_> {
    fn stable(&self) -> bool {
        independent(self.index) && self.group.is_none_or(|g| literal(g).is_some())
    }

    fn same_row(&self, other: &Self) -> bool {
        self.stable() && other.stable() && dce::same_scalar(self.index, other.index)
            && self.group.and_then(literal) == other.group.and_then(literal)
    }
}

enum RowAction {
    Add { amount: u32, bits: u32 },
    Sum(Vec<usize>),
}

struct RowExit<'a> {
    read: Projection<'a>,
    action: RowAction,
    op: u8,
}

impl<'a> RowExit<'a> {
    fn parse(layout: Layout, id: Local, fields: &[Slot], slots: &[Slot], body: &'a [Stmt]) -> Option<Self> {
        if let [Stmt::Assign { target, value }, exit] = body {
            let RecordUse::Exit(op) = record_use(std::slice::from_ref(exit), id, slots)? else { return None };
            let Expr::Binary { op: Token::Plus, left, right, .. } = &value.value else { return None };
            let write = Projection::parse(layout, id, target)?;
            let read = Projection::parse(layout, id, left)?;
            if write.field != read.field || !write.same_row(&read) { return None; }
            let bits = match fields[read.field] {
                Slot::Uint(bits) | Slot::Int(bits) => bits,
                _ => return None,
            };
            let action = RowAction::Add { amount: literal(right)?, bits };
            return Some(Self { read, action, op });
        }
        let (mut value, op) = match body {
            [Stmt::Halt(Some(v))] => (v, RETURN),
            [Stmt::Revert(Some(v))] => (v, REVERT),
            _ => return None,
        };
        if value.ty != Ty::Uint { return None; }
        let mut terms = Vec::new();
        while let Expr::Binary { op: Token::Plus, left, right, .. } = &value.value {
            terms.push(right.as_ref());
            value = left;
        }
        if terms.is_empty() || terms.len() >= 32 { return None; }
        let read = Projection::parse(layout, id, length_of(value).unwrap_or(value))?;
        let mut columns = vec![read.field];
        for term in terms {
            let next = Projection::parse(layout, id, length_of(term).unwrap_or(term))?;
            if !read.same_row(&next) { return None; }
            columns.push(next.field);
        }
        Some(Self { read, action: RowAction::Sum(columns), op })
    }

    fn emit(&self, a: &Asm, row: Reg, fields: &[Slot]) {
        match &self.action {
            RowAction::Add { amount, bits } => {
                a.dup(row, 32);
                a.push_word(self.read.field as u32 * 32);
                a.op(ADD);
                a.pair(SCRATCH, 32, SWAP);
                a.load_word(SCRATCH);
                a.push_word(*amount);
                a.op(ADD);
                if *bits != 256 {
                    a.pair(FRAME, 32, SWAP);
                    a.require_bits(FRAME, *bits);
                    a.dup(FRAME, 32);
                }
                a.dup(SCRATCH, 4);
                a.push(&32u32.to_be_bytes());
                a.op(SWAP);
            }
            RowAction::Sum(columns) => {
                for (n, &column) in columns.iter().enumerate() {
                    a.dup(row, 32);
                    a.push_word(column as u32 * 32);
                    a.op(ADD);
                    a.pair(SCRATCH, 32, SWAP);
                    if fields[column].dynamic() {
                        a.load_word(SCRATCH);
                        a.dup(row, 32);
                        a.op(ADD);
                        a.pair(SCRATCH, 32, SWAP);
                    }
                    a.load_word(SCRATCH);
                    if n != 0 {
                        a.dup(FRAME, 32);
                        a.op(ADD);
                    }
                    a.pair(FRAME, 32, SWAP);
                }
                a.pair(FRAME, 32, self.op);
            }
        }
    }
}

impl Generator<'_> {
    fn checked_input(&self, args: &[Value], error: Option<&[u8]>) -> Result<Reg> {
        let a = &self.a;
        let failure = if let Some(data) = error {
            let len = u32::try_from(data.len())?;
            let size = len.checked_add(4).context("error too large")?;
            let start = a.copy(HP);
            a.push_parts(&len.to_le_bytes(), data);
            a.bump(size);
            Some((start, size))
        } else { None };
        self.send_raw(&Scope::default(), args, 32, None)?;
        if let Some((start, size)) = failure {
            let success = a.label();
            a.branch_top(success);
            a.dup(start, 4);
            a.push(&size.to_be_bytes());
            a.op(REVERT);
            a.mark(success);
        } else {
            a.require_top();
        }
        a.pair(SCRATCH, 4, SWAP);
        Ok(self.save_reply(4))
    }

    fn checked_row(&self, input: Reg, layout: Layout, fields: &[Slot], exit: &RowExit<'_>) -> Result<()> {
        let a = &self.a;
        let scope = Scope::default();
        let table = a.validate_table(layout, input, fields, RecordOutput::Ignore, None);
        let (base, count) = if let Some(group) = exit.read.group {
            let start = self.indexed_row(&scope, table.base, table.count, group)?;
            (a.add(start, 32), a.length(start))
        } else { (table.base, table.count) };
        let row = self.indexed_row(&scope, base, count, exit.read.index)?;
        if matches!(exit.action, RowAction::Add { .. }) {
            let (ptr, size) = a.framed_range(input, table.length, false);
            exit.emit(a, row, fields);
            a.dup(ptr, 4);
            a.dup(size, 4);
            a.op(exit.op);
        } else {
            exit.emit(a, row, fields);
        }
        Ok(())
    }

    pub(super) fn literal_reply(&self, body: &[Stmt]) -> Result<bool> {
        let [Stmt::TupleDecl { bindings, value }, check, mut_tail @ ..] = body else { return Ok(false) };
        let [ok, raw] = bindings.as_slice() else { return Ok(false) };
        let Some(error) = external::failure_payload(check, *ok) else { return Ok(false) };
        let Expr::Call { target: Target::Builtin(crate::ir::Builtin::Call), args, .. } = &value.value
            else { return Ok(false) };
        let (Expr::Constant(to), Expr::Constant(amount), Expr::Constant(data)) =
            (&args[0].value, &args[1].value, &args[2].value) else { return Ok(false) };
        let known = external::is_identity(to) && amount.iter().all(|&b| b == 0);
        let mut source = *raw;
        let mut tail = mut_tail;
        while let Some(alias) = analysis::alias(tail.first(), source) {
            source = alias;
            tail = &tail[1..];
        }
        let a = &self.a;
        if known && let [last] = tail {
            let op = match last {
                Stmt::Halt(Some(v)) if analysis::local(v) == Some(source) => RETURN,
                Stmt::Revert(Some(v)) if analysis::local(v) == Some(source) => REVERT,
                _ => return Ok(false),
            };
            let frame = self.call_identity(0, to, amount, error, data)?;
            a.pair(frame, u32::try_from(data.len())?.checked_add(4).context("reply too large")?, op);
            return Ok(true);
        }
        let [Stmt::Decl { binding, value: decode }, rest @ ..] = tail else { return Ok(false) };
        let Expr::Call { target: Target::Decode { slots, selector: None }, args: input, .. } = &decode.value
            else { return Ok(false) };
        if analysis::local(&input[0]) != Some(source) { return Ok(false); }
        let Some((layout, fields)) = Layout::recognize(slots) else { return Ok(false) };
        let rest = inline_index(rest);
        let action = IdentityUse::parse(layout, fields, slots, *binding, source, &rest);
        let row = RowExit::parse(layout, *binding, fields, slots, &rest);
        if action.is_none() && row.is_none() { return Ok(false); }
        if known {
            let Some(decoded) = abi_fold::read_aggregate(&slots[0], &decode.ty, data, self.fields)
                else { return Ok(false) };
            a.reserve_prefix(ARGS);
            let frame = self.call_identity(ARGS, to, amount, error, data)?;
            if let Some(exit) = row {
                let group = exit.read.group.and_then(literal).map(|n| n as usize);
                let Some((base, rows)) = known_rows(&decoded, data, group) else {
                    a.pair(0, 0, REVERT);
                    return Ok(true);
                };
                let table = frame + 4 + u32::try_from(base)?;
                self.literal_field(exit.read.index, table, u32::try_from(rows.len())?, 0)?;
                exit.emit(a, LINK, fields);
                if matches!(exit.action, RowAction::Add { .. }) {
                    a.pair(frame, u32::try_from(data.len())? + 4, exit.op);
                }
            } else if let Some(action) = action {
                self.identity_exit(&action, data, &decoded, frame)?;
            }
        } else if let Some(exit) = row {
            a.reserve_prefix(ARGS);
            let input = self.checked_input(args, error)?;
            self.checked_row(input, layout, fields, &exit)?;
        } else if matches!(action, Some(IdentityUse::Forward(_) | IdentityUse::Field(..) | IdentityUse::Sum(_))) {
            a.reserve_prefix(ARGS);
            let input = self.checked_input(args, error)?;
            let mut scope = Scope::default();
            scope.vars.insert(source, input);
            let used = self.wire_exit(&scope, source, *binding, slots, &rest, false)?;
            ensure!(used == rest.len() + 1, "incomplete checked reply");
        } else {
            return Ok(false);
        }
        Ok(true)
    }
}
