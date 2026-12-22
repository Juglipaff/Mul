use super::*;

#[path = "windows.rs"]
mod windows;

pub(super) fn literal(body: &[Stmt]) -> Result<Option<Vec<u8>>> {
    let (op, value) = match body {
        [] => (RETURN, None),
        [Stmt::Halt(value)] => (RETURN, value.as_ref()),
        [Stmt::Revert(value)] => (REVERT, value.as_ref()),
        _ => return Ok(None),
    };
    let a = Asm::default();
    let size = if let Some(node) = value {
        let Expr::Constant(payload) = &node.value else { return Ok(None) };
        let len = u32::try_from(payload.len()).context("literal too large")?;
        if node.ty == Ty::Bytes {
            let size = len.checked_add(4).context("literal too large")?;
            a.push_parts(&len.to_le_bytes(), payload);
            size
        } else {
            a.push(payload);
            len
        }
    } else {
        0
    };
    a.pair(0, size, op);
    a.finish().map(Some)
}

enum Component<'a> {
    Word(usize),
    Literal(&'a [u8]),
    Bytes(Vec<usize>),
    Record(Vec<usize>),
    Rows(Option<usize>),
    Span(u32, u32),
}

#[derive(Default)]
struct RecordVersions<'a> {
    locals: HashMap<Local, usize>,
    nodes: Vec<Component<'a>>,
    words: Vec<Value>,
    copied_fields: usize,
    table: Option<LiteralTable>,
}

enum Segment<'a> {
    Prefix(u32),
    Literal(&'a [u8]),
    Word(usize, u32),
    Span(u32, u32),
}

impl<'a> RecordVersions<'a> {
    fn lookup(&self, value: &Value) -> Option<usize> {
        match &value.value {
            Expr::Local(id) => self.locals.get(id).copied(),
            Expr::Index { base, index, .. } => {
                let table = self.table.as_ref()?;
                let selected = table.selected.as_ref()?;
                if !dce::same_scalar(&selected.index, self.index_value(index)?) { return None; }
                let Component::Rows(edit) = self.nodes[self.lookup(base)?] else { return None };
                Some(edit.unwrap_or(selected.original))
            }
            Expr::Field { base, index } => {
                let Component::Record(fields) = &self.nodes[self.lookup(base)?] else { return None };
                fields.get(*index).copied()
            }
            _ => None,
        }
    }

    fn resolve_operands(&self, value: &mut Value) -> bool {
        if matches!(value.value, Expr::Local(_) | Expr::Field { .. }) {
            let Some(id) = self.lookup(value) else { return false };
            let Component::Word(word) = self.nodes[id] else { return false };
            value.value = Expr::Local(word);
            return true;
        }
        let mut valid = true;
        analysis::children(value, |v| valid &= self.resolve_operands(v));
        valid
    }

