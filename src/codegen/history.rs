use super::*;
use std::rc::Rc;

#[path = "bounded.rs"]
mod bounded;

const MAX_STEPS: usize = 64;
const MAX_PARTS: usize = 1024;
const MAX_BYTES: usize = 32 * 1024;

#[derive(Clone, Copy, Default, Eq, PartialEq, Ord, PartialOrd)]
struct Size {
    fixed: u32,
    spans: u32,
}

impl Size {
    fn add(&mut self, size: Size) -> Option<()> {
        self.fixed = self.fixed.checked_add(size.fixed)?;
        self.spans = self.spans.checked_add(size.spans)?;
        Some(())
    }

    fn fixed(n: u32) -> Self { Self { fixed: n, spans: 0 } }
}

#[derive(Clone)]
enum Part {
    Literal(Rc<[u8]>),
    Scalar(Rc<Value>),
    Span,
    Digest(usize),
    Header(Size),
}

impl Part {
    fn size(&self) -> Size {
        match self {
            Self::Literal(data) => Size::fixed(data.len() as u32),
            Self::Scalar(v) => Size::fixed(values::width(&v.ty).unwrap()),
            Self::Span => Size { fixed: 0, spans: 1 },
            Self::Digest(_) => Size::fixed(32),
            Self::Header(_) => Size::fixed(4),
        }
    }
}

#[derive(Clone)]
enum Object {
    Scalar(Rc<Value>),
    Bytes(Vec<Part>),
    Group { array: bool, members: Vec<Rc<Object>> },
}

impl Object {
    fn scalar(&self) -> Option<&Rc<Value>> {
        match self { Self::Scalar(v) => Some(v), _ => None }
    }

    fn bytes(&self) -> Option<&[Part]> {
        match self { Self::Bytes(p) => Some(p), _ => None }
    }

    fn member(&self, i: usize) -> Option<Rc<Object>> {
        let Self::Group { members, .. } = self else { return None };
        members.get(i).cloned()
    }

    fn layout(&self, out: &mut Vec<Part>, depth: usize) -> Option<(Size, bool)> {
        if depth > 32 || out.len() >= MAX_PARTS { return None; }
        if let Self::Scalar(v) = self {
            let part = Part::Scalar(v.clone());
            let size = part.size();
            out.push(part);
            return Some((size, false));
        }
        let header = out.len();
        out.push(Part::Header(Size::default()));
        let mut len = Size::default();
        let mut dynamic = false;
        match self {
            Self::Bytes(parts) => {
                dynamic = true;
                for part in parts { len.add(part.size())?; }
                out.extend_from_slice(parts);
            }
            Self::Group { array, members } => {
                for member in members {
                    let (size, sized) = member.layout(out, depth + 1)?;
                    len.add(size)?;
                    dynamic |= sized;
                }
                if *array {
                    out[header] = Part::Header(Size::fixed(members.len() as u32));
                    len.add(Size::fixed(4))?;
                    return Some((len, true));
                }
            }
            Self::Scalar(_) => unreachable!(),
        }
        if dynamic {
            out[header] = Part::Header(len);
            len.add(Size::fixed(4))?;
        } else {
            out.remove(header);
        }
        Some((len, dynamic))
    }
}

#[derive(Default)]
struct History {
    locals: HashMap<Local, Rc<Object>>,
    span: Option<(Rc<Value>, Rc<[u8]>)>,
    hashes: Vec<Vec<Part>>,
    work: usize,
}

enum Flow { Next, Continue, Break }

impl History {
    fn charge(&mut self, count: usize) -> Option<()> {
        self.work = self.work.checked_add(count)?;
        (self.work <= 8192).then_some(())
    }

    fn number(&mut self, v: &Value) -> Option<u32> {
        let node = self.eval(v)?;
        let Expr::Constant(raw) = &node.scalar()?.value else { return None };
        facts::Scalar::literal(raw).number()
    }

