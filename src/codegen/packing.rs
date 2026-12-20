use super::*;

fn filtered_append(body: &[Stmt]) -> Option<Block> {
    let (last, prefix) = body.split_last()?;
    let Stmt::If { condition, then_body, else_branch: None } = last else { return None };
    let [push @ Stmt::Expr(Value { value: Expr::Call {
        target: Target::Builtin(Builtin::Push), .. }, .. })] = then_body.as_slice() else { return None };
    if !expressions::stackable(condition) { return None; }
    let mut skip = condition.clone();
    match &mut skip.value {
        Expr::Binary { op, .. } if *op == Token::NotEq => *op = Token::EqEq,
        Expr::Binary { op, .. } if *op == Token::EqEq => *op = Token::NotEq,
        _ => skip.value = Expr::Unary { op: Token::Not, operand: Box::new(condition.clone()) },
    }
    let mut steps = prefix.to_vec();
    steps.push(Stmt::If { condition: skip, then_body: vec![Stmt::Continue], else_branch: None });
    steps.push(push.clone());
    Some(steps)
}

fn consumer(rest: &mut Block, id: Local) -> Option<(Slot,Option<[u8;4]>)> {
    let (first,after)=rest.split_first_mut()?;

    let value=match first {
        Stmt::Decl {value,..} | Stmt::TupleDecl {value,..} | Stmt::Expr(value) |
        Stmt::Halt(Some(value)) | Stmt::Revert(Some(value)) => value,
        Stmt::Return(values) if values.len() == 1 => &mut values[0],
        Stmt::Assign { target, value } if !references(target, id) => value,
        _ => return None,
    };
    if analysis::uses(value, id) != 1 { return None; }
    let layout = replace_encoding(value, id)?;
    let mut valid = true;
    for stmt in after {
        analysis::values_mut(stmt, &mut |v| {
            if references(v, id) && (analysis::uses(v, id) != 1 || replace_encoding(v, id).as_ref() != Some(&layout)) {
                valid = false;
            }
        });
    }
    valid.then_some(layout)
}

fn replace_encoding(input: &mut Value, id: Local) -> Option<(Slot, Option<[u8; 4]>)> {
    match &mut input.value {
        Expr::Cast { value, .. } => replace_encoding(value, id),
        Expr::Call { target: Target::Builtin(Builtin::Call), args, .. } =>
            replace_encoding(&mut args[2], id),
        Expr::Call { target: Target::Builtin(Builtin::Keccak | Builtin::Len), args, .. } =>
            replace_encoding(&mut args[0], id),
        Expr::Call { target: Target::Encode { slots, selector }, args, .. } => {
            let [Slot::Array(elem, None)] = slots.as_slice() else { return None };
            if analysis::local(&args[0]) != Some(id) { return None; }
            let result = ((**elem).clone(), *selector);
            input.value = Expr::Local(id);
            Some(result)
        }
        _ => None,
    }
}

struct RecordLoop<'a> {
    at: usize,
    id: Local,
    fields: &'a [Value],
    steps: Block,
}

fn starts_empty(prefix: &[Stmt], id: Local) -> bool {
    for stmt in prefix.iter().rev() {
        match stmt {
            Stmt::Decl { binding, value } if *binding == id => {
                return matches!(&value.value, Expr::Array(items) if items.is_empty());
            }
            Stmt::Decl { value, .. } if expressions::stackable(value) => continue,
            _ => return false,
        }
    }
    false
}

impl<'a> RecordLoop<'a> {
    fn parse(scope: &Scope, prefix: &[Stmt], body: &'a Block) -> Option<Self> {
        let (at, args) = body.iter().enumerate().find_map(|(index, stmt)| match stmt {
            Stmt::Expr(Value { value: Expr::Call {
                target: Target::Builtin(Builtin::Push), args, ..
            }, .. }) => Some((index, args)),
            _ => None,
        })?;
        let id = analysis::local(&args[0])?;
        let Expr::Call { target: Target::Constructor, args: fields, .. } = &args[1].value else {
            return None;
        };
        if references(&args[1], id) || !starts_empty(prefix, id) { return None; }
        let mut steps = body.clone();
        steps.remove(at);
        if analysis::escapes(&steps, &[id]) || !heap::heap_neutral(scope, &steps) {
            return None;
        }
        Some(Self { at, id, fields, steps })
    }
}