    fn capture(&mut self, value: &'a Value) -> Option<usize> {
        use crate::ir::Builtin;
        let node = match &value.value {
            Expr::Local(_) | Expr::Field { .. } | Expr::Index { .. } => return self.lookup(value),
            Expr::Call { target: Target::Constructor, args, .. } =>
                Component::Record(args.iter().map(|v| self.capture(v)).collect::<Option<_>>()?),
            Expr::Constant(data) if value.ty == Ty::Bytes => Component::Literal(data),
            Expr::Cast { value: src, .. } if value.ty == Ty::Bytes =>
                Component::Bytes(vec![self.capture(src)?]),
            Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } if value.ty == Ty::Bytes =>
                Component::Bytes(args.iter().map(|v| self.capture(v)).collect::<Option<_>>()?),
            _ => {
                let mut expression = value.clone();
                if !self.resolve_operands(&mut expression) || !mutation::scalar(&expression) {
                    return None;
                }
                self.words.push(expression);
                Component::Word(self.words.len() - 1)
            }
        };
        self.nodes.push(node);
        Some(self.nodes.len() - 1)
    }

    fn apply(&mut self, stmt: &'a Stmt) -> Option<()> {
        let (binding, version) = match stmt {
            Stmt::Decl { binding, value } => (*binding, self.capture(value)?),
            Stmt::Assign { target, value } => {
                if self.table.is_some() { self.select_row(target)?; }
                let mut next = self.capture(value)?;
                let mut cursor = target;
                while let Expr::Field { base, index } = &cursor.value {
                    let Component::Record(fields) = &self.nodes[self.lookup(base)?] else { return None };
                    self.copied_fields = self.copied_fields.checked_add(fields.len())?;
                    if self.copied_fields > 4096 { return None; }
                    let mut fields = fields.clone();
                    *fields.get_mut(*index)? = next;
                    self.nodes.push(Component::Record(fields));
                    next = self.nodes.len() - 1;
                    cursor = base;
                }
                if let Expr::Index { base, .. } = &cursor.value {
                    self.lookup(cursor)?;
                    self.nodes.push(Component::Rows(Some(next)));
                    next = self.nodes.len() - 1;
                    cursor = base;
                }
                (analysis::local(cursor)?, next)
            }
            _ => return None,
        };
        self.locals.insert(binding, version);
        Some(())
    }

    fn layout(&self, id: usize, framed: bool, depth: usize, out: &mut Vec<Segment<'a>>) -> Option<(u32, bool)> {
        if depth > 64 || out.len() >= 4096 { return None; }
        let node = &self.nodes[id];
        if let Component::Word(index) = node {
            let width = values::width(&self.words[*index].ty)?;
            out.push(Segment::Word(*index, width));
            return Some((width, false));
        }
        if let Component::Span(offset, width) = node {
            out.push(Segment::Span(*offset, *width));
            return Some((*width, false));
        }
        let header = out.len();
        if framed { out.push(Segment::Literal(&[])); }
        let record = matches!(node, Component::Record(_));
        let mut dynamic = !record;
        let mut size = 0u32;
        match node {
            Component::Literal(data) => {
                size = u32::try_from(data.len()).ok()?;
                out.push(Segment::Literal(data));
            }
            Component::Bytes(items) | Component::Record(items) => {
                for &item in items {
                    let (len, sized) = self.layout(item, record, depth + 1, out)?;
                    size = size.checked_add(len)?;
                    dynamic |= sized;
                }
            }
            Component::Rows(_) => return None,
            Component::Word(_) | Component::Span(..) => unreachable!(),
        }
        if framed && dynamic {
            out[header] = Segment::Prefix(size);
            size = size.checked_add(4)?;
        }
        (size <= 64 * 1024).then_some((size, dynamic))
    }
}

#[path = "versions.rs"]
mod versions;
use versions::LiteralTable;

