use super::*;

#[path = "reply.rs"]
mod reply;

#[derive(Clone, Copy)]
enum Layout<'a> {
    Dynamic,
    Fixed(u32),
    Groups { fixed: Option<u32>, element: &'a Slot },
    Pair,
}

impl<'a> Layout<'a> {
    fn array(slot: &'a Slot) -> Self {
        let Slot::Array(element, count) = slot else { unreachable!() };
        let fixed = count.map(|n| n as u32);
        if matches!(element.as_ref(), Slot::Array(..)) {
            Self::Groups { fixed, element }
        } else {
            fixed.map_or(Self::Dynamic, Self::Fixed)
        }
    }

    fn recognize(slots: &'a [Slot]) -> Option<(Self, &'a [Slot])> {
        match slots {
            [root @ Slot::Array(..)] => {
                let mut row = root;
                while let Slot::Array(elem, count) = row {
                    if let Some(n) = count && (*n == 0 || u32::try_from(*n).is_err()) {
                        return None;
                    }
                    row = elem;
                }
                Some((Self::array(root), record_fields(row)?))
            }
            [Slot::Tuple(parts)] => {
                let [Slot::Array(elem, None), Slot::Bytes | Slot::String] = parts.as_ref() else {
                    return None;
                };
                Some((Self::Pair, record_fields(elem)?))
            }
            _ => None,
        }
    }

    fn fixed(self) -> Option<u32> {
        match self {
            Self::Fixed(n) => Some(n),
            Self::Groups { fixed, .. } => fixed,
            _ => None,
        }
    }

    fn path(self, id: Local, mut base: &Value) -> Option<Vec<&Value>> {
        let mut path = Vec::new();
        let mut layout = self;
        while let Self::Groups { element, .. } = layout {
            let Expr::Index { base: parent, index, .. } = &base.value else { return None };
            path.push(index.as_ref());
            base = parent;
            layout = Self::array(element);
        }
        if matches!(layout, Self::Pair) {
            let Expr::Field { base: parent, index: 0 } = &base.value else { return None };
            base = parent;
        }
        path.reverse();
        (analysis::local(base) == Some(id)).then_some(path)
    }
}

struct Table {
    base: Reg,
    count: Reg,
    length: Reg,
}

struct Projection<'a> {
    groups: Vec<&'a Value>,
    index: &'a Value,
    field: usize,
}

impl<'a> Projection<'a> {
    fn parse(layout: Layout, id: Local, value: &'a Value) -> Option<Self> {
        let Expr::Field { base, index: field } = &value.value else { return None };
        let Expr::Index { base, index, .. } = &base.value else { return None };
        if analysis::uses(value, id) != 1 { return None; }
        Some(Self { groups: layout.path(id, base)?, index, field: *field })
    }

    fn literal_groups(&self) -> Option<Vec<u32>> {
        self.groups.iter().map(|v| literal(v)).collect()
    }
}

fn literal(v: &Value) -> Option<u32> {
    let Expr::Constant(data) = &v.value else { return None };
    if data.len() != 32 || data[..28] != [0; 28] { return None; }
    Some(u32::from_be_bytes(data[28..].try_into().ok()?))
}

fn length_of(v: &Value) -> Option<&Value> {
    let Expr::Call { target: Target::Builtin(crate::ir::Builtin::Len), args, .. } = &v.value
        else { return None };
    args.first()
}

struct Reduction {
    seed: u32,
    columns: Vec<usize>,
    groups: Vec<u32>,
}

impl Reduction {
    fn parse(layout: Layout, id: Local, rest: &[Stmt]) -> Option<Self> {
        let [Stmt::Decl { binding: a, value: x }, Stmt::Decl { binding: b, value: y },
            Stmt::While(body), Stmt::Halt(Some(result))] = rest else { return None };
        let (total, seed, i, start) = if analysis::local(result)? == *a {
            (a, x, b, y)
        } else {
            (b, y, a, x)
        };
        if seed.ty != Ty::Uint || start.ty != Ty::Uint
            || analysis::local(result)? != *total { return None; }
        let [Stmt::If { condition, then_body, else_branch: None },
            Stmt::Assign { target: first, value: x }, Stmt::Assign { target: second, value: y }]
            = body.as_slice() else { return None };
        let Expr::Binary { op, left, right, .. } = &condition.value
            else { return None };
        if analysis::local(left)? != *i || !matches!(then_body.as_slice(), [Stmt::Break]) {
            return None;
        }
        let (update, next, limit, step_op) = match (analysis::local(first)?, analysis::local(second)?) {
            (dst, counter) if dst == *total && counter == *i && literal(start) == Some(0)
                && matches!(op, Token::EqEq | Token::Ge) => (x, y, right.as_ref(), Token::Plus),
            (counter, dst) if dst == *total && counter == *i && literal(right) == Some(0)
                && matches!(op, Token::EqEq) => (y, x, start, Token::Minus),
            _ => return None,
        };
        let Expr::Binary { op, left: cursor, right: step, .. } = &next.value
            else { return None };
        if *op != step_op || analysis::local(cursor)? != *i || literal(step)? != 1 {
            return None;
        }
        let mut columns = Vec::new();
        let mut groups = None;
        let mut term = update;
        while let Expr::Binary { op: Token::Plus, left, right, .. } = &term.value {
            let projection = Projection::parse(layout, id, length_of(right).unwrap_or(right))?;
            let path = projection.literal_groups()?;
            if analysis::local(projection.index)? != *i
                || groups.as_ref().is_some_and(|previous| previous != &path) {
                return None;
            }
            groups = Some(path);
            columns.push(projection.field);
            term = left;
        }
        let groups = groups?;
        if analysis::local(term)? != *total || groups.iter().any(|n| n.checked_mul(32).is_none()) {
            return None;
        }
        if let Some(array) = length_of(limit) {
            let path = layout.path(id, array)?;
            if !path.iter().map(|v| literal(v)).eq(groups.iter().copied().map(Some)) { return None; }
        } else {
            let mut leaf = layout;
            while let Layout::Groups { element, .. } = leaf { leaf = Layout::array(element); }
            if literal(limit)? != leaf.fixed()? { return None; }
        }
        Some(Self { seed: literal(seed)?, columns, groups })
    }
}