impl Generator<'_> {
    pub(in crate::codegen) fn pack_loop(&self, scope: &Scope, prefix: &[Stmt], body: &Block, rest: &[Stmt]) -> Result<bool> {
        let normalized = filtered_append(body);
        let body = normalized.as_ref().unwrap_or(body);
        let Some(RecordLoop { at, id, fields, steps }) = RecordLoop::parse(scope, prefix, body) else {
            return Ok(false);
        };
        if let Some(plan) = VariableRecord::parse(fields, rest, id) {
            let count = plan.guard.is_none().then(|| batch_count(prefix, &steps)).flatten();
            if plan.multiple && plan.native.is_some() { return Ok(false); }
            if let Some(count) = count
                && self.consecutive_slices(scope, &steps, at, &plan, count)
            {
                return Ok(true);
            }
            self.variable_batch(scope, steps, at, plan, count)?;
            return Ok(true);
        }
        let mut tail = rest.to_vec();
        let Some((elem, selector)) = consumer(&mut tail, id) else { return Ok(false) };
        let Slot::Tuple(slots) = &elem else { return Ok(false) };
        if let Some(plan) = VariableRecord::from_fields(fields, slots, selector, Destination::Bytes(id, &tail)) {
            let count = batch_count(prefix, &steps);
            self.variable_batch(scope, steps, at, plan, count)?;
            return Ok(true);
        }
        let mut resolved = fields.to_vec();
        for field in &mut resolved { resolve(field, &HashMap::new()); }
        let mut plan = Layout { data: Vec::new(), words: Vec::new() };
        if plan.fields(slots, &resolved, &[]).is_none() || !plan.words.windows(2).all(|w| w[0].0 < w[1].0) {
            return Ok(false);
        }
        if elem.dynamic()
            && let Some(Stmt::TupleDecl { value: Value { value: Expr::Call {
                target: Target::Builtin(Builtin::Call), args, .. }, .. }, .. }) = tail.first()
            && analysis::local(&args[2]) == Some(id)
            && self.stream_batch(scope, prefix, body, &tail, &plan, selector)?
        {
            return Ok(true);
        }
        let mark = self.a.checkpoint();
        let width = plan.len()?;
        let (start, count) = self.pack_records(scope, steps, at, plan, width)?;
        let ptr = self.a.pack_payload(start, count, width, elem.dynamic(), selector);
        self.consume_packed(scope, mark, ptr, id, &tail)?;
        Ok(true)
    }

    fn pack_records(
        &self, scope: &Scope, mut steps: Block, at: usize, plan: Layout<'_>, width: u32,
    ) -> Result<(Reg, Reg)> {
        let a = &self.a;
        let start = a.copy(HP);
        let count = a.num(0);
        let head = a.label();
        let end = a.label();
        let mut inner = scope.clone();
        inner.jumps = Some((head, end));
        a.mark(head);
        for stmt in &steps[..at] {
            if !self.projected_statement(&mut inner, stmt)? {
                self.statement(&mut inner, stmt)?;
            }
        }
        plan.emit(self, &inner, 0)?;
        a.bump(width);
        a.dup(count, 32);
        a.push_word(1);
        a.op(ADD);
        a.store(count);
        self.block(&inner, &steps.split_off(at))?;
        a.jump(head);
        a.mark(end);
        Ok((start, count))
    }
}

impl Asm {
    fn pack_payload(
        &self, start: Reg, count: Reg, width: u32, dynamic: bool, selector: Option<[u8; 4]>,
    ) -> Reg {
        let data_size = self.bin(HP, SUB, start);
        let ptr = self.copy(HP);
        let header = if selector.is_some() { 68 } else { 64 };
        let offsets = dynamic.then(|| self.scale(count, true));
        let payload = offsets.map_or(data_size, |n| self.bin(data_size, ADD, n));
        self.dup(payload, 32);
        self.push_word(header);
        self.op(ADD);
        if let Some(sig) = selector { self.push(&sig); }
        self.push_word(32);
        self.dup(count, 32);
        self.bump(32 + header);
        if let Some(offset) = offsets {
            self.pack_offsets(offset, data_size, width);
        }
        self.append_mem(start, data_size);
        ptr
    }

    fn pack_offsets(&self, offset: Reg, data_size: Reg, width: u32) {
        let stop = self.bin(offset, ADD, data_size);
        let next = self.label();
        let done = self.label();
        self.mark(next);
        self.dup(offset, 32);
        self.dup(stop, 32);
        self.op(EQ);
        self.branch_top(done);
        self.append(offset, 32);
        self.dup(offset, 32);
        self.push_word(width);
        self.op(ADD);
        self.store(offset);
        self.jump(next);
        self.mark(done);
    }
}