    fn binary(&mut self, v: &Value, op: &Token, left: &Value, right: &Value) -> Option<Object> {
        if left.ty != Ty::Uint || right.ty != Ty::Uint { return None; }
        let x = self.eval(left)?;
        let y = self.eval(right)?;
        let (x, y) = (x.scalar()?, y.scalar()?);
        if matches!(op, Token::Slash | Token::Percent) && literal_word(y).is_none_or(|n| n == 0) {
            return None;
        }
        let expr = if let (Expr::Constant(a), Expr::Constant(b)) = (&x.value, &y.value)
            && let Some(n) = facts::Scalar::literal(a).binary(op, &facts::Scalar::literal(b)).number() {
            let mut bytes = vec![0; values::width(&v.ty)? as usize];
            let width = bytes.len().min(4);
            let len = bytes.len();
            bytes[len-width..].copy_from_slice(&n.to_be_bytes()[4-width..]);
            Expr::Constant(bytes)
        } else {
            let mut nodes = 0;
            analysis::visit(x, &mut |_| nodes += 1);
            analysis::visit(y, &mut |_| nodes += 1);
            if nodes > 32 { return None; }
            self.charge(nodes)?;
            Expr::Binary { op: op.clone(), left: Box::new((**x).clone()),
                right: Box::new((**y).clone()), check_divisor: false }
        };
        let word = Value { ty: v.ty.clone(), origin: None, value: expr };
        let word = match op {
            Token::Plus | Token::Minus | Token::Star => dce::affine::compact(&word).unwrap_or(word),
            _ => word,
        };
        expressions::stackable(&word).then(|| Object::Scalar(Rc::new(word)))
    }

    fn slice(&mut self, args: &[Value]) -> Option<Object> {
        let input = self.eval(&args[0])?;
        let mut parts = input.bytes()?;
        let mut offset = self.number(&args[1])?;
        let length = self.eval(&args[2])?;
        let len = length.scalar()?;
        while offset > 0 {
            let (first, tail) = parts.split_first()?;
            let size = first.size();
            if size.spans != 0 || offset < size.fixed { break; }
            offset -= size.fixed;
            parts = tail;
        }
        if offset == 0 && matches!(parts, [Part::Span])
            && dce::same_scalar(len, &self.span.as_ref()?.0) {
            return Some(Object::Bytes(vec![Part::Span]));
        }
        if parts.is_empty() && offset == 0 && literal_word(len) == Some(0) {
            return Some(Object::Bytes(vec![]));
        }
        let [Part::Literal(data)] = parts else { return None };
        let suffix = data.get(offset as usize..)?;
        if let Some(n) = literal_word(len) {
            return Some(Object::Bytes(vec![Part::Literal(suffix.get(..n as usize)?.into())]));
        }
        if let Some((width, old)) = &self.span {
            if old.as_ref() != suffix || !dce::same_scalar(width, len) { return None; }
        } else {
            self.span = Some((len.clone(), suffix.into()));
        }
        Some(Object::Bytes(vec![Part::Span]))
    }