#[derive(Clone, Copy)]
pub(super) enum RecordOutput<'a> {
    Ignore,
    Materialize(Reg),
    Increment { field: usize, amount: u32 },
    Sum { total: Reg, columns: &'a [usize], selected: Option<(Reg, Reg)> },
}

fn increment(layout: Layout, id: Local, fields: &[Slot], slots: &[Slot], rest: &[Stmt]) -> Option<(usize, u32, u8)> {
    let [Stmt::Decl { binding: i, value: init }, Stmt::While(body), exit] = rest else { return None };
    if init.ty != Ty::Uint || literal(init)? != 0 { return None; }
    let RecordUse::Exit(op) = record_use(std::slice::from_ref(exit), id, slots)? else { return None };
    let [Stmt::If { condition, then_body, else_branch: None },
        Stmt::Assign { target, value }, Stmt::Assign { target: counter, value: next }]
        = body.as_slice() else { return None };
    if !matches!(then_body.as_slice(), [Stmt::Break]) || analysis::local(counter)? != *i {
        return None;
    }
    let Expr::Binary { op: Token::EqEq | Token::Ge, left, right, .. } = &condition.value
        else { return None };
    if analysis::local(left)? != *i { return None; }
    let items = length_of(right)?;
    match layout {
        Layout::Dynamic if analysis::local(items)? == id => (),
        Layout::Pair if matches!(&items.value, Expr::Field { base, index: 0 } if analysis::local(base) == Some(id)) => (),
        _ => return None,
    }
    let Expr::Binary { op: Token::Plus, left, right, .. } = &next.value else { return None };
    if analysis::local(left)? != *i || literal(right)? != 1 { return None; }
    let write = Projection::parse(layout, id, target)?;
    let (read, amount) = Projection::added_field(layout, id, value)?;
    if write.field != read.field || !fields[write.field].unrestricted()
        || analysis::local(write.index)? != *i || analysis::local(read.index)? != *i {
        return None;
    }
    Some((write.field, amount, op))
}

struct TailExtent {
    path: Vec<(u32, u32)>,
    group: Option<u32>,
    payload: u32,
    end: u32,
}

impl TailExtent {
    fn parse(layout: Layout, fields: &[Slot], data: &[u8]) -> Option<Self> {
        let mut path = Vec::new();
        let mut read = |offset: u32| {
            let word = data.get(offset as usize..offset.checked_add(32)? as usize)?;
            if word[..28] != [0; 28] { return None; }
            let value = u32::from_be_bytes(word[28..].try_into().ok()?);
            path.push((offset, value));
            Some(value)
        };
        let mut group = None;
        let mut layout = layout;
        let mut at = 32u32;
        if matches!(layout, Layout::Pair) { return None; }
        let (base, slot) = loop {
            let (base, count) = match layout.fixed() {
                Some(n) => (at, n),
                None => (at.checked_add(32)?, read(at)?),
            };
            let slot = base.checked_add(count.checked_sub(1)?.checked_mul(32)?)?;
            let Layout::Groups { element, .. } = layout else { break (base, slot) };
            if at == 32 && layout.fixed().is_none() && count >= 2 { group = Some(slot); }
            at = base.checked_add(read(slot)?)?;
            layout = Layout::array(element);
        };
        let row = base.checked_add(read(slot)?)?;
        let last = fields.iter().rposition(Slot::dynamic)?;
        let offset = if fields[..last].iter().any(Slot::dynamic) {
            read(row.checked_add(last as u32 * 32)?)?
        } else {
            fields.len() as u32 * 32
        };
        let length_at = row.checked_add(offset)?;
        let payload = length_at.checked_add(32)?;
        let end = payload.checked_add(read(length_at)?.checked_next_multiple_of(32)?)?;
        if path.len() > 8 || length_at % 32 != 0 || path.iter().any(|&(at, _)| at > length_at) {
            return None;
        }
        Some(Self { path, group, payload, end })
    }

    fn contradicts(&self, data: &[u8]) -> bool {
        data.len() != self.end as usize && data.len() >= self.payload as usize
            && self.path.iter().all(|&(at, value)| data[at as usize+28..at as usize+32] == value.to_be_bytes())
    }