enum Destination<'a> {
    Exit(u8),
    Bytes(Local, &'a Block),
}

struct VariableRecord<'a> {
    fields: &'a [Value],
    bytes: usize,
    multiple: bool,
    source: Local,
    from: &'a Value,
    len: &'a Value,
    checked: bool,
    selector: Option<[u8; 4]>,
    destination: Destination<'a>,
    guard: Option<&'a Value>,
    native: Option<(&'a Value, u8)>,
    rest: &'a [Stmt],
}

fn exit(stmt: &Stmt) -> Option<(&Value, u8)> {
    match stmt {
        Stmt::Halt(Some(value)) => Some((value, RETURN)),
        Stmt::Revert(Some(value)) => Some((value, REVERT)),
        _ => None,
    }
}

impl<'a> VariableRecord<'a> {
    fn parse(fields: &'a [Value], rest: &'a [Stmt], id: Local) -> Option<Self> {
        let (first, mut rest) = rest.split_first()?;
        let mut guard = None;
        let mut native = None;
        let (value, op) = if let Stmt::If { condition, then_body, else_branch: None } = first {
            if references(condition, id) || !expressions::stackable(condition) { return None; }
            guard = Some(condition);
            let [stmt] = then_body.as_slice() else { return None };
            if let [Stmt::If { condition, then_body, else_branch: None }, after @ ..] = rest
                && let [other] = then_body.as_slice()
                && let Some((array, opcode)) = exit(other)
                && analysis::local(array) == Some(id)
                && expressions::stackable(condition) && !references(condition, id)
            {
                native = Some((condition, opcode));
                rest = after;
            }
            exit(stmt)?
        } else if let Stmt::Decl { binding, value } = first {
            let (result, op) = exit(rest.first()?)?;
            if analysis::local(result) != Some(*binding) { return None; }
            (value, op)
        } else {
            exit(first)?
        };
        if analysis::escapes(rest, &[id]) { return None; }
        let Expr::Call { target: Target::Encode { slots, selector }, args, .. } = &value.value else { return None };
        let [Slot::Array(elem, None)] = slots.as_slice() else { return None };
        let Slot::Tuple(slots) = elem.as_ref() else { return None };
        if analysis::local(&args[0]) != Some(id) { return None; }
        let mut plan = Self::from_fields(fields, slots, *selector, Destination::Exit(op))?;
        plan.guard = guard;
        plan.native = native;
        plan.rest = rest;
        Some(plan)
    }

    fn from_fields(fields: &'a [Value], slots: &[Slot], selector: Option<[u8; 4]>,
                   destination: Destination<'a>) -> Option<Self> {
        if slots.len() != fields.len() { return None; }
        let mut tail = None;
        let mut multiple = false;
        for (i, (slot, field)) in slots.iter().zip(fields).enumerate() {
            match slot {
                Slot::Bytes | Slot::String => {
                    let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &field.value
                        else { return None };
                    let [base, from, len] = args.as_slice() else { return None };
                    if base.ty != Ty::Bytes || analysis::local(base).is_none()
                        || !expressions::stackable(from) || !expressions::stackable(len) { return None; }
                    multiple |= tail.replace(i).is_some();
                }
                Slot::Uint(bits) if expressions::stackable(field) && fits_unsigned(field, *bits) => (),
                Slot::Uint(256) | Slot::Int(256) | Slot::Address | Slot::Bool
                    if expressions::stackable(field) => (),
                _ => return None,
            }
        }
        let bytes = tail?;
        let Expr::Call { target: Target::Builtin(Builtin::Slice), args, checks } = &fields[bytes].value
            else { return None };
        let [base, from, len] = args.as_slice() else { return None };
        if base.ty != Ty::Bytes || !expressions::stackable(from) || !expressions::stackable(len) {
            return None;
        }
        Some(Self {
            fields, bytes, multiple, source: analysis::local(base)?, from, len,
            checked: !matches!(checks, Checks::Proven), selector, destination,
            guard: None, native: None, rest: &[],
        })
    }
}

fn fits_unsigned(value: &Value, bits: u32) -> bool {
    let fits = |v: &Value| literal(v).is_some_and(|bytes|
        bytes.len() == 32 && bytes[..32 - bits as usize / 8].iter().all(|b| *b == 0));
    fits(value) || matches!(&value.value, Expr::Binary { op: Token::BitAnd, left, right, .. }
        if fits(left) || fits(right))
}