    fn eval(&mut self, v: &Value) -> Option<Rc<Object>> {
        self.charge(1)?;
        let result = match &v.value {
            Expr::Local(id) => return self.locals.get(id).cloned(),
            Expr::Constant(data) if v.ty == Ty::Bytes => {
                if data.len() > 2048 { return None; }
                Object::Bytes(vec![Part::Literal(data.as_slice().into())])
            }
            Expr::Constant(_) | Expr::Call { target: Target::Builtin(
                Builtin::CallValue | Builtin::Caller | Builtin::SelfAddress), .. }
                if values::width(&v.ty).is_some() => Object::Scalar(Rc::new(v.clone())),
            Expr::Binary { op, left, right, .. } => self.binary(v, op, left, right)?,
            Expr::Array(items) | Expr::Call { target: Target::Constructor, args: items, .. } => {
                let array = matches!(v.ty, Ty::Array(_, None));
                if (!array && !matches!(v.ty, Ty::Struct { .. })) || items.len() > 128 { return None; }
                let members = items.iter().map(|v| self.eval(v)).collect::<Option<_>>()?;
                Object::Group { array, members }
            }
            Expr::Field { base, index } => return self.eval(base)?.member(*index),
            Expr::Index { base, index, .. } => return self.eval(base)?.member(self.number(index)? as usize),
            Expr::Cast { value, .. } if v.ty == Ty::Bytes => {
                Object::Bytes(vec![Part::Scalar(self.eval(value)?.scalar()?.clone())])
            }
            Expr::Call { target: Target::Builtin(Builtin::Len), args, .. } => {
                let value = self.eval(&args[0])?;
                return Some(bounded::word(value.fixed_length()?));
            }
            Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. }
                if matches!(v.ty, Ty::Array(_, None)) => self.array_slice(args)?,
            Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. }
                if v.ty == Ty::Bytes => self.slice(args)?,
            Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } if v.ty == Ty::Bytes => {
                let mut parts = Vec::new();
                for arg in args {
                    let value = self.eval(arg)?;
                    let bytes = value.bytes()?;
                    self.charge(bytes.len())?;
                    parts.extend_from_slice(bytes);
                }
                Object::Bytes(parts)
            }
            Expr::Call { target: Target::Builtin(Builtin::Keccak), args, .. } => {
                let input = self.eval(&args[0])?;
                let parts = input.bytes()?;
                if self.hashes.len() >= MAX_STEPS || parts.iter().rev().skip(1).any(|p| matches!(p, Part::Span)) {
                    return None;
                }
                let id = self.hashes.len();
                self.charge(parts.len())?;
                self.hashes.push(parts.to_vec());
                Object::Bytes(vec![Part::Digest(id)])
            }
            _ => return None,
        };
        Some(Rc::new(result))
    }

    fn assign(&mut self, mut target: &Value, mut value: Rc<Object>) -> Option<()> {
        loop {
            let (base, index) = match &target.value {
                Expr::Local(id) => {
                    self.locals.insert(*id, value);
                    return Some(());
                }
                Expr::Field { base, index } => (base, *index),
                Expr::Index { base, index, .. } => (base, self.number(index)? as usize),
                _ => return None,
            };
            let mut parent = self.eval(base)?;
            let Object::Group { members, .. } = Rc::make_mut(&mut parent) else { return None };
            self.charge(members.len())?;
            *members.get_mut(index)? = value;
            target = base;
            value = parent;
        }
    }

    fn execute(&mut self, body: &[Stmt]) -> Option<Flow> {
        for stmt in body {
            self.charge(1)?;
            match stmt {
                Stmt::Decl { binding, value } => {
                    let value = self.eval(value)?;
                    self.locals.insert(*binding, value);
                }
                Stmt::Reserve(id) => { self.locals.remove(id); }
                Stmt::Assign { target, value } => {
                    let value = self.eval(value)?;
                    self.assign(target, value)?;
                }
                Stmt::If { condition, then_body, else_branch } => {
                    let branch = if self.number(condition)? != 0 {
                        then_body.as_slice()
                    } else if let Some(other) = else_branch {
                        std::slice::from_ref(other.as_ref())
                    } else { continue };
                    match self.execute(branch)? {
                        Flow::Next => (),
                        exit => return Some(exit),
                    }
                }
                Stmt::Block(inner) => match self.execute(inner)? {
                    Flow::Next => (),
                    exit => return Some(exit),
                },
                Stmt::Continue => return Some(Flow::Continue),
                Stmt::Break => return Some(Flow::Break),
                _ => return None,
            }
        }
        Some(Flow::Next)
    }

    fn plan(&mut self, body: &[Stmt]) -> Option<Output> {
        let [setup @ .., Stmt::While(steps), exit] = body else { return None };
        let (result, opcode) = match exit {
            Stmt::Halt(Some(v)) => (v, RETURN),
            Stmt::Revert(Some(v)) => (v, REVERT),
            _ => return None,
        };
        if !analysis::any_value(steps, &|v,_| matches!(v.value,
            Expr::Call { target: Target::Builtin(Builtin::Keccak), .. })) { return None; }
        if !matches!(self.execute(setup)?, Flow::Next) { return None; }
        for _ in 0..=MAX_STEPS {
            if !matches!(self.execute(steps)?, Flow::Break) { continue; }
            let mut parts = Vec::new();
            let (size, _) = self.eval(result)?.layout(&mut parts, 0)?;
            let span = self.span.as_ref().map_or(0, |(_, bytes)| bytes.len());
            let mut cost = 0;
            for part in parts.iter().chain(self.hashes.iter().flatten()) {
                cost += match part {
                    Part::Scalar(v) => {
                        let mut count = 0;
                        analysis::visit(v, &mut |_| count += 1);
                        count * 36
                    }
                    Part::Literal(bytes) => bytes.len(),
                    Part::Span => span,
                    _ => 64,
                };
                if cost > MAX_BYTES { return None; }
            }
            return Some(Output { parts, size, opcode });
        }
        None
    }
}

struct Output {
    parts: Vec<Part>,
    size: Size,
    opcode: u8,
}