    fn reject_bad_extent(&self, a: &Asm, raw: Reg, validate: Label, trailing_only: bool) {
        let data = raw + 32;
        let fail = a.label();
        a.dup(raw, 32);
        a.push_word(if trailing_only { self.end + 1 } else { self.payload });
        a.op(LT);
        a.branch_top(validate);
        if let Some(slot) = self.group {
            a.dup(data + 32, 32);
            a.push_word(self.path[0].1);
            a.op(EQ);
            let same_count = a.label();
            a.branch_top(same_count);
            a.jump(validate);
            a.mark(same_count);
            a.dup(data + slot - 32, 32);
            a.dup(data + slot, 32);
            a.op(EQ);
            a.branch_top(fail);
        }
        if !trailing_only {
            a.dup(raw, 32);
            a.push_word(self.end);
            a.op(EQ);
            a.branch_top(validate);
        }
        let path = &self.path[usize::from(self.group.is_some())..];
        let mut expected = [0; 32];
        let padding = 32 - 4 * path.len();
        a.push(&expected[..padding]);
        for (&(pos, value), dst) in path.iter().zip(expected[padding..].chunks_exact_mut(4)) {
            a.pair(data + pos + 28, 4, DUP);
            dst.copy_from_slice(&value.to_be_bytes());
        }
        a.push(&expected);
        a.op(EQ);
        a.branch_top(fail);
        a.jump(validate);
        a.mark(fail);
        a.pair(0, 0, REVERT);
    }
}

enum IdentityUse<'a> {
    Forward(u8),
    Count(u8),
    Scalar(&'a Value, u32, u8),
    Field(Projection<'a>, Option<u32>, u8),
    Sum(Reduction),
    Increment(usize, u32, u8),
    Edit(&'a Value, usize, u32, u8),
}

fn independent(v: &Value) -> bool {
    let mut closed = true;
    analysis::visit(v, &mut |expr| closed &= !matches!(expr, Expr::Local(_)));
    closed && mutation::scalar(v) && expressions::stackable(v)
}

fn row_read(layout: Layout, id: Local, value: &Value) -> bool {
    let value = length_of(value).unwrap_or(value);
    let row = match &value.value {
        Expr::Field { base, .. } => base.as_ref(),
        _ => value,
    };
    let Expr::Index { base, index, .. } = &row.value else { return false };
    independent(index) && layout.path(id, base)
        .is_some_and(|groups| groups.into_iter().all(|g| literal(g).is_some()))
}

fn inline_projections<'a>(layout: Layout, id: Local, rest: &'a [Stmt]) -> std::borrow::Cow<'a, [Stmt]> {
    use std::borrow::Cow;

    const MAX_BINDINGS: usize = 32;
    const MAX_NODES: usize = 1024;
    let count = rest.iter().take_while(|s| matches!(s, Stmt::Decl { .. })).count();
    if count == 0 || count > MAX_BINDINGS { return Cow::Borrowed(rest); }
    let write = match &rest[count..] {
        [Stmt::Halt(_) | Stmt::Revert(_)] => false,
        [Stmt::Assign { target, .. }, Stmt::Halt(_) | Stmt::Revert(_)]
            if analysis::root(target) == Some(id) => true,
        _ => return Cow::Borrowed(rest),
    };
    let mut budget = MAX_NODES;
    let mut normalized = rest.to_vec();
    for pos in 0..count {
        let (decl, tail) = normalized[pos..].split_first_mut().unwrap();
        let Stmt::Decl { binding, value } = decl else { unreachable!() };
        let scalar = independent(value);
        if !scalar && (!row_read(layout, id, value)
            || write && analysis::escapes(&tail[tail.len()-1..], &[*binding]))
        {
            return Cow::Borrowed(rest);
        }
        let mut uses = 0;
        for stmt in &mut *tail {
            analysis::values_mut(stmt, &mut |v| uses += analysis::uses(v, *binding));
        }
        if uses == 0 && !scalar { return Cow::Borrowed(rest); }
        let mut size = 0;
        analysis::visit(value, &mut |_| size += 1);
        let Some(left) = budget.checked_sub(uses.saturating_mul(size)) else { return Cow::Borrowed(rest) };
        budget = left;
        for stmt in tail {
            analysis::values_mut(stmt, &mut |v| {
                inline::substitute(v, &[*binding], std::slice::from_ref(value));
            });
        }
    }
    Cow::Owned(normalized.split_off(count))
}

impl<'a> IdentityUse<'a> {
    fn parse(layout: Layout, fields: &[Slot], slots: &[Slot], id: Local, reply: Local, rest: &'a [Stmt]) -> Option<Self> {
        if let Some(sum) = Reduction::parse(layout, id, rest) {
            return Some(Self::Sum(sum));
        }
        if let Some((field, amount, op)) = increment(layout, id, fields, slots, rest) {
            return Some(Self::Increment(field, amount, op));
        }
        if let [Stmt::Decl { binding, value: index }, Stmt::Assign { target, value }, exit] = rest
            && matches!(layout, Layout::Dynamic)
            && let Some(RecordUse::Exit(op)) = record_use(std::slice::from_ref(exit), id, slots)
            && let Some(write) = Projection::parse(layout, id, target)
            && let Some((read, amount)) = Projection::added_field(layout, id, value)
            && write.field == read.field && fields[write.field].unrestricted()
            && analysis::local(read.index) == Some(*binding) && analysis::local(write.index) == Some(*binding)
            && independent(index)
        {
            return Some(Self::Edit(index, write.field, amount, op));
        }
        let (value, op) = match rest {
            [Stmt::Halt(Some(value))] => (value, RETURN),
            [Stmt::Revert(Some(value))] => (value, REVERT),
            _ => return None,
        };
        if analysis::local(value) == Some(reply) || matches!(record_use(rest, id, slots), Some(RecordUse::Exit(_))) {
            return Some(Self::Forward(op));
        }
        if length_of(value).and_then(analysis::local) == Some(id) && matches!(layout, Layout::Dynamic | Layout::Fixed(_)) {
            return Some(Self::Count(op));
        }
        if independent(value) { return Some(Self::Scalar(value, values::width(&value.ty)?, op)); }
        let read = Projection::parse(layout, id, value)?;
        if !independent(read.index) || read.literal_groups().is_none() { return None; }
        Some(Self::Field(read, values::width(&value.ty), op))
    }