fn batch_count(prefix: &[Stmt], steps: &[Stmt]) -> Option<Local> {
    let [Stmt::If { condition, then_body, else_branch: None }, body @ ..] = steps else { return None };
    if !matches!(then_body.as_slice(), [Stmt::Break]) { return None; }
    let Expr::Binary { op: Token::EqEq | Token::Ge, left, right, .. } = &condition.value else { return None };
    let index = analysis::local(left)?;
    let count = analysis::local(right)?;
    if left.ty != Ty::Uint || index == count { return None; }
    let Stmt::Decl { binding, value } = prefix.last()? else { return None };
    if *binding != index || literal(value).and_then(number) != Some(0) { return None; }
    let mut advanced = false;
    for stmt in body {
        match stmt {
            Stmt::Decl { value, .. } if expressions::stackable(value) => (),
            Stmt::Assign { target, value } if !advanced && analysis::local(target) == Some(index) => {
                let Expr::Binary { op: Token::Plus, left, right, .. } = &value.value else { return None };
                if analysis::local(left) != Some(index) || literal(right).and_then(number) != Some(1) {
                    return None;
                }
                advanced = true;
            }
            _ => return None,
        }
    }
    advanced.then_some(count)
}

struct Table {
    output: Reg,
    base: Reg,
    next: Reg,
}

impl Asm {
    fn record_padding(&self, len: Reg) -> Reg {
        self.push_word(0);
        self.dup(len, 32);
        self.op(SUB);
        self.push_word(31);
        self.op(AND);
        self.take()
    }

    fn emit_record_tail(&self, ptr: Reg, len: Reg, padding: Reg, zero: Reg) {
        self.dup(len, 32);
        self.dup(ptr, 4);
        self.dup(len, 4);
        self.op(DUP);
        self.push(&zero.to_be_bytes());
        self.dup(padding, 4);
        self.op(DUP);
    }

    fn exit_empty_batch(&self, count: Reg, header: u32, selector: Option<[u8; 4]>, op: u8) {
        let nonempty = self.label();
        self.push_word(0);
        self.dup(count, 32);
        self.op(LT);
        self.branch_top(nonempty);
        self.push(&header.to_le_bytes());
        if let Some(sig) = selector { self.push(&sig); }
        self.push_word(32);
        self.push_word(0);
        self.dup(HP, 4);
        self.push(&(header + 4).to_be_bytes());
        self.op(op);
        self.mark(nonempty);
    }

    fn exit_single_slice(
        &self, count: Reg, base: Reg, current: Reg, len: Reg,
        header: u32, selector: Option<[u8; 4]>, op: u8,
    ) {
        let many = self.label();
        self.push_word(1);
        self.dup(count, 32);
        self.op(LT);
        self.branch_top(many);
        let single = self.checkpoint();
        self.check_slice(base, Some(current), len);
        self.dup(base, 32);
        self.push_word(32);
        self.op(ADD);
        self.dup(current, 32);
        self.op(ADD);
        let data = self.take();
        self.dup(len, 32);
        self.round_row(160);
        if selector.is_some() { self.push_word(4); self.op(ADD); }
        let size = self.take();
        let total = self.add(size, 4);
        self.dup(size, 32);
        self.push_word(header + 128);
        self.op(SUB);
        self.dup(len, 32);
        self.op(SUB);
        let pad = self.take();
        self.push_length(size);
        if let Some(sig) = selector { self.push(&sig); }
        self.push(&[word(32), word(1), word(32)].concat());
        self.dup(current, 32);
        self.push_word(64);
        self.dup(len, 32);
        self.dup(data, 4);
        self.dup(len, 4);
        self.op(DUP);
        self.push(&count.to_be_bytes());
        self.dup(pad, 4);
        self.op(DUP);
        self.dup(HP, 4);
        self.dup(total, 4);
        self.op(op);
        self.release(single, &[]);
        self.mark(many);
    }

    fn checked_slice_end(&self, current: Reg, base: Reg, count: Reg, len: Reg) -> Reg {
        self.dup(current, 32);
        self.load_word(base);
        self.push_word(1);
        self.op(ADD);
        self.op(LT);
        self.require_top();
        self.dup(count, 32);
        self.load_word(base);
        self.dup(current, 32);
        self.op(SUB);
        self.push_word(2);
        self.op(ADD);
        self.op(LT);
        self.require_top();
        let end = self.bin(current, ADD, count);
        self.dup(len, 32);
        self.load_word(base);
        self.push_word(2);
        self.op(ADD);
        self.dup(end, 32);
        self.op(SUB);
        self.op(LT);
        self.require_top();
        end
    }