impl Generator<'_> {
    fn record_exit(&self, body: &[Stmt]) -> Result<bool> {
        let Some((exit, steps)) = body.split_last() else { return Ok(false) };
        let (op, value) = match exit {
            Stmt::Halt(Some(v)) => (RETURN, v),
            Stmt::Revert(Some(v)) => (REVERT, v),
            _ => return Ok(false),
        };
        if !matches!(value.ty, Ty::Struct { .. }) || !steps.iter().any(|s|
            matches!(s, Stmt::Assign { target, .. } if matches!(target.value, Expr::Field { .. })))
        { return Ok(false); }
        let mut versions = RecordVersions::default();
        for step in steps {
            if versions.apply(step).is_none() { return Ok(false); }
        }
        let Some(root) = versions.capture(value) else { return Ok(false) };
        let mut output = Vec::new();
        let Some((size, _)) = versions.layout(root, true, 0, &mut output) else { return Ok(false) };
        let mut scope = Scope::default();
        let mut pos = 0u32;
        for (id, word) in versions.words.iter().enumerate() {
            self.stack(&scope, word, 32, pos)?;
            scope.vars.insert(id, pos);
            pos = pos.checked_add(32).context("record workspace too large")?;
        }
        for segment in output {
            match segment {
                Segment::Prefix(len) => self.a.push(&len.to_le_bytes()),
                Segment::Literal([]) => (),
                Segment::Literal(bytes) => self.a.push(bytes),
                Segment::Word(index, width) => self.a.dup(scope.vars[&index], width),
                Segment::Span(..) => unreachable!(),
            }
        }
        self.a.pair(pos, size, op);
        Ok(true)
    }

    fn conditional_bytes(&self, body: &[Stmt]) -> Result<bool> {
        let [Stmt::If { condition, then_body, else_branch: None }, fallback] = body else { return Ok(false) };
        let ([Stmt::Halt(Some(changed))], Stmt::Halt(Some(initial)))
            = (then_body.as_slice(), fallback) else { return Ok(false) };
        let Expr::Constant(data) = &initial.value else { return Ok(false) };
        let Expr::Cast { value, .. } = &changed.value else { return Ok(false) };
        if initial.ty != Ty::Bytes || changed.ty != Ty::Bytes || !expressions::stackable(value)
            || !expressions::stackable(condition) { return Ok(false); }
        let width = values::width(&value.ty).context("expected scalar")?;
        let len = u32::try_from(data.len())?;
        let a = &self.a;
        let Expr::Binary { op: Token::NotEq, left, right, .. } = &condition.value else { return Ok(false) };
        let fallback = a.label();
        if left.ty == Ty::Uint && matches!(&right.value, Expr::Constant(v) if v == &[0;32])
            && let Expr::Binary { op: Token::Shr, left: source, right: shift, .. } = &left.value
            && let Expr::Constant(amount) = &shift.value
            && amount.len() == 32 && amount[..31] == [0;31]
        {
            self.stack(&Scope::default(), source, 32, 0)?;
            let mut limit = [0;32];
            let bits = amount[31] as usize;
            limit[31 - bits / 8] = 1 << (bits % 8);
            a.push(&limit);
            a.op(LT);
        } else {
            self.stack(&Scope::default(), left, 32, 0)?;
            self.stack(&Scope::default(), right, 32, 32)?;
            a.op(EQ);
        }
        a.branch_top(fallback);
        a.push(&width.to_le_bytes());
        self.stack(&Scope::default(), value, width, 4)?;
        a.pair(0, 4 + width, RETURN);
        a.mark(fallback);
        a.push_parts(&len.to_le_bytes(), data);
        a.pair(0, len.checked_add(4).context("literal too large")?, RETURN);
        Ok(true)
    }

    fn sliced_digest(&self, body: &[Stmt]) -> Result<bool> {
        use crate::ir::Builtin;
        let [Stmt::Decl { binding, value }, exit] = body else { return Ok(false) };
        let (op, out) = match exit {
            Stmt::Halt(Some(v)) => (RETURN, v),
            Stmt::Revert(Some(v)) => (REVERT, v),
            _ => return Ok(false),
        };
        let framed = out.ty == Ty::Bytes;
        let mut digest = out;
        while let Expr::Cast { value: inner, .. } = &digest.value {
            if digest.ty != Ty::Bytes && values::width(&digest.ty) != Some(32) { return Ok(false); }
            digest = inner;
        }
        let Expr::Call { target: Target::Builtin(Builtin::Keccak), args, .. } = &digest.value
            else { return Ok(false) };
        let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &args[0].value
            else { return Ok(false) };
        let [source, start, len] = args.as_slice() else { return Ok(false) };
        let Expr::Constant(bytes) = &start.value else { return Ok(false) };
        if bytes.len() != 32 || bytes[..28] != [0; 28] || value.ty != Ty::Bytes
            || !mutation::scalar(len) || analysis::references(len, *binding) { return Ok(false); }
        let offset = u32::from_be_bytes(bytes[28..].try_into()?);
        let (pool, limit, input) = match &value.value {
            Expr::Constant(data) if offset as usize <= data.len() => {
                let suffix = &data[offset as usize..];
                (suffix, u32::try_from(suffix.len())?, 32u32)
            }
            Expr::Cast { value: word, check_width: false }
                if offset <= 32 && word.ty == Ty::Uint && dce::same_scalar(word, len) =>
                (&[][..], 32 - offset, offset),
            _ => return Ok(false),
        };
        if let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &source.value {
            let Expr::Binary { op: Token::Plus, left, right, .. } = &args[2].value else { return Ok(false) };
            if analysis::local(&args[0]) != Some(*binding) || !matches!(&args[1].value,
                Expr::Constant(n) if n == &[0; 32]) || !dce::same_scalar(left, len)
                || !dce::same_scalar(right, start) { return Ok(false); }
        } else if analysis::local(source) != Some(*binding) {
            return Ok(false);
        }
        let a = &self.a;
        let result = u32::try_from(pool.len())?.checked_add(32).context("literal too large")?;
        self.stack(&Scope::default(), len, 32, 0)?;
        a.dup(0, 32);
        a.push_word(limit + 1);
        a.op(LT);
        a.require_top();
        if !pool.is_empty() { a.push(pool); }
        if framed { a.push(&32u32.to_le_bytes()); }
        a.push(&input.to_be_bytes());
        a.dup(0, 4);
        a.op(SHA3);
        a.pair(result, if framed { 36 } else { 32 }, op);
        Ok(true)
    }

    pub(super) fn direct_exit(&self, body: &[Stmt]) -> Result<bool> {
        if self.conditional_bytes(body)? || self.sliced_digest(body)? || self.record_exit(body)?
            || self.window_exit(body)?
        {
            return Ok(true);
        }
        let (op, value) = match body {
            [Stmt::Halt(Some(v))] => (RETURN, v),
            [Stmt::Revert(Some(v))] => (REVERT, v),
            _ => return Ok(false),
        };
        self.stack_exit(&Scope::default(), value, op)
    }

    pub(super) fn emit_exit(&self, scope: &Scope, value: Option<&Value>, op: u8) -> Result<()> {
        let a = &self.a;
        let Some(value) = value else {
            a.pair(0, 0, op);
            return Ok(());
        };
        if self.stack_exit(scope, value, op)? { return Ok(()); }
        let framed = value.ty == Ty::Bytes;
        if framed && let Expr::Constant(bytes) = &value.value {
            let len = u32::try_from(bytes.len())?;
            let total = len.checked_add(4).context("literal too large")?;
            a.push_parts(&len.to_le_bytes(), bytes);
            a.dup(HP, 4);
            a.push(&total.to_be_bytes());
            a.op(op);
            return Ok(());
        }
        let digest = match &value.value {
            Expr::Cast { value: inner, .. } if values::width(&value.ty) == Some(32) => inner.as_ref(),
            Expr::Cast { value: word, .. } if framed && values::width(&word.ty) == Some(32) => {
                if let Expr::Cast { value: inner, .. } = &word.value { inner.as_ref() } else { value }
            }
            _ => value,
        };
        if let Expr::Call { target: Target::Builtin(crate::ir::Builtin::Keccak), args, .. } = &digest.value {
            let (ptr, len) = self.hash_range(scope, &args[0])?;
            if framed { a.push(&32u32.to_le_bytes()); }
            a.dup(ptr, 4);
            a.dup(len, 4);
            a.op(SHA3);
            a.dup(HP, 4);
            a.push(&(if framed { 36u32 } else { 32u32 }).to_be_bytes());
            a.op(op);
            return Ok(());
        }
        if let Some(width) = values::width(&value.ty) {
            let reg = self.expr(scope, value)?;
            a.pair(reg + 32 - width, width, op);
            return Ok(());
        }
        let result = self.read_operand(scope, value)?;
        let flat = matches!(&value.ty, Ty::Array(inner, None) if values::width(inner) == Some(32));
        let (ptr, size) = if value.ty == Ty::Bytes || flat {
            a.sequence_range(result, flat)
        } else {
            let start = a.copy(HP);
            self.serialize(result, &value.ty)?;
            (start, a.bin(HP, SUB, start))
        };
        a.dup(ptr, 4);
        a.dup(size, 4);
        a.op(op);
        Ok(())
    }

    fn stack_exit(&self, scope: &Scope, value: &Value, op: u8) -> Result<bool> {
        let a = &self.a;
        let width = if let Some(payload) = abi_fold::layout(value) {
            let len = payload.len()?;
            let size = len.checked_add(4).context("ABI result too large")?;
            a.push(&len.to_le_bytes());
            payload.emit(self, scope, 4)?;
            size
        } else if let Some(width) = values::width(&value.ty) {
            if !expressions::stackable(value) { return Ok(false); }
            self.stack(scope, value, width, 0)?;
            width
        } else {
            let mut fields = Vec::new();
            if !native_fields(value, &mut fields) { return Ok(false); }
            let mut depth = 0u32;
            for (field, size) in fields {
                self.stack(scope, field, size, depth)?;
                depth = depth.checked_add(size).context("native result too large")?;
            }
            depth
        };
        if a.top() == 0 {
            a.pair(0, width, op);
        } else {
            a.dup(HP, 4);
            a.push(&width.to_be_bytes());
            a.op(op);
        }
        Ok(true)
    }
}