    fn selected_groups(&self) -> Vec<u32> {
        match self {
            Self::Field(read, ..) => read.literal_groups().unwrap(),
            Self::Sum(r) => r.groups.clone(),
            _ => Vec::new(),
        }
    }
}

fn wire_offset(raw: &[u8], pos: usize) -> Option<u32> {
    let word = raw.get(pos..pos.checked_add(32)?)?;
    Some(u32::from_be_bytes(word[28..].try_into().ok()?))
}

fn known_rows<'a>(value: &'a Value, raw: &[u8], groups: &[u32]) -> Option<(usize, &'a [Value])> {
    let (mut array, mut start) = match &value.value {
        Expr::Call { target: Target::Constructor, args, .. } => (&args[0], 96usize),
        _ => (value, 32usize),
    };
    let mut path = groups.iter();
    loop {
        let Expr::Array(rows) = &array.value else { return None };
        let base = if matches!(array.ty, Ty::Array(_, Some(_))) { start } else { start.checked_add(32)? };
        let Some(&index) = path.next() else { return Some((base, rows)) };
        array = rows.get(index as usize)?;
        let offset = wire_offset(raw, base.checked_add(index as usize * 32)?)?;
        start = base.checked_add(offset as usize)?;
    }
}

fn known_sum(rows: &[Value], reduction: &Reduction) -> [u8;32] {
    use num_bigint::BigUint;
    let mut total = BigUint::from(reduction.seed);
    for row in rows {
        let Expr::Call { target: Target::Constructor, args, .. } = &row.value else { unreachable!() };
        for &column in &reduction.columns {
            let Expr::Constant(data) = &args[column].value else { unreachable!() };
            if args[column].ty == Ty::Bytes {
                total += data.len();
            } else {
                total += BigUint::from_bytes_be(data);
            }
        }
    }
    let mut result = [0;32];
    for (dst, b) in result.iter_mut().rev().zip(total.to_bytes_le()) { *dst = b; }
    result
}