    fn write_record_offset(&self, table: &Table) {
        self.dup(HP, 32);
        self.dup(table.base, 32);
        self.op(SUB);
        self.dup(table.next, 4);
        self.push(&32u32.to_be_bytes());
        self.op(SWAP);
        self.pop_top(32);
        self.dup(table.next, 32);
        self.push_word(32);
        self.op(ADD);
        self.store(table.next);
    }
}

impl Generator<'_> {
    fn consecutive_slices(&self, scope: &Scope, steps: &[Stmt], at: usize,
                          plan: &VariableRecord<'_>, count: Local) -> bool {
        let [_, Stmt::Assign { target, .. }] = steps else { return false };
        let [id, _] = plan.fields else { return false };
        let Destination::Exit(op) = plan.destination else { return false };
        if plan.multiple || plan.bytes != 1 || id.ty != Ty::Uint || !matches!(at, 1 | 2) {
            return false;
        }
        let Some(index) = analysis::local(target) else { return false };
        let Some(len) = analysis::local(plan.len).filter(|key| *key != index) else { return false };
        let seed = |v: &Value| match &v.value {
            Expr::Binary { op: Token::Plus, left, right, .. } => {
                let x = analysis::local(left)?;
                let y = analysis::local(right)?;
                if x == index && y != index { Some(y) }
                else if y == index && x != index { Some(x) }
                else { None }
            }
            _ => None,
        };
        let Some(start) = seed(id) else { return false };
        if seed(plan.from) != Some(start) { return false; }
        let a = &self.a;
        let mark = a.checkpoint();
        let count = scope.vars[&count];
        let len = scope.vars[&len];
        let base = scope.vars[&plan.source];
        let header: u32 = if plan.selector.is_some() { 68 } else { 64 };
        a.exit_empty_batch(count, header, plan.selector, op);
        let current = a.add(scope.vars[&start], (at == 2) as u32);
        a.exit_single_slice(count, base, current, len, header, plan.selector, op);
        let end = a.checked_slice_end(current, base, count, len);
        let bias = a.add(base, 31);
        let zero = a.num(0);
        let pad = a.record_padding(len);
        a.dup(len, 32);
        a.round_row(64);
        let stride = a.take();
        a.dup(count, 32);
        a.push_word(32);
        a.op(MUL);
        let cursor = a.take();
        a.dup(count, 32);
        a.dup(stride, 32);
        a.op(MUL);
        a.dup(cursor, 32);
        a.op(ADD);
        let stop = a.take();
        let size = a.add(stop, header);
        let total = a.add(size, 4);
        a.push_length(size);
        if let Some(sig) = plan.selector { a.push(&sig); }
        a.push_word(32);
        a.dup(count, 32);
        let offsets = a.label();
        a.mark(offsets);
        a.dup(cursor, 32);
        a.dup(stride, 32);
        a.op(ADD);
        a.pair(cursor, 32, SWAP);
        a.dup(cursor, 32);
        a.dup(stop, 32);
        a.op(LT);
        a.branch_top(offsets);
        let rows = a.label();
        a.mark(rows);
        a.dup(current, 32);
        a.push_word(1);
        a.op(ADD);
        a.pair(current, 32, SWAP);
        a.push_word(64);
        a.dup(current, 32);
        a.dup(bias, 32);
        a.op(ADD);
        a.pair(SCRATCH, 32, SWAP);
        a.push_word(0);
        a.op(AND);
        a.dup(len, 32);
        a.op(OR);
        a.dup(SCRATCH, 4);
        a.dup(len, 4);
        a.op(DUP);
        a.push(&zero.to_be_bytes());
        a.dup(pad, 4);
        a.op(DUP);
        a.dup(current, 32);
        a.dup(end, 32);
        a.op(LT);
        a.branch_top(rows);
        a.dup(HP, 4);
        a.dup(total, 4);
        a.op(op);
        a.release(mark, &[]);
        true
    }

    fn first_stride(&self, scope: &Scope, steps: &[Stmt], plan: &VariableRecord<'_>, width: u32) -> Option<Reg> {
        if !plan.multiple { return None; }
        let len = plan.fields.iter().find_map(|field| match &field.value {
            Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } => Some(&args[2]),
            _ => None,
        })?;
        let id = analysis::local(len)?;
        let &reg = scope.vars.get(&id)?;
        if analysis::any_value(steps, &|v, write| write && analysis::local(v) == Some(id)) {
            return None;
        }
        self.a.dup(reg, 32);
        self.a.round_row(width);
        Some(self.a.take())
    }

    fn variable_batch(&self, scope: &Scope, mut steps: Block, at: usize, plan: VariableRecord<'_>,
                      limit: Option<Local>) -> Result<()> {
        let a = &self.a;
        let mark = a.checkpoint();
        let width = u32::try_from(plan.fields.len())?.checked_mul(32).context("record too wide")?;
        let prefix = match plan.destination {
            Destination::Exit(_) => 4,
            Destination::Bytes(..) => 32,
        };
        let table = limit.map(|id| a.reserve_table(scope.vars[&id], plan.selector, prefix));
        let start = table.is_none().then(|| a.copy(HP));
        let first_stride = self.first_stride(scope, &steps, &plan, width);
        let count = limit.map_or_else(|| a.num(0), |id| scope.vars[&id]);
        let zero = a.num(0);
        let head = a.label();
        let end = a.label();
        let mut inner = scope.clone();
        inner.jumps = Some((head, end));
        a.mark(head);
        for stmt in &steps[..at] {
            if !self.projected_statement(&mut inner, stmt)? {
                self.statement(&mut inner, stmt)?;
            }
        }
        if let Some(table) = &table {
            a.write_record_offset(table);
        }
        self.variable_row(&inner, &plan, width, zero, first_stride)?;
        if table.is_none() {
            a.dup(count, 32);
            a.push_word(1);
            a.op(ADD);
            a.store(count);
        }
        self.block(&inner, &steps.split_off(at))?;
        a.jump(head);
        a.mark(end);
        if let Some(table) = table {
            let total = a.bin(HP, SUB, table.output);
            a.dup(total, 32);
            a.push_word(prefix);
            a.op(SUB);
            let len = a.take();
            let op = match plan.destination {
                Destination::Bytes(id, tail) => {
                    a.write(table.output, len, 32);
                    return self.consume_packed(scope, mark, table.output, id, tail);
                }
                Destination::Exit(op) => op,
            };
            a.push_length(len);
            a.dup(table.output, 4);
            a.push(&4u32.to_be_bytes());
            a.op(SWAP);
            a.pop_top(4);
            a.dup(table.output, 4);
            a.dup(total, 4);
            a.op(op);
            a.release(mark, &[]);
            return Ok(());
        }
        let start = start.context("missing variable record start")?;
        let size = a.bin(HP, SUB, start);
        let encoded = a.label();
        if let Some(condition) = plan.guard {
            self.stack(scope, condition, 1, 0)?;
            a.branch_top(encoded);
            if let Some((condition, op)) = plan.native {
                let native = a.label();
                let skip = a.label();
                self.stack(scope, condition, 1, 0)?;
                a.branch_top(native);
                a.jump(skip);
                a.mark(native);
                a.native_rows(start, count, width, plan.fields, op)?;
                a.mark(skip);
            }
            self.block(scope, &plan.rest.to_vec())?;
        }
        let done = a.label();
        if plan.guard.is_some() { a.jump(done); }
        a.mark(encoded);
        let header = if plan.selector.is_some() { 68 } else { 64 };
        a.dup(count, 32);
        a.push_word(32);
        a.op(MUL);
        let offsets = a.take();
        a.dup(size, 32);
        a.dup(offsets, 32);
        a.op(ADD);
        a.push_word(header);
        a.op(ADD);
        let len = a.take();
        let total = a.add(len, prefix);
        let scan = if plan.multiple { plan.bytes as u32 * 32 } else { width };
        let cursor = a.add(start, scan);
        let bias = a.bin(cursor, SUB, offsets);
        let stop = a.add(HP, scan);
        let output = match plan.destination {
            Destination::Exit(_) => {
                a.push_length(len);
                HP
            }
            Destination::Bytes(..) => {
                let ptr = a.copy(HP);
                a.dup(len, 32);
                ptr
            }
        };
        if let Some(sig) = plan.selector { a.push(&sig); }
        a.push_word(32);
        a.dup(count, 32);
        a.variable_offsets(cursor, bias, stop, scan, plan.multiple);
        a.dup(start, 4);
        a.dup(size, 4);
        a.op(DUP);
        match plan.destination {
            Destination::Bytes(id, tail) => {
                a.advance(total);
                a.mark(done);
                return self.consume_packed(scope, mark, output, id, tail);
            }
            Destination::Exit(op) => {
                a.dup(output, 4);
                a.dup(total, 4);
                a.op(op);
            }
        }
        a.mark(done);
        a.release(mark, &[]);
        Ok(())
    }

    fn consume_packed(&self, scope: &Scope, mark: usize, ptr: Reg, id: Local, tail: &Block) -> Result<()> {
        self.a.release(mark, &[ptr]);
        let mut packed = scope.clone();
        packed.vars.insert(id, ptr);
        self.block(&packed, tail)
    }

    fn slice_operand(&self, scope: &Scope, value: &Value) -> Result<Reg> {
        if let Some(id) = analysis::local(value) { return Ok(scope.vars[&id]); }
        self.expr(scope, value)
    }

    fn multiple_tails(
        &self, scope: &Scope, plan: &VariableRecord<'_>, width: u32, zero: Reg, first_stride: Option<Reg>,
    ) -> Result<()> {
        let a = &self.a;
        let mut tails: Vec<(Reg, Reg, Reg, Option<Reg>)> = Vec::new();
        let mut pending = 0;
        for (index, field) in plan.fields.iter().enumerate() {
            if let Expr::Call { target: Target::Builtin(Builtin::Slice), args, checks } = &field.value {
                if pending > 0 { a.bump(pending); }
                pending = 0;
                let base = scope.vars[&analysis::local(&args[0]).context("missing slice source")?];
                let from = self.slice_operand(scope, &args[1])?;
                let len = self.slice_operand(scope, &args[2])?;
                if !matches!(checks, Checks::Proven) {
                    a.check_slice(base, Some(from), len);
                }
                a.dup(base, 32);
                a.push_word(32);
                a.op(ADD);
                a.dup(from, 32);
                a.op(ADD);
                let ptr = a.take();
                let padding = a.record_padding(len);
                if tails.len() == 1 && let Some(next) = first_stride {
                    a.dup(next, 32);
                    tails.push((ptr, len, padding, Some(next)));
                } else if let Some(&(_, previous, _, offset)) = tails.last() {
                    a.dup(previous, 32);
                    a.round_row(if offset.is_none() { width } else { 0 });
                    if let Some(reg) = offset { a.dup(reg, 32); a.op(ADD); }
                    if index == plan.bytes {
                        tails.push((ptr, len, padding, None));
                    } else {
                        let next = a.take();
                        tails.push((ptr, len, padding, Some(next)));
                        a.dup(next, 32);
                    }
                } else {
                    a.push_word(width);
                    tails.push((ptr, len, padding, None));
                }
            } else {
                self.stack(scope, field, 32, pending)?;
            }
            pending += 32;
        }
        for &(data, len, padding, _) in &tails {
            a.emit_record_tail(data, len, padding, zero);
        }
        a.dup(HP, 32);
        if let Some(next) = first_stride {
            a.dup(next, 32);
            a.op(ADD);
            if pending < width {
                a.push_word(width - pending);
                a.op(SUB);
            }
        } else {
            a.push_word(pending);
            a.op(ADD);
        }
        for (_, len, _, _) in tails.into_iter().skip(usize::from(first_stride.is_some())) {
            a.dup(len, 32);
            a.round_row(0);
            a.op(ADD);
        }
        a.store(HP);
        Ok(())
    }

    fn variable_row(&self, scope: &Scope, plan: &VariableRecord<'_>, width: u32, zero: Reg, first_stride: Option<Reg>) -> Result<()> {
        let a = &self.a;
        let mark = a.checkpoint();
        if plan.multiple {
            self.multiple_tails(scope, plan, width, zero, first_stride)?;
            a.release(mark, &[]);
            return Ok(());
        }
        let base = scope.vars[&plan.source];
        let mut data = None;
        for (i, field) in plan.fields.iter().enumerate() {
            if i != plan.bytes {
                self.stack(scope, field, 32, i as u32 * 32)?;
                continue;
            }
            if i != 0 { a.bump(i as u32 * 32); }
            let from = if literal(plan.from).and_then(number) == Some(0) {
                None
            } else {
                Some(self.expr(scope, plan.from)?)
            };
            let len = self.expr(scope, plan.len)?;
            if plan.checked { a.check_slice(base, from, len); }
            a.dup(base, 32);
            a.push_word(32);
            a.op(ADD);
            if let Some(from) = from { a.dup(from, 32); a.op(ADD); }
            let ptr = a.take();
            data = Some((ptr, len, a.record_padding(len)));
            a.push_word(width);
        }
        let (ptr, len, padding) = data.context("missing record tail")?;
        a.emit_record_tail(ptr, len, padding, zero);
        a.dup(HP, 32);
        a.dup(len, 32);
        a.round_row(width - plan.bytes as u32 * 32);
        a.op(ADD);
        a.store(HP);
        a.release(mark, &[]);
        Ok(())
    }
}