fn native_fields<'a>(value: &'a Value, fields: &mut Vec<(&'a Value, u32)>) -> bool {
    match &value.value {
        Expr::Call { target: Target::Constructor, args, .. } =>
            args.iter().all(|v| native_fields(v, fields)),
        Expr::Array(items) if !items.is_empty() && matches!(value.ty, Ty::Array(_, Some(_))) =>
            items.iter().all(|v| native_fields(v, fields)),
        _ => {
            let Some(size) = values::width(&value.ty) else { return false };
            if !expressions::stackable(value) { return false; }
            fields.push((value, size));
            true
        }
    }
}

impl Asm {
    fn sequence_range(&self, result: Reg, words: bool) -> (Reg, Reg) {
        let count = self.length(result);
        self.framed_range(result, count, words)
    }

    pub(super) fn framed_range(&self, result: Reg, count: Reg, words: bool) -> (Reg, Reg) {
        let start = self.reg();
        let total = self.reg();
        self.dup(result, 32);
        self.push_word(28);
        self.op(ADD);
        self.pair(start, 32, SWAP);
        for i in 0..4 { self.pair(count + 31 - i, 1, DUP); }
        self.dup(start, 4);
        self.push(&4u32.to_be_bytes());
        self.op(SWAP);
        self.dup(count, 32);
        if words {
            self.push_word(32);
            self.op(MUL);
        }
        self.push_word(4);
        self.op(ADD);
        self.pair(total, 32, SWAP);
        (start, total)
    }
}