#[derive(Default)]
struct Workspace {
    top: u32,
    lengths: BTreeMap<Size, Reg>,
    digests: Vec<Reg>,
    data: u32,
}

impl Workspace {
    fn length(&mut self, a: &Asm, size: Size) {
        if size.spans == 0 || self.lengths.contains_key(&size) { return; }
        a.dup(0, 32);
        if size.spans > 1 {
            a.push_word(size.spans);
            a.op(MUL);
        }
        if size.fixed != 0 {
            a.push_word(size.fixed);
            a.op(ADD);
        }
        self.lengths.insert(size, self.top);
        self.top += 32;
    }

    fn range(&self, a: &Asm, size: Size, op: u8) {
        if size.spans == 0 {
            a.pair(self.top, size.fixed, op);
        } else {
            a.push(&self.top.to_be_bytes());
            a.dup(self.lengths[&size], 4);
            a.op(op);
        }
    }

    fn emit(&self, g: &Generator<'_>, part: &Part) -> Result<()> {
        let a = &g.a;
        match part {
            Part::Literal(data) => if !data.is_empty() { a.push(data); },
            Part::Scalar(v) => g.stack(&Scope::default(), v, part.size().fixed, 0)?,
            Part::Digest(i) => a.dup(self.digests[*i], 32),
            Part::Header(size) if size.spans == 0 => a.push(&size.fixed.to_le_bytes()),
            Part::Header(size) => a.push_prefix(self.lengths[size]),
            Part::Span => {
                a.push(&self.data.to_be_bytes());
                a.dup(0, 4);
                a.op(DUP);
            }
        }
        Ok(())
    }

    fn allocate(&mut self, a: &Asm, hashes: &[Vec<Part>], output: &[Part]) {
        let mut last_use: Vec<_> = (0..hashes.len()).collect();
        for (i, parts) in hashes.iter().map(Vec::as_slice).chain([output]).enumerate() {
            for part in parts {
                if let Part::Digest(id) = part { last_use[*id] = i; }
            }
        }
        let mut live = Vec::new();
        for (i, end) in last_use.into_iter().enumerate() {
            let slot = live.iter().position(|&until| until <= i).unwrap_or(live.len());
            if slot == live.len() { live.push(end); } else { live[slot] = end; }
            self.digests.push(self.top + slot as u32 * 32);
        }
        if !live.is_empty() {
            a.push(&vec![0; live.len() * 32]);
            self.top += live.len() as u32 * 32;
        }
    }
}

impl Generator<'_> {
    pub(in crate::codegen) fn fold_history(&self, body: &[Stmt]) -> Result<bool> {
        let mut plan = History::default();
        let Some(output) = plan.plan(body) else { return self.bounded_exit(body) };
        let a = &self.a;
        let mut frame = Workspace::default();
        let mut bound = 0;
        if let Some((width, data)) = &plan.span {
            self.stack(&Scope::default(), width, 32, 0)?;
            bound = data.len() as u32;
            a.dup(0, 32);
            a.push_word(bound + 1);
            a.op(LT);
            a.require_top();
            frame.lengths.insert(Size { fixed: 0, spans: 1 }, 0);
            frame.top = 32;
            frame.length(a, output.size);
            for part in &output.parts {
                if let Part::Header(size) = part { frame.length(a, *size); }
            }
            frame.data = frame.top;
            if bound > 0 { a.push(data); }
            frame.top += bound;
        }
        let mut sizes = Vec::new();
        for parts in &plan.hashes {
            let mut size = Size::default();
            for part in parts { size.add(part.size()).context("hash input too large")?; }
            frame.length(a, size);
            sizes.push(size);
        }
        frame.allocate(a, &plan.hashes, &output.parts);
        for (i, (parts, size)) in plan.hashes.iter().zip(sizes).enumerate() {
            for part in parts {
                if matches!(part, Part::Span) {
                    if bound > 0 { a.pair(frame.data, bound, DUP); }
                } else {
                    frame.emit(self, part)?;
                }
            }
            frame.range(a, size, SHA3);
            a.pair(frame.digests[i], 32, SWAP);
            a.pair(frame.top, size.fixed + size.spans * bound + 32, POP);
        }
        for part in &output.parts { frame.emit(self, part)?; }
        frame.range(a, output.size, output.opcode);
        Ok(true)
    }
}
