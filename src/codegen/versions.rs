use super::*;

pub(super) struct LiteralTable {
    rows: Vec<usize>,
    data: Vec<u8>,
    offsets: Vec<u32>,
    pub(super) selected: Option<Selection>,
}

pub(super) struct Selection {
    pub(super) index: Value,
    pub(super) original: usize,
    position: Option<usize>,
    stride: u32,
}

fn independent(value: &Value) -> bool {
    let mut closed = true;
    analysis::visit(value, &mut |node| closed &= !matches!(node, Expr::Local(_)));
    closed && mutation::scalar(value)
}

impl<'a> RecordVersions<'a> {
    fn literal_table(&mut self, binding: Local, items: &'a [Value]) -> Option<()> {
        if self.table.is_some() || items.is_empty() || items.len() > 1024 { return None; }
        let mut data = (items.len() as u32).to_le_bytes().to_vec();
        let mut offsets = vec![4];
        let mut rows = Vec::new();
        for item in items {
            let mut literal = true;
            analysis::visit(item, &mut |node| literal &= matches!(node,
                Expr::Constant(_) | Expr::Call { target: Target::Constructor, .. }));
            if !literal { return None; }
            let row = self.capture(item)?;
            let mut segments = Vec::new();
            let (size, _) = self.layout(row, true, 0, &mut segments)?;
            if data.len() + size as usize > 64 * 1024 { return None; }
            for segment in segments {
                match segment {
                    Segment::Literal(bytes) => data.extend_from_slice(bytes),
                    Segment::Prefix(n) => data.extend(n.to_le_bytes()),
                    Segment::Word(id, _) => {
                        let Expr::Constant(bytes) = &self.words[id].value else { return None };
                        data.extend_from_slice(bytes);
                    }
                    Segment::Span(..) => return None,
                }
            }
            rows.push(row);
            offsets.push(data.len() as u32);
        }
        self.table = Some(LiteralTable { data, rows, offsets, selected: None });
        self.locals.insert(binding, self.nodes.len());
        self.nodes.push(Component::Rows(None));
        Some(())
    }

    fn common_row(&mut self, ids: &[usize], offset: &mut u32) -> Option<()> {
        let first = ids[0];
        let (width, dynamic) = self.layout(first, true, 0, &mut Vec::new())?;
        if dynamic { *offset += 4; }
        if let Component::Record(fields) = &self.nodes[first] {
            for index in 0..fields.len() {
                let children = ids.iter().map(|&id| {
                    let Component::Record(items) = &self.nodes[id] else { return None };
                    items.get(index).copied()
                }).collect::<Option<Vec<_>>>()?;
                self.common_row(&children, offset)?;
            }
            return Some(());
        }
        let unequal = match self.nodes[first] {
            Component::Literal(bytes) => {
                let mut varies = false;
                for &id in ids {
                    let Component::Literal(other) = self.nodes[id] else { return None };
                    if other.len() != bytes.len() { return None; }
                    varies |= other != bytes;
                }
                varies
            }
            Component::Word(value) => ids.iter().any(|&id| !matches!(self.nodes[id],
                Component::Word(other) if dce::same_scalar(&self.words[value], &self.words[other]))),
            _ => return None,
        };
        let payload = if dynamic { width - 4 } else { width };
        if unequal {
            let span = Component::Span(*offset, payload);
            self.nodes[first] = if dynamic {
                self.nodes.push(span);
                Component::Bytes(vec![self.nodes.len() - 1])
            } else { span };
        }
        *offset += payload;
        Some(())
    }

    pub(super) fn index_value<'s>(&'s self, value: &'s Value) -> Option<&'s Value> {
        let value = if let Expr::Local(id) = value.value {
            let Component::Word(word) = self.nodes[*self.locals.get(&id)?] else { return None };
            &self.words[word]
        } else { value };
        independent(value).then_some(value)
    }

    pub(super) fn select_row(&mut self, target: &Value) -> Option<()> {
        let mut cursor = target;
        while let Expr::Field { base, .. } = &cursor.value { cursor = base; }
        let Expr::Index { index, .. } = &cursor.value else { return Some(()) };
        if self.table.as_ref()?.selected.is_some() { return Some(()); }
        let index = self.index_value(index)?.clone();
        let mut table = self.table.take()?;
        let position = match &index.value {
            Expr::Constant(bytes) if bytes.len() == 32 && bytes[..28] == [0; 28] =>
                Some(u32::from_be_bytes(bytes[28..].try_into().ok()?) as usize),
            _ => None,
        };
        let slot = position.unwrap_or(0);
        let original = *table.rows.get(slot)?;
        let stride = table.offsets[slot + 1] - table.offsets[slot];
        if position.is_none() {
            let mut width = 0;
            self.common_row(&table.rows, &mut width)?;
            if width != stride || !table.offsets.windows(2).all(|w| w[1] - w[0] == stride) {
                return None;
            }
        }
        table.selected = Some(Selection { index, original, position, stride });
        self.table = Some(table);
        Some(())
    }