impl Generator<'_> {
    fn literal_field(&self, index: &Value, table: u32, count: u32, column: u32) -> Result<()> {
        let a = &self.a;
        self.stack(&Scope::default(), index, 32, 0)?;
        a.pair(SCRATCH, 32, SWAP);
        a.dup(SCRATCH, 32);
        a.push_word(count);
        a.op(LT);
        a.require_top();
        a.dup(SCRATCH, 32);
        a.push_word(32);
        a.op(MUL);
        a.push_word(table);
        a.op(ADD);
        a.pair(SCRATCH, 32, SWAP);
        a.load_word(SCRATCH);
        a.push_word(table);
        a.op(ADD);
        a.pair(LINK, 32, SWAP);
        a.dup(LINK, 32);
        a.push_word(column);
        a.op(ADD);
        a.pair(SCRATCH, 32, SWAP);
        Ok(())
    }

    fn identity_exit(&self, action: &IdentityUse<'_>, raw: &[u8], decoded: &Value, frame: u32) -> Result<()> {
        let a = &self.a;
        let len = u32::try_from(raw.len())?.checked_add(4).context("reply too large")?;
        let end = frame.checked_add(len).and_then(|end| end.checked_add(4)).context("reply too large")?;
        let Some((base, rows)) = known_rows(decoded, raw, &action.selected_groups()) else {
            a.pair(0, 0, REVERT);
            return Ok(());
        };
        let table = frame + 4 + base as u32;
        let count = rows.len() as u32;
        match action {
            IdentityUse::Forward(op) => a.pair(frame, len, *op),
            IdentityUse::Scalar(value, width, op) => {
                self.stack(&Scope::default(), value, *width, 0)?;
                a.pair(end, *width, *op);
            }
            IdentityUse::Count(op) => {
                a.push_word(count);
                a.pair(end, 32, *op);
            }
            IdentityUse::Sum(reduce) => {
                a.push(&known_sum(rows, reduce));
                a.pair(end, 32, RETURN);
            }
            IdentityUse::Field(read, width, op) => {
                let column = read.field as u32 * 32;
                self.literal_field(read.index, table, count, column + 32 - width.unwrap_or(32))?;
                if let Some(width) = width {
                    a.dup(SCRATCH, 4);
                    a.push(&width.to_be_bytes());
                } else {
                    a.load_word(SCRATCH);
                    a.dup(LINK, 32);
                    a.op(ADD);
                    a.pair(SCRATCH, 32, SWAP);
                    a.load_word(SCRATCH);
                    a.pair(LINK, 32, SWAP);
                    a.dup(SCRATCH, 32);
                    a.push_word(28);
                    a.op(ADD);
                    a.pair(SCRATCH, 32, SWAP);
                    for i in 0..4 { a.pair(LINK + 31 - i, 1, DUP); }
                    a.dup(SCRATCH, 4);
                    a.push(&4u32.to_be_bytes());
                    a.op(SWAP);
                    a.dup(LINK, 32);
                    a.push_word(4);
                    a.op(ADD);
                    a.pair(LINK, 32, SWAP);
                    a.dup(SCRATCH, 4);
                    a.dup(LINK, 4);
                }
                a.op(*op);
            }
            IdentityUse::Increment(field, amount, op) => {
                for i in 0..rows.len() {
                    let row = wire_offset(raw, base + i * 32).context("missing row offset")?;
                    let offset = table + row + *field as u32 * 32;
                    a.dup(offset, 32);
                    a.push_word(*amount);
                    a.op(ADD);
                    a.pair(offset, 32, SWAP);
                }
                a.pair(frame, len, *op);
            }
            IdentityUse::Edit(index, field, amount, op) => {
                self.literal_field(index, table, count, *field as u32 * 32)?;
                a.load_word(SCRATCH);
                a.push_word(*amount);
                a.op(ADD);
                a.dup(SCRATCH, 4);
                a.push(&32u32.to_be_bytes());
                a.op(SWAP);
                a.pair(frame, len, *op);
            }
        }
        Ok(())
    }

    fn call_identity(&self, frame: u32, to: &[u8], amount: &[u8], error: Option<&[u8]>, raw: &[u8]) -> Result<u32> {
        let a = &self.a;
        let size = u32::try_from(raw.len())?;
        let error_bytes = if let Some(data) = error {
            let count = u32::try_from(data.len())?;
            a.push_parts(&count.to_le_bytes(), data);
            count.checked_add(4).context("error too large")?
        } else { 0 };
        a.push_parts(&size.to_le_bytes(), raw);
        a.push(to);
        a.push_parts(amount, &size.to_be_bytes());
        a.op(CALL);
        let success = a.label();
        a.branch_top(success);
        a.pair(if error_bytes == 0 { 0 } else { frame }, error_bytes, REVERT);
        a.mark(success);
        frame.checked_add(error_bytes).context("reply offset too large")
    }

    pub(in crate::codegen) fn identity_batch(&self, plan: &SelectedReply<'_>) -> Result<bool> {
        let Some((to, amount, error)) = plan.identity() else { return Ok(false) };
        let Some((layout, fields)) = Layout::recognize(plan.slots) else { return Ok(false) };
        let Some(action) = IdentityUse::parse(layout, fields, plan.slots, plan.binding, plan.reply, plan.rest)
            else { return Ok(false) };
        let a = &self.a;
        if plan.has_prior() || matches!(action, IdentityUse::Field(..) | IdentityUse::Edit(..)) {
            a.reserve_prefix(ARGS);
        }
        self.send_prior(plan, a.peak())?;
        self.emit_choices(&plan.input, |raw, extra| {
            let frame = self.call_identity(a.peak() + extra, to, amount, error, raw)?;
            if let Some(decoded) = abi_fold::read_aggregate(&plan.slots[0], plan.ty, raw, self.fields) {
                self.identity_exit(&action, raw, &decoded, frame)?;
            } else {
                a.pair(0, 0, REVERT);
            }
            Ok(())
        })?;
        Ok(true)
    }

    pub(in crate::codegen) fn checked_batch_entry(&self, plan: &SelectedReply<'_>) -> Result<bool> {
        let Some((layout, fields)) = Layout::recognize(plan.slots) else { return Ok(false) };
        let value = match plan.rest {
            [Stmt::Halt(Some(v)) | Stmt::Revert(Some(v))] => v,
            _ => return Ok(false),
        };
        let forward = analysis::local(value) == Some(plan.reply)
            || matches!(&value.value, Expr::Call {
                target: Target::Encode { slots, selector: None }, args, ..
            } if slots == plan.slots && analysis::local(&args[0]) == Some(plan.binding));
        if !forward && !matches!(value.value, Expr::Constant(_)) {
            let Some(read) = Projection::parse(layout, plan.binding, value) else { return Ok(false) };
            if literal(read.index).is_none() || read.literal_groups().is_none() {
                return Ok(false);
            }
        }
        let Some(extent) = plan.input.candidates().find_map(|bytes| TailExtent::parse(layout, fields, bytes))
            else { return Ok(false) };
        if !plan.input.candidates().any(|bytes| extent.contradicts(bytes)) { return Ok(false); }
        let aligned = matches!(layout, Layout::Dynamic)
            && plan.input.candidates().any(|data| data.len() % 32 != 0);
        let trailing_only = aligned && plan.input.candidates().all(|data|
            data.len() % 32 != 0 || data.len() >= extent.end as usize);
        let a = &self.a;
        let prefix = a.label();
        let validate = a.label();
        a.jump(prefix);
        a.mark(validate);
        let input = a.reg();
        let header_and_trailer = 32 + 4;
        a.push_word(header_and_trailer + 32);
        a.dup(HP, 32);
        a.load_word(HP);
        a.op(ADD);
        a.op(ADD);
        a.pair(HP, 32, SWAP);
        a.pair(input, 32, SWAP);
        let mut scope = Scope::default();
        scope.vars.insert(plan.reply, input);
        let used = self.wire_exit(&scope, plan.reply, plan.binding, plan.slots, plan.rest, aligned)?;
        if used == 1 { self.statement(&mut scope, &plan.rest[0])?; }
        a.mark(prefix);
        let raw = a.peak();
        self.send_selected_reply(plan, raw)?;
        a.pair(raw + 28, 4, SWAP);
        if aligned {
            a.push_word(0);
            a.dup(raw, 32);
            a.push_word(31);
            a.op(AND);
            a.op(EQ);
            a.require_top();
        }
        if raw.checked_add(32).and_then(|n| n.checked_add(extent.payload)).is_some() {
            extent.reject_bad_extent(a, raw, validate, trailing_only);
        } else {
            a.jump(validate);
        }
        Ok(true)
    }

    pub(super) fn checked_wire_reply(&self, scope: &Scope, body: &[Stmt]) -> Result<bool> {
        let [Stmt::TupleDecl { bindings, value: call }, check,
            Stmt::Decl { binding, value: decode }, rest @ ..] = body else { return Ok(false) };
        let [status, data] = bindings.as_slice() else { return Ok(false) };
        if !external::failure_guard(check, *status) { return Ok(false); }
        let Expr::Call { target: Target::Builtin(crate::ir::Builtin::Call), args, .. } = &call.value
            else { return Ok(false) };
        let Expr::Call { target: Target::Decode { slots, selector: None }, args: source, .. } = &decode.value
            else { return Ok(false) };
        if analysis::local(&source[0]) != Some(*data) || matches!(args[2].value, Expr::Constant(_)) {
            return Ok(false);
        }
        let Some((layout, fields)) = Layout::recognize(slots) else { return Ok(false) };
        let empty: &[u32] = match layout {
            Layout::Dynamic | Layout::Groups { fixed: None, .. } => &[32, 0],
            Layout::Pair => &[32, 64, 96, 0, 0],
            Layout::Fixed(_) | Layout::Groups { fixed: Some(_), .. } => return Ok(false),
        };
        let (output, op) = if let Some((field, amount, op)) = increment(layout, *binding, fields, slots, rest) {
            (RecordOutput::Increment { field, amount }, op)
        } else {
            let op = match rest {
                [Stmt::Halt(Some(v))] if analysis::local(v) == Some(*data) => RETURN,
                [Stmt::Revert(Some(v))] if analysis::local(v) == Some(*data) => REVERT,
                [_] if let Some(RecordUse::Exit(op)) = record_use(rest, *binding, slots) => op,
                _ => return Ok(false),
            };
            (RecordOutput::Ignore, op)
        };
        let a = &self.a;
        a.isolated(|| {
            self.send_raw(scope, args, 32, None)?;
            a.require_top();
            a.pair(SCRATCH, 4, SWAP);
            let short = a.label();
            let size = 32 * empty.len() as u32;
            a.push(&[0; 28]);
            a.pair(SCRATCH, 4, DUP);
            a.push_word(size);
            a.op(EQ);
            a.branch_top(short);
            if matches!(layout, Layout::Dynamic) {
                a.push(&[0; 31]);
                a.pair(SCRATCH + 3, 1, DUP);
                a.push_word(32);
                a.op(MOD);
                a.push_word(0);
                a.op(EQ);
                a.require_top();
            }
            let input = self.save_reply(4);
            let length = if matches!(layout, Layout::Dynamic) {
                a.validate_flat(input, fields, Some(output), FlatInput::AlignedWithSingletonPath).2
            } else {
                a.validate_table(layout, input, fields, output, &[]).length
            };
            let (ptr, len) = a.framed_range(input, length, false);
            a.dup(ptr, 4);
            a.dup(len, 4);
            a.op(op);
            a.mark(short);
            a.dup(HP, 4);
            a.push(&(size + 32).to_be_bytes());
            a.op(DUP);
            for &word in empty.iter().rev() {
                a.push_word(word);
                a.op(EQ);
                a.require_top();
            }
            a.dup(HP, 32);
            a.push_word(28);
            a.op(ADD);
            a.pair(SCRATCH, 32, SWAP);
            a.push(&size.to_le_bytes());
            a.dup(SCRATCH, 4);
            a.push(&4u32.to_be_bytes());
            a.op(SWAP);
            a.dup(SCRATCH, 4);
            a.push(&(size + 4).to_be_bytes());
            a.op(op);
            Ok(())
        })?;
        Ok(true)
    }

    pub(super) fn wire_exit(
        &self, scope: &Scope, source: Local, binding: Local, slots: &[Slot], rest: &[Stmt], aligned: bool,
    ) -> Result<usize> {
        let Some((layout, fields)) = Layout::recognize(slots) else { return Ok(0) };
        if let Some((field, amount, op)) = increment(layout, binding, fields, slots, rest) {
            let a = &self.a;
            let input = scope.vars[&source];
            a.isolated(|| {
                let output = RecordOutput::Increment { field, amount };
                let table = a.validate_table(layout, input, fields, output, &[]);
                let (ptr, size) = a.framed_range(input, table.length, false);
                a.dup(ptr, 4);
                a.dup(size, 4);
                a.op(op);
                Ok(())
            })?;
            return Ok(rest.len() + 1);
        }
        if let Some(reduction) = Reduction::parse(layout, binding, rest) {
            let a = &self.a;
            a.isolated(|| {
                let total = a.num(reduction.seed);
                let output = RecordOutput::Sum { total, columns: &reduction.columns, selected: None };
                a.validate_table(layout, scope.vars[&source], fields, output, &reduction.groups);
                a.pair(total, 32, RETURN);
                Ok(())
            })?;
            return Ok(rest.len() + 1);
        }
        let [exit] = rest else { return Ok(0) };
        let (op, value) = match exit {
            Stmt::Halt(Some(value)) => (RETURN, value),
            Stmt::Revert(Some(value)) => (REVERT, value),
            _ => return Ok(0),
        };
        let projection = Projection::parse(layout, binding, value);
        let forward = analysis::local(value) == Some(source)
            || matches!(&value.value, Expr::Call {
                target: Target::Encode { slots: output, selector: None }, args, ..
            } if output.as_slice() == slots && analysis::local(&args[0]) == Some(binding));
        if !forward && projection.is_none() && analysis::references(value, binding) { return Ok(0); }
        let input = scope.vars[&source];
        let a = &self.a;
        let mut consumed = 1;
        a.isolated(|| {
            let table = if aligned && matches!(layout, Layout::Dynamic) {
                let (base, count, length) = a.validate_flat(input, fields, Some(RecordOutput::Ignore), FlatInput::Aligned);
                Table { base, count, length }
            } else {
                a.validate_table(layout, input, fields, RecordOutput::Ignore, &[])
            };
            if forward {
                let (ptr, size) = a.framed_range(input, table.length, false);
                a.dup(ptr, 4);
                a.dup(size, 4);
                a.op(op);
                consumed = 2;
            } else if let Some(read) = projection {
                let row = self.project_row(scope, layout, &table, &read)?;
                let offset = read.field as u32 * 32;
                if fields[read.field].dynamic() {
                    let raw = if fields[..read.field].iter().any(Slot::dynamic) {
                        let slot = a.add(row, offset);
                        a.dup(row, 32);
                        a.load_word(slot);
                        a.op(ADD);
                        a.take()
                    } else {
                        a.add(row, fields.len() as u32 * 32)
                    };
                    let (start, size) = a.framed_range(raw, a.length(raw), false);
                    a.dup(start, 4);
                    a.dup(size, 4);
                } else {
                    let width = values::width(&value.ty).context("missing record scalar width")?;
                    let skip = offset + 32 - width;
                    let start = if skip == 0 { row } else { a.add(row, skip) };
                    a.dup(start, 4);
                    a.push(&width.to_be_bytes());
                }
                a.op(op);
                consumed = 2;
            }
            Ok(())
        })?;
        Ok(consumed)
    }

    fn project_row(&self, scope: &Scope, mut layout: Layout, table: &Table, read: &Projection<'_>) -> Result<Reg> {
        let mut base = table.base;
        let mut count = table.count;
        for group in &read.groups {
            let Layout::Groups { element, .. } = layout else { unreachable!() };
            layout = Layout::array(element);
            let start = self.indexed_row(scope, base, count, group)?;
            (base, count) = match layout.fixed() {
                Some(n) => (start, self.a.num(n)),
                None => (self.a.add(start, 32), self.a.length(start)),
            };
        }
        self.indexed_row(scope, base, count, read.index)
    }

    fn indexed_row(&self, scope: &Scope, base: Reg, count: Reg, index: &Value) -> Result<Reg> {
        let a = &self.a;
        let slot = if let Some(i) = literal(index).filter(|n| *n <= u32::MAX / 32) {
            a.push_word(i);
            a.dup(count, 32);
            a.op(LT);
            a.require_top();
            if i == 0 { base } else { a.add(base, i * 32) }
        } else {
            let i = self.expr(scope, index)?;
            a.dup(i, 32);
            a.dup(count, 32);
            a.op(LT);
            a.require_top();
            a.dup(base, 32);
            a.dup(i, 32);
            a.push_word(32);
            a.op(MUL);
            a.op(ADD);
            a.take()
        };
        a.dup(base, 32);
        a.load_word(slot);
        a.op(ADD);
        Ok(a.take())
    }
}