impl Asm {
    fn check_slice(&self, base: Reg, from: Option<Reg>, len: Reg) {
        if let Some(from) = from {
            self.dup(from, 32);
            self.load_word(base);
            self.push_word(1);
            self.op(ADD);
            self.op(LT);
            self.require_top();
        }
        self.dup(len, 32);
        self.load_word(base);
        if let Some(from) = from { self.dup(from, 32); self.op(SUB); }
        self.push_word(1);
        self.op(ADD);
        self.op(LT);
        self.require_top();
    }

    fn reserve_table(&self, count: Reg, selector: Option<[u8; 4]>, prefix: u32) -> Table {
        let output = self.copy(HP);
        let remaining = self.copy(count);
        self.push(&[0; 32][..prefix as usize]);
        if let Some(sig) = selector { self.push(&sig); }
        self.push_word(32);
        self.dup(count, 32);
        self.bump(prefix + if selector.is_some() { 68 } else { 64 });
        let base = self.copy(HP);
        let next = self.copy(base);
        let head = self.label();
        let done = self.label();
        self.mark(head);
        self.dup(remaining, 32);
        self.push_word(0);
        self.op(EQ);
        self.branch_top(done);
        self.dup(remaining, 32);
        self.push_word(1);
        self.op(SUB);
        self.pair(remaining, 32, SWAP);
        self.jump(head);
        self.mark(done);
        self.dup(HP, 32);
        self.dup(count, 32);
        self.push_word(32);
        self.op(MUL);
        self.op(ADD);
        self.store(HP);
        Table { output, base, next }
    }

