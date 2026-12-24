use super::*;

impl<'a> Projection<'a> {
    pub(super) fn added_field(layout: Layout, id: Local, value: &'a Value) -> Option<(Self, u32)> {
        let Expr::Binary { op: Token::Plus, left, right, .. } = &value.value else { return None };
        let (field, amount) = match literal(right) {
            Some(amount) => (left, amount),
            None => (right, literal(left)?),
        };
        Some((Self::parse(layout, id, field)?, amount))
    }

    fn stable(&self) -> bool {
        independent(self.index) && self.literal_groups().is_some()
    }

    fn same_row(&self, other: &Self) -> bool {
        self.stable() && other.stable() && dce::same_scalar(self.index, other.index)
            && self.literal_groups() == other.literal_groups()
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
            let write = Projection::parse(layout, id, target)?;
            let (read, amount) = Projection::added_field(layout, id, value)?;
            if write.field != read.field || !write.same_row(&read) { return None; }
            let bits = match fields[read.field] {
                Slot::Uint(bits) | Slot::Int(bits) => bits,
                _ => return None,
            };
            let action = RowAction::Add { amount, bits };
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
        let table = a.validate_table(layout, input, fields, RecordOutput::Ignore, &[]);
        let row = self.project_row(&scope, layout, &table, &exit.read)?;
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

    pub(in crate::codegen) fn literal_reply(&self, body: &[Stmt]) -> Result<bool> {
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
        let [Stmt::Decl { binding, value: decode }, original @ ..] = tail else { return Ok(false) };
        let Expr::Call { target: Target::Decode { slots, selector: None }, args: input, .. } = &decode.value
            else { return Ok(false) };
        if analysis::local(&input[0]) != Some(source) { return Ok(false); }
        let Some((layout, fields)) = Layout::recognize(slots) else { return Ok(false) };
        let rest = inline_projections(layout, *binding, original);
        let action = IdentityUse::parse(layout, fields, slots, *binding, source, &rest);
        let row = RowExit::parse(layout, *binding, fields, slots, &rest);
        let snapshot = action.is_none() && row.is_none();
        if snapshot && (!known || error.is_some() || source != *raw
            || !matches!(layout, Layout::Dynamic) || analysis::escapes(original, bindings)) {
            return Ok(false);
        }
        if known {
            let Some(decoded) = abi_fold::read_aggregate(&slots[0], &decode.ty, data, self.fields)
                else { return Ok(false) };
            a.reserve_prefix(ARGS);
            if snapshot { return self.constant_record_tail(data, fields, *binding, original); }
            let frame = self.call_identity(ARGS, to, amount, error, data)?;
            if let Some(exit) = row {
                let groups = exit.read.literal_groups().unwrap();
                let Some((base, rows)) = known_rows(&decoded, data, &groups) else {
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

fn addressable(slot: &Slot) -> bool {
    match slot {
        Slot::Tuple(fields) => !fields.is_empty() && fields.iter().all(addressable),
        Slot::Array(elem, count) => *count != Some(0) && addressable(elem),
        _ => true,
    }
}

enum Location {
    Root,
    Field(usize),
    Element(Value),
}

struct View<'a> {
    parent: usize,
    slot: &'a Slot,
    location: Location,
}

enum Access {
    Locate(usize),
    Load(usize, Local),
    Bind(Local, Value),
    Write(usize, Value),
}

enum ResultView {
    Packet,
    Bytes(usize),
    Scalar(Value),
}

struct WirePlan<'a> {
    views: Vec<View<'a>>,
    bindings: HashMap<Local, usize>,
    scalars: analysis::Live,
    next: Local,
    steps: Vec<Access>,
    edited: Vec<usize>,
}

impl<'a> WirePlan<'a> {
    fn path(&mut self, value: &Value) -> Option<usize> {
        let (parent, slot, location) = match &value.value {
            Expr::Local(id) => return self.bindings.get(id).copied(),
            Expr::Field { base, index } => {
                let parent = self.path(base)?;
                let Slot::Tuple(fields) = self.views[parent].slot else { return None };
                let slot = fields.get(*index)?;
                (parent, slot, Location::Field(*index))
            }
            Expr::Index { base, index, .. } => {
                let parent = self.path(base)?;
                let Slot::Array(elem, _) = self.views[parent].slot else { return None };
                if !mutation::scalar(index) || !expressions::stackable(index) { return None; }
                let mut available = true;
                analysis::visit(index, &mut |expr| {
                    if let Expr::Local(id) = expr { available &= self.scalars.contains(id); }
                });
                if !available { return None; }
                (parent, elem.as_ref(), Location::Element(index.as_ref().clone()))
            }
            _ => return None,
        };
        let existing = self.views.iter().position(|view| {
            view.parent == parent && match (&view.location, &location) {
                (Location::Field(a), Location::Field(b)) => a == b,
                (Location::Element(a), Location::Element(b)) => dce::same_scalar(a, b),
                _ => false,
            }
        });
        if let Some(id) = existing { return Some(id); }
        let id = self.views.len();
        if id >= 128 { return None; }
        self.views.push(View { parent, slot, location });
        self.steps.push(Access::Locate(id));
        Some(id)
    }

    fn rewrite(&mut self, value: &mut Value) -> Option<()> {
        values::width(&value.ty)?;
        let view = if let Some(seq) = length_of(value) {
            let path = self.path(seq)?;
            match self.views[path].slot {
                Slot::Array(_, Some(n)) => {
                    let mut word = vec![0; 32];
                    word[28..].copy_from_slice(&u32::try_from(*n).ok()?.to_be_bytes());
                    value.value = Expr::Constant(word);
                    return Some(());
                }
                Slot::Array(_, None) | Slot::Bytes | Slot::String => path,
                _ => return None,
            }
        } else {
            match &mut value.value {
                Expr::Local(id) => return self.scalars.contains(id).then_some(()),
                Expr::Constant(_) => return Some(()),
                Expr::Call { .. } => return analysis::stable(value).then_some(()),
                Expr::Unary { operand, .. } | Expr::Cast { value: operand, check_width: false } =>
                    return self.rewrite(operand),
                Expr::Binary { op, left, right, check_divisor: false }
                    if !matches!(op, Token::And | Token::Or) => {
                    self.rewrite(left)?;
                    return self.rewrite(right);
                }
                Expr::Field { .. } | Expr::Index { .. } => {
                    let path = self.path(value)?;
                    if !self.views[path].slot.scalar_word() { return None; }
                    path
                }
                _ => return None,
            }
        };
        if self.steps.len() >= 256 { return None; }
        let local = self.next;
        self.next = self.next.checked_add(1)?;
        self.steps.push(Access::Load(view, local));
        value.value = Expr::Local(local);
        Some(())
    }

    fn scalar(&mut self, value: &Value) -> Option<Value> {
        let mut normalized = value.clone();
        self.rewrite(&mut normalized)?;
        expressions::stackable(&normalized).then_some(normalized)
    }

    fn plan(scope: &Scope, id: Local, root: &'a Slot, rest: &[Stmt]) -> Option<(Self, ResultView, u8)> {
        let (exit, body) = rest.split_last()?;
        let (result, op) = match exit {
            Stmt::Halt(Some(v)) => (v, RETURN),
            Stmt::Revert(Some(v)) => (v, REVERT),
            _ => return None,
        };
        if body.len() > 64 { return None; }
        let locals = body.iter().filter_map(|stmt| match stmt {
            Stmt::Decl { binding, .. } => Some(*binding),
            _ => None,
        });
        let next = locals.chain(scope.vars.keys().copied()).fold(id, Local::max).checked_add(1)?;
        let mut plan = Self {
            views: vec![View { parent: 0, slot: root, location: Location::Root }],
            bindings: HashMap::from([(id, 0)]),
            scalars: scope.vars.keys().copied().collect(),
            next,
            steps: Vec::new(),
            edited: Vec::new(),
        };
        for stmt in body {
            match stmt {
                Stmt::Decl { binding, value } if values::width(&value.ty).is_some() => {
                    let rhs = plan.scalar(value)?;
                    plan.steps.push(Access::Bind(*binding, rhs));
                    plan.scalars.insert(*binding);
                }
                Stmt::Decl { binding, value } => {
                    let path = plan.path(value)?;
                    plan.bindings.insert(*binding, path);
                }
                Stmt::Assign { target, value } if analysis::root(target) == Some(id) => {
                    let path = plan.path(target)?;
                    if !plan.views[path].slot.scalar_word() { return None; }
                    let rhs = plan.scalar(value)?;
                    plan.steps.push(Access::Write(path, rhs));
                    if !plan.edited.contains(&path) { plan.edited.push(path); }
                    plan.bindings.retain(|binding, _| *binding == id);
                }
                _ => return None,
            }
        }
        let output = match &result.value {
            Expr::Call { target: Target::Encode { slots, selector: None }, args, .. }
                if slots.as_slice() == std::slice::from_ref(root)
                    && plan.path(args.first()?)? == 0 => ResultView::Packet,
            _ if result.ty == Ty::Bytes => {
                let path = plan.path(result)?;
                if !matches!(plan.views[path].slot, Slot::Bytes | Slot::String) { return None; }
                ResultView::Bytes(path)
            }
            _ => ResultView::Scalar(plan.scalar(result)?),
        };
        Some((plan, output, op))
    }

    fn locate(&self, g: &Generator<'_>, scope: &Scope, path: usize, addresses: &[Reg]) -> Result<Reg> {
        let a = &g.a;
        let view = &self.views[path];
        let parent = addresses[view.parent];
        let (base, head) = match &view.location {
            Location::Field(index) => {
                let Slot::Tuple(fields) = self.views[view.parent].slot else { unreachable!() };
                let offset = Slot::size(&fields[..*index])?;
                (parent, if offset == 0 { parent } else { a.add(parent, offset) })
            }
            Location::Element(index) => {
                let Slot::Array(_, fixed) = self.views[view.parent].slot else { unreachable!() };
                let i = g.read_operand(scope, index)?;
                a.dup(i, 32);
                match fixed {
                    Some(n) => a.push_word(u32::try_from(*n)?),
                    None => a.load_word(parent),
                }
                a.op(LT);
                a.require_top();
                let base = if fixed.is_some() { parent } else { a.add(parent, 32) };
                a.dup(i, 32);
                a.push_word(view.slot.head()?);
                a.op(MUL);
                a.dup(base, 32);
                a.op(ADD);
                (base, a.take())
            }
            Location::Root => unreachable!(),
        };
        Ok(if view.slot.dynamic() {
            a.dup(base, 32);
            a.load_word(head);
            a.op(ADD);
            a.take()
        } else { head })
    }

    fn emit(&self, g: &Generator<'_>, scope: &Scope, input: Reg, result: ResultView, op: u8) -> Result<()> {
        let a = &g.a;
        let slots = std::slice::from_ref(self.views[0].slot);
        a.isolated(|| {
            if let Some((layout, fields)) = Layout::recognize(slots) {
                a.validate_table(layout, input, fields, RecordOutput::Ignore, &[]);
            } else {
                let start = a.add(input, 32);
                let end = a.bin(start, ADD, a.length(input));
                let (_, tail) = a.decode_tuple::<false>(slots, start, end)?;
                a.require(a.bin(tail, EQ, end));
            }
            Ok(())
        })?;
        let mut addresses = vec![a.add(input, 64)];
        let mut inner = scope.clone();
        for step in &self.steps {
            match step {
                Access::Locate(path) => {
                    let mark = a.checkpoint();
                    let address = self.locate(g, &inner, *path, &addresses)?;
                    a.release(mark, &[address]);
                    addresses.push(address);
                }
                Access::Load(path, id) => {
                    inner.vars.insert(*id, a.length(addresses[*path]));
                }
                Access::Bind(id, value) => {
                    let reg = g.read_operand(&inner, value)?;
                    inner.vars.insert(*id, reg);
                }
                Access::Write(path, value) => {
                    g.stack(&inner, value, 32, 0)?;
                    a.store_at(addresses[*path]);
                }
            }
        }
        let (ptr, size) = match result {
            ResultView::Packet => {
                for &path in &self.edited {
                    let slot = self.views[path].slot;
                    if !slot.unrestricted() {
                        a.validate(slot, a.length(addresses[path]))?;
                    }
                }
                a.framed_range(input, a.length(input), false)
            }
            ResultView::Bytes(path) => {
                let start = addresses[path];
                a.framed_range(start, a.length(start), false)
            }
            ResultView::Scalar(value) => {
                let width = values::width(&value.ty).context("missing scalar width")?;
                g.stack(&inner, &value, width, 0)?;
                a.dup(HP, 4);
                a.push(&width.to_be_bytes());
                a.op(op);
                return Ok(());
            }
        };
        a.dup(ptr, 4);
        a.dup(size, 4);
        a.op(op);
        Ok(())
    }
}

impl Generator<'_> {
    pub(in crate::codegen::abi) fn projected_reply(
        &self, scope: &Scope, source: Local, binding: Local, slots: &[Slot], rest: &[Stmt],
    ) -> Result<bool> {
        let [root] = slots else { return Ok(false) };
        let Some(&input) = scope.vars.get(&source) else { return Ok(false) };
        match root {
            Slot::Tuple(_) if root.dynamic() => (),
            Slot::Array(elem, _) if elem.dynamic() => (),
            _ => return Ok(false),
        }
        if !addressable(root) { return Ok(false); }
        let Some((plan, result, op)) = WirePlan::plan(scope, binding, root, rest) else { return Ok(false) };
        self.a.isolated(|| plan.emit(self, scope, input, result, op))?;
        Ok(true)
    }
}