impl Asm {
    pub(super) fn validate_record_pair(&self, input: Reg, fields: &[Slot]) -> Reg {
        self.validate_table(Layout::Pair, input, fields, RecordOutput::Ignore, &[]).length
    }

    fn validate_table(&self, layout: Layout, input: Reg, fields: &[Slot], output: RecordOutput<'_>, groups: &[u32]) -> Table {
        if matches!(layout, Layout::Dynamic) {
            let (base, count, length) = self.validate_flat(input, fields, Some(output), FlatInput::Unchecked);
            return Table { base, count, length };
        }
        let fail = self.label();
        let valid = self.label();
        let header = match layout {
            Layout::Pair => 128,
            _ if layout.fixed().is_some() => 32,
            _ => 64,
        };
        self.load_word(input);
        self.push_word(header);
        self.op(LT);
        self.branch_top(fail);
        let length = self.read_words(input, header / 32 + 1);
        self.expect_word(length + 32, 32);
        let count = match layout.fixed() {
            Some(n) => self.num(n),
            _ => {
                let n = length + header;
                self.require_bits(n, 32);
                n
            }
        };
        let base = self.add(input, header + 32);
        let end = self.bin(input, ADD, length);
        let last = match layout {
            Layout::Groups { element, .. } =>
                self.validate_groups(Layout::array(element), base, count, fields, end, fail, Some(valid), output, groups),
            Layout::Fixed(_) if matches!(output, RecordOutput::Ignore) =>
                self.validate_backwards(base, count, end, length, header, fields, fail),
            Layout::Fixed(_) => self.walk_records(base, count, end, fields, output, fail),
            Layout::Dynamic => unreachable!(),
            Layout::Pair => {
                self.expect_word(length + 64, 64);
                let cursor = self.add(input, 128);
                self.validate_group(cursor, count, fields, end, fail, output);
                let tail = self.add(cursor, 32);
                self.dup(tail, 32);
                self.dup(end, 32);
                self.op(GT);
                self.branch_top(fail);
                self.dup(tail, 32);
                self.dup(input, 32);
                self.op(SUB);
                self.push_word(64);
                self.op(SUB);
                self.dup(length + 96, 32);
                self.op(EQ);
                self.require_top();
                let size = self.length(tail);
                self.require_bits(size, 32);
                self.dup(size, 32);
                self.push_word(31);
                self.op(ADD);
                let mut mask = [255; 32];
                mask[31] = 224;
                self.push(&mask);
                self.op(AND);
                self.dup(tail, 32);
                self.op(ADD);
                self.dup(end, 32);
                self.op(EQ);
                self.require_top();
                self.require_padding(end, size);
                self.jump(valid);
                end
            }
        };
        if !matches!(layout, Layout::Pair) {
            self.dup(last, 32);
            self.dup(end, 32);
            self.op(EQ);
            self.branch_top(valid);
        }
        self.mark(fail);
        self.pair(0, 0, REVERT);
        self.mark(valid);
        Table { base, count, length }
    }