    fn push_length(&self, len: Reg) {
        for i in 0..4 { self.pair(len + 31 - i, 1, DUP); }
    }

    fn round_row(&self, width: u32) {
        self.push_word(width + 63);
        self.op(ADD);
        let mut mask = [255; 32];
        mask[31] = 224;
        self.push(&mask);
        self.op(AND);
    }

    fn variable_offsets(&self, cursor: Reg, bias: Reg, stop: Reg, width: u32, indirect: bool) {
        let next = self.label();
        let done = self.label();
        self.dup(cursor, 32);
        self.dup(stop, 32);
        self.op(EQ);
        self.branch_top(done);
        self.mark(next);
        self.dup(cursor, 32);
        self.load_word(cursor);
        if indirect {
            self.op(ADD);
            self.push_word(width);
            self.op(SUB);
            self.pair(SCRATCH, 32, SWAP);
            self.push_word(0);
            self.op(AND);
            self.load_word(SCRATCH);
            self.op(OR);
            self.round_row(width);
            self.dup(SCRATCH, 32);
        } else {
            self.round_row(width);
        }
        self.op(ADD);
        self.pair(cursor, 32, SWAP);
        self.dup(bias, 32);
        self.op(SUB);
        self.dup(cursor, 32);
        self.dup(stop, 32);
        self.op(LT);
        self.branch_top(next);
        self.mark(done);
    }

