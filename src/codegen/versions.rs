use super::*;

pub(super) struct LiteralTable {
    rows: Vec<usize>,
    data: Vec<u8>,
    offsets: Vec<u32>,
    selected: Option<Selection>,
}

struct Selection {
    index: Value,
    dynamic: bool,
    stride: u32,
}

fn constant_index(index: &Value) -> Option<usize> {
    let Expr::Constant(bytes) = &index.value else { return None };
    if bytes.len() != 32 || bytes[..28] != [0; 28] { return None; }
    Some(u32::from_be_bytes(bytes[28..].try_into().ok()?) as usize)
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
        self.nodes.push(Component::Rows(BTreeMap::new()));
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

    fn index_value<'s>(&'s self, value: &'s Value) -> Option<&'s Value> {
        let value = if let Expr::Local(id) = value.value {
            let Component::Word(word) = self.nodes[*self.locals.get(&id)?] else { return None };
            &self.words[word]
        } else { value };
        independent(value).then_some(value)
    }

    pub(super) fn row_slot(&self, index: &Value) -> Option<(usize, usize)> {
        let table = self.table.as_ref()?;
        let selected = table.selected.as_ref()?;
        let index = self.index_value(index)?;
        let slot = if selected.dynamic {
            if !dce::same_scalar(&selected.index, index) { return None; }
            0
        } else {
            constant_index(index)?
        };
        Some((slot, *table.rows.get(slot)?))
    }

    pub(super) fn select_row(&mut self, target: &Value) -> Option<()> {
        let mut cursor = target;
        while let Expr::Field { base, .. } = &cursor.value { cursor = base; }
        let Expr::Index { index, .. } = &cursor.value else { return Some(()) };
        if self.table.as_ref()?.selected.is_some() { return Some(()); }
        let index = self.index_value(index)?.clone();
        let mut table = self.table.take()?;
        let dynamic = constant_index(&index).is_none();
        let stride = table.offsets[1] - table.offsets[0];
        if dynamic {
            let mut width = 0;
            self.common_row(&table.rows, &mut width)?;
            if width != stride || !table.offsets.windows(2).all(|w| w[1] - w[0] == stride) {
                return None;
            }
        }
        table.selected = Some(Selection { index, dynamic, stride });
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

enum Piece<'a> {
    Table(u32, u32),
    Previous(u32, u32),
    Fields(Vec<Segment<'a>>),
    BeforeIndex,
    AfterIndex,
}

#[derive(Default)]
struct Output<'a> {
    pieces: Vec<Piece<'a>>,
    previous: HashMap<usize, (u32, u32)>,
    size: u32,
    segments: usize,
}

impl<'a> Output<'a> {
    fn unchanged(&mut self, start: u32, end: u32) {
        if end > start {
            self.pieces.push(Piece::Table(start, end - start));
            self.size += end - start;
        }
    }

    fn append(
        &mut self, versions: &RecordVersions<'a>, table: &LiteralTable,
        selection: &Selection, edits: &BTreeMap<usize, usize>,
    ) -> Option<()> {
        let mut cursor = 0;
        for (&slot, &id) in edits {
            let start = table.offsets[slot];
            let end = table.offsets[slot + 1];
            if selection.dynamic {
                self.pieces.push(Piece::BeforeIndex);
            } else {
                self.unchanged(cursor, start);
            }
            if let Some(&(at, len)) = self.previous.get(&id) {
                self.pieces.push(Piece::Previous(at, len));
                self.size += len;
            } else {
                let mut fields = Vec::new();
                let (len, _) = versions.layout(id, true, 0, &mut fields)?;
                self.segments += fields.len();
                if self.segments > 4096 { return None; }
                if !selection.dynamic {
                    self.previous.insert(id, (self.size, len));
                }
                self.pieces.push(Piece::Fields(fields));
                self.size += len;
            }
            if selection.dynamic {
                self.pieces.push(Piece::AfterIndex);
                self.size += table.data.len() as u32 - selection.stride;
                return Some(());
            }
            cursor = end;
        }
        self.unchanged(cursor, table.data.len() as u32);
        Some(())
    }
}

struct SerializedVersions<'a> {
    table: LiteralTable,
    selection: Selection,
    words: Vec<Value>,
    pieces: Vec<Piece<'a>>,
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
        let mut result = Output::default();
        for output in outputs {
            let Component::Rows(edits) = &versions.nodes[versions.lookup(output)?] else { return None };
            result.append(&versions, &table, &selection, edits)?;
            if result.size > 256 * 1024 { return None; }
        }
        Some(Self { table, selection, words: versions.words, pieces: result.pieces,
            size: result.size, framed: matches!(value.ty, Ty::Struct { .. }), op })
    }

    fn operands(&self) -> Vec<usize> {
        let mut used = vec![false; self.words.len()];
        let dependencies = |i: usize, used: &mut [bool]| {
            analysis::visit(&self.words[i], &mut |expr| {
                if let Expr::Local(id) = expr { used[*id] = true; }
            });
        };
        for piece in &self.pieces {
            if let Piece::Fields(fields) = piece {
                for segment in fields {
                    if let Segment::Word(id, _) = segment { dependencies(*id, &mut used); }
                }
            }
        }
        for id in (0..used.len()).rev() {
            if used[id] { dependencies(id, &mut used); }
        }
        used.iter().enumerate().filter_map(|(id, &live)| live.then_some(id)).collect()
    }
}