    fn table_step(&mut self, program: &'a Program, stmt: &'a Stmt) -> Option<()> {
        let (binding, value) = match stmt {
            Stmt::Decl { binding, value } => (*binding, value),
            Stmt::Assign { target, value } if analysis::local(target).is_some() =>
                (analysis::local(target)?, value),
            _ => return self.apply(stmt),
        };
        match &value.value {
            Expr::Array(items) if matches!(value.ty, Ty::Array(_, None)) =>
                self.literal_table(binding, items),
            Expr::Call { target: Target::Function(id), args, .. } => {
                let f = program.functions.iter().find(|f| f.id == *id)?;
                let [body @ .., Stmt::Return(results)] = f.body.as_slice() else { return None };
                let [result] = results.as_slice() else { return None };
                let mut params = HashMap::new();
                for (&param, arg) in f.params.iter().zip(args) {
                    params.insert(param, self.capture(arg)?);
                }
                let locals = std::mem::replace(&mut self.locals, params);
                for step in body { self.apply(step)?; }
                let returned = self.capture(result)?;
                self.locals = locals;
                self.locals.insert(binding, returned);
                Some(())
            }
            _ => self.apply(stmt),
        }
    }
}

struct SerializedVersions<'a> {
    table: LiteralTable,
    selection: Selection,
    words: Vec<Value>,
    parts: Vec<Option<Vec<Segment<'a>>>>,
    size: u32,
    framed: bool,
    op: u8,
}

impl<'a> SerializedVersions<'a> {
    fn plan(program: &'a Program) -> Option<Self> {
        let (exit, steps) = program.body.split_last()?;
        let (op, value) = match exit {
            Stmt::Halt(Some(v)) => (RETURN, v),
            Stmt::Revert(Some(v)) => (REVERT, v),
            _ => return None,
        };
        let outputs = match &value.value {
            Expr::Call { target: Target::Constructor, args, .. } => args.as_slice(),
            _ => std::slice::from_ref(value),
        };
        if outputs.is_empty() || !outputs.iter().all(|v| matches!(v.ty, Ty::Array(_, None))) {
            return None;
        }
        let mut versions = RecordVersions::default();
        for step in steps {
            versions.table_step(program, step)?;
            if versions.nodes.len() > 8192 { return None; }
        }
        let mut table = versions.table.take()?;
        let selection = table.selected.take()?;
        let mut size = 0u32;
        let mut parts = Vec::new();
        let mut segments = 0;
        for output in outputs {
            let Component::Rows(row) = versions.nodes[versions.lookup(output)?] else { return None };
            size = size.checked_add(table.data.len() as u32)?;
            if let Some(id) = row {
                let mut out = Vec::new();
                let (len, _) = versions.layout(id, true, 0, &mut out)?;
                size = size.checked_sub(selection.stride)?.checked_add(len)?;
                segments += out.len();
                if segments > 4096 || out.iter().any(|s|
                    matches!(s, Segment::Word(i, _) if !independent(&versions.words[*i]))) {
                    return None;
                }
                parts.push(Some(out));
            } else {
                parts.push(None);
            }
            if size > 256 * 1024 { return None; }
        }
        Some(Self { table, selection, words: versions.words, parts, size,
            framed: matches!(value.ty, Ty::Struct { .. }), op })
    }
}

impl Generator<'_> {
    pub(in crate::codegen) fn versioned_exit(&self, program: &Program) -> Result<bool> {
        let Some(plan) = SerializedVersions::plan(program) else { return Ok(false) };
        let a = &self.a;
        let scope = Scope::default();
        let table = &plan.table;
        let size = table.data.len() as u32;
        let selected = &plan.selection;
        let dynamic = selected.position.is_none();
        let base = if dynamic { 96 } else { 0 };
        if dynamic {
            self.stack(&scope, &selected.index, 32, 0)?;
            a.dup(0, 32);
            a.push_word(table.rows.len() as u32);
            a.op(LT);
            a.require_top();
            a.push_word(selected.stride);
            a.op(MUL);
            a.push_word(4);
            a.op(ADD);
            a.dup(0, 32);
            a.push_word(base + selected.stride);
            a.op(ADD);
            a.push_word(base + size);
            a.dup(32, 32);
            a.op(SUB);
        }
        a.push(&table.data);
        let mut start = base + size;
        let span = start + 32;
        if plan.parts.iter().flatten().flatten().any(|s| matches!(s, Segment::Span(..))) {
            a.dup(0, 32);
            a.push_word(base);
            a.op(ADD);
            a.dup(start, 4);
            a.push(&selected.stride.to_be_bytes());
            a.op(DUP);
            start = span + selected.stride;
        }
        if plan.framed { a.push(&plan.size.to_le_bytes()); }
        for part in plan.parts {
            let Some(segments) = part else {
                a.pair(base, size, DUP);
                continue;
            };
            if let Some(i) = selected.position {
                a.pair(base, table.offsets[i], DUP);
            } else {
                a.push(&base.to_be_bytes());
                a.dup(0, 4);
                a.op(DUP);
            }
            for segment in segments {
                match segment {
                    Segment::Prefix(len) => a.push(&len.to_le_bytes()),
                    Segment::Literal([]) => (),
                    Segment::Literal(bytes) => a.push(bytes),
                    Segment::Word(index, width) => self.stack(&scope, &plan.words[index], width, 0)?,
                    Segment::Span(off, length) => a.pair(span + off, length, DUP),
                }
            }
            if let Some(i) = selected.position {
                let end = table.offsets[i + 1];
                if end < size { a.pair(base + end, size - end, DUP); }
            } else {
                a.dup(32, 4);
                a.dup(64, 4);
                a.op(DUP);
            }
        }
        a.pair(start, plan.size + if plan.framed { 4 } else { 0 }, plan.op);
        Ok(true)
    }
}