    fn native_rows(&self, start: Reg, count: Reg, width: u32, fields: &[Value], op: u8) -> Result<()> {
        let output = self.copy(HP);
        let cursor = self.copy(start);
        let fixed = fields.iter().map(|v| values::width(&v.ty).unwrap_or(4)).sum();
        self.push_length(count);
        self.bump(4);
        self.repeat(count, |_| {
            let len = self.length(self.add(cursor, width));
            let size = self.add(len, fixed);
            let total = self.add(size, 4);
            let parts = fields.iter().enumerate().map(|(i, field)| {
                let n = values::width(&field.ty);
                let end = n.map_or(width + 32, |n| 32 * (i as u32 + 1) - n);
                (self.add(cursor, end), n)
            }).collect::<Vec<_>>();
            self.push_length(size);
            for (ptr, n) in parts {
                if let Some(n) = n { self.dup(ptr, 4); self.push(&n.to_be_bytes()); }
                else { self.push_length(len); self.dup(ptr, 4); self.dup(len, 4); }
                self.op(DUP);
            }
            self.advance(total);
            self.dup(cursor, 32);
            self.dup(len, 32);
            self.round_row(width);
            self.op(ADD);
            self.store(cursor);
            Ok(())
        })?;
        let total = self.bin(HP, SUB, output);
        self.dup(output, 4);
        self.dup(total, 4);
        self.op(op);
        Ok(())
    }
}