impl Generator<'_> {
    pub(in crate::codegen) fn versioned_exit(&self, program: &Program) -> Result<bool> {
        let Some(plan) = SerializedVersions::plan(program) else { return Ok(false) };
        let a = &self.a;
        let mut scope = Scope::default();
        let table = &plan.table;
        let size = table.data.len() as u32;
        let selected = &plan.selection;
        let operands = plan.operands();
        let workspace = if selected.dynamic { 96 } else { 0 };
        let base = workspace + 32 * u32::try_from(operands.len())?;
        if selected.dynamic {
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
        for (slot, id) in operands.into_iter().enumerate() {
            let pos = workspace + 32 * slot as u32;
            self.stack(&scope, &plan.words[id], 32, pos)?;
            scope.vars.insert(id, pos);
        }
        a.push(&table.data);
        let mut start = base + size;
        let span = start + 32;
        if plan.pieces.iter().any(|piece| matches!(piece, Piece::Fields(fields)
            if fields.iter().any(|s| matches!(s, Segment::Span(..))))) {
            a.dup(0, 32);
            a.push_word(base);
            a.op(ADD);
            a.dup(start, 4);
            a.push(&selected.stride.to_be_bytes());
            a.op(DUP);
            start = span + selected.stride;
        }
        if plan.framed { a.push(&plan.size.to_le_bytes()); }
        let payload = start + if plan.framed { 4 } else { 0 };
        for piece in plan.pieces {
            match piece {
                Piece::Table(off, len) => a.pair(base + off, len, DUP),
                Piece::Previous(off, len) => a.pair(payload + off, len, DUP),
                Piece::BeforeIndex => {
                    a.push(&base.to_be_bytes());
                    a.dup(0, 4);
                    a.op(DUP);
                }
                Piece::AfterIndex => {
                    a.dup(32, 4);
                    a.dup(64, 4);
                    a.op(DUP);
                }
                Piece::Fields(fields) => for segment in fields {
                    match segment {
                        Segment::Prefix(len) => a.push(&len.to_le_bytes()),
                        Segment::Literal([]) => (),
                        Segment::Literal(bytes) => a.push(bytes),
                        Segment::Word(id, width) => match scope.vars.get(&id) {
                            Some(&reg) => a.dup(reg, width),
                            None => self.stack(&scope, &plan.words[id], width, 0)?,
                        },
                        Segment::Span(off, length) => a.pair(span + off, length, DUP),
                    }
                },
            }
        }
        a.pair(start, plan.size + if plan.framed { 4 } else { 0 }, plan.op);
        Ok(true)
    }
}