    fn validate_group(&self, cursor: Reg, count: Reg, fields: &[Slot], end: Reg, fail: Label, output: RecordOutput<'_>) {
        let done = self.label();
        self.dup(count, 32);
        self.push_word(0);
        self.op(EQ);
        self.branch_top(done);
        let base = self.add(cursor, 32);
        let row = self.walk_records(base, count, end, fields, output, fail);
        self.set(cursor, row);
        self.mark(done);
    }

    fn validate_groups(&self, child: Layout, base: Reg, count: Reg, fields: &[Slot], end: Reg, fail: Label,
        valid: Option<Label>, output: RecordOutput<'_>, groups: &[u32]) -> Reg {
        self.dup(base, 32);
        self.dup(base, 32);
        self.dup(count, 32);
        self.push_word(32);
        self.op(MUL);
        self.op(ADD);
        self.push_word(32);
        self.op(SUB);
        let slot = self.store_words(2);
        let last = slot + 32;
        let cursor = self.copy(last);
        let (output, groups) = if let ([index, rest @ ..], RecordOutput::Sum { total, columns, selected }) = (groups, output) {
            let wanted = self.add(base, index * 32);
            let skip = selected.map(|(parent, target)| {
                let active = self.label();
                let done = self.label();
                self.dup(parent, 32);
                self.dup(target, 32);
                self.op(EQ);
                self.branch_top(active);
                self.push_word(0);
                self.store(wanted);
                self.jump(done);
                self.mark(active);
                done
            });
            self.dup(wanted, 32);
            self.dup(last, 32);
            self.op(GT);
            self.branch_top(fail);
            if let Some(done) = skip { self.mark(done); }
            (RecordOutput::Sum { total, columns, selected: Some((slot, wanted)) }, rest)
        } else { (output, groups) };
        let next = self.label();
        let advance = self.label();
        let done = self.label();
        self.dup(count, 32);
        self.push_word(0);
        self.op(EQ);
        self.branch_top(done);
        self.dup(base, 32);
        self.push_word(32);
        self.op(SUB);
        let origin = self.take();
        self.dup(last, 32);
        self.dup(origin, 32);
        self.op(SUB);
        self.dup(cursor, 32);
        self.op(ADD);
        self.dup(end, 32);
        self.op(GT);
        self.branch_top(fail);
        self.mark(next);
        self.dup(cursor, 32);
        self.push_word(32);
        self.op(ADD);
        self.pair(cursor, 32, SWAP);
        self.dup(origin, 32);
        self.op(SUB);
        self.load_word(slot);
        self.op(EQ);
        self.require_top();
        let (start, n) = if let Some(n) = child.fixed() {
            (cursor, self.num(n))
        } else {
            if matches!(child, Layout::Dynamic) {
                self.load_word(cursor);
                self.push_word(0);
                self.op(EQ);
                self.branch_top(advance);
                if let Some(valid) = valid && matches!(output, RecordOutput::Ignore | RecordOutput::Sum { .. }) {
                    let regular = self.label();
                    self.dup(slot, 32);
                    self.dup(last, 32);
                    self.op(LT);
                    self.branch_top(regular);
                    self.load_word(cursor);
                    self.push_word(1);
                    self.op(GT);
                    self.branch_top(regular);
                    self.temporaries(|| self.validate_single_record(self.add(cursor, 32), end, fields, output, fail));
                    self.jump(valid);
                    self.mark(regular);
                }
            }
            let count = self.length(cursor);
            self.require_bits(count, 32);
            (self.add(cursor, 32), count)
        };
        let row = if let Layout::Groups { element, .. } = child {
            self.validate_groups(Layout::array(element), start, n, fields, end, fail, None, output, groups)
        } else {
            self.walk_records(start, n, end, fields, output, fail)
        };
        self.set(cursor, row);
        self.dup(last, 32);
        self.dup(slot, 32);
        self.op(SUB);
        self.dup(row, 32);
        self.op(ADD);
        self.dup(end, 32);
        self.op(GT);
        self.branch_top(fail);
        self.mark(advance);
        self.dup(slot, 32);
        self.push_word(32);
        self.op(ADD);
        self.pair(slot, 32, SWAP);
        self.dup(last, 32);
        self.op(LT);
        self.branch_top(next);
        self.mark(done);
        cursor
    }
}
