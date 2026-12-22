use super::*;
use crate::ir::Builtin;

enum Piece<'a> {
    Raw(&'a [u8]),
    Scalar(Value),
    Hash,
}

impl Piece<'_> {
    fn width(&self) -> Option<u32> {
        match self {
            Self::Raw(bytes) => bytes.len().try_into().ok(),
            Self::Scalar(value) => values::width(&value.ty),
            Self::Hash => Some(32),
        }
    }
}

struct Window<'a> {
    source: &'a Value,
    start: u32,
    len: Value,
}

enum Consumer<'a> {
    Bytes,
    Checked(u32),
    Hash(Vec<Piece<'a>>, u32, bool),
}

struct Plan<'a> {
    pieces: Vec<Piece<'a>>,
    start: u32,
    extent: u32,
    len: Value,
    checks: Vec<(Value,Value)>,
    output: Consumer<'a>,
    op: u8,
}

fn number(n: u32) -> Value {
    let mut bytes = vec![0; 32];
    bytes[28..].copy_from_slice(&n.to_be_bytes());
    Value { ty: Ty::Uint, origin: None, value: Expr::Constant(bytes) }
}

fn integer(v: &Value) -> Option<u32> {
    let Expr::Constant(bytes) = &v.value else { return None };
    facts::Scalar::literal(bytes).number()
}

fn plus(x: &Value, n: u32) -> Value {
    if n == 0 { return x.clone(); }
    if let Some(sum) = integer(x).and_then(|i| i.checked_add(n)) { return number(sum); }
    Value { ty: Ty::Uint, origin: None, value: Expr::Binary {
        op: Token::Plus, left: Box::new(x.clone()), right: Box::new(number(n)), check_divisor: false,
    }}
}

fn offset_by(v: &Value, value: &Value, offset: u32) -> bool {
    if dce::same_scalar(v, &plus(value, offset)) { return true; }
    matches!(&v.value, Expr::Binary { op: Token::Plus, left, right, .. }
        if integer(left) == Some(offset) && dce::same_scalar(right, value))
}

fn size(pieces: &[Piece<'_>]) -> Option<u32> {
    let len = pieces.iter().try_fold(0u32, |total, p| total.checked_add(p.width()?))?;
    (len <= 64 * 1024).then_some(len)
}

#[derive(Default)]
struct Resolver<'a> {
    defs: HashMap<Local, &'a Value>,
    used: std::collections::HashSet<Local>,
    checks: Vec<(Value,Value)>,
    work: usize,
}

impl<'a> Resolver<'a> {
    fn resolve(&mut self, mut value: &'a Value) -> Option<&'a Value> {
        loop {
            self.work += 1;
            if self.work > 1024 { return None; }
            let Expr::Local(id) = value.value else { return Some(value) };
            self.used.insert(id);
            value = *self.defs.get(&id)?;
        }
    }

    fn check(&mut self, x: Value, y: Value) -> Option<()> {
        if integer(&x) == Some(0) || dce::same_scalar(&x, &y) { return Some(()); }
        if let (Some(x), Some(y)) = (integer(&x), integer(&y)) {
            return (x <= y).then_some(());
        }
        if !self.checks.iter().any(|(a,b)| dce::same_scalar(a,&x) && dce::same_scalar(b,&y)) {
            self.checks.push((x,y));
        }
        Some(())
    }

    fn scalar(&mut self, v: &'a Value) -> Option<Value> {
        let v = self.resolve(v)?;
        values::width(&v.ty)?;
        let value = match &v.value {
            Expr::Constant(_) | Expr::Call { target: Target::Builtin(
                Builtin::Caller | Builtin::SelfAddress | Builtin::CallValue), .. } => v.value.clone(),
            Expr::Call { target: Target::Builtin(Builtin::Len), args, .. } if args[0].ty == Ty::Bytes => {
                let node = self.resolve(&args[0])?;
                if let Some(parts) = self.fixed(node) { return Some(number(size(&parts)?)); }
                let view = self.window(node)?;
                let parts = self.fixed(view.source)?;
                self.limit(&view, size(&parts)?)?;
                return Some(view.len);
            }
            Expr::Cast { value, check_width: false } =>
                Expr::Cast { value: Box::new(self.scalar(value)?), check_width: false },
            Expr::Unary { op, operand } =>
                Expr::Unary { op: op.clone(), operand: Box::new(self.scalar(operand)?) },
            Expr::Binary { op, left, right, check_divisor: false } => {
                let x = self.scalar(left)?;
                let y = self.scalar(right)?;
                if matches!(op, Token::Slash | Token::Percent) && integer(&y).is_none_or(|n| n == 0) {
                    return None;
                }
                if v.ty == Ty::Uint && x.ty == Ty::Uint && y.ty == Ty::Uint
                    && let (Expr::Constant(a), Expr::Constant(b)) = (&x.value, &y.value)
                    && let Some(n) = facts::Scalar::literal(a).binary(op, &facts::Scalar::literal(b)).number()
                {
                    return Some(number(n));
                }
                Expr::Binary { op: op.clone(), left: Box::new(x), right: Box::new(y), check_divisor: false }
            }
            _ => return None,
        };
        Some(Value { value, origin: None, ty: v.ty.clone() })
    }

    fn flatten(&mut self, v: &'a Value, parts: &mut Vec<&'a Value>) -> Option<()> {
        let v = self.resolve(v)?;
        if v.ty != Ty::Bytes { return None; }
        if let Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } = &v.value {
            for x in args { self.flatten(x, parts)?; }
        } else {
            parts.push(v);
        }
        Some(())
    }

    fn piece(&mut self, part: &'a Value) -> Option<Piece<'a>> {
        match &part.value {
            Expr::Constant(bytes) => Some(Piece::Raw(bytes)),
            Expr::Cast { value, check_width: false } => Some(Piece::Scalar(self.scalar(value)?)),
            _ => None,
        }
    }

    fn fixed(&mut self, value: &'a Value) -> Option<Vec<Piece<'a>>> {
        let mut parts = Vec::new();
        self.flatten(value, &mut parts)?;
        parts.into_iter().map(|p| self.piece(p)).collect()
    }

    fn limit(&mut self, view: &Window<'_>, extent: u32) -> Option<()> {
        self.check(view.len.clone(), number(extent.checked_sub(view.start)?))
    }

    fn window(&mut self, v: &'a Value) -> Option<Window<'a>> {
        let mut parts = Vec::new();
        self.flatten(v, &mut parts)?;
        let (first, tail) = parts.split_first()?;
        let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &first.value else { return None };
        let source = self.resolve(&args[0])?;
        let start = integer(&self.scalar(&args[1])?)?;
        let mut len = self.scalar(&args[2])?;
        for next in tail {
            let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &next.value else { return None };
            if !std::ptr::eq(source, self.resolve(&args[0])?)
                || !offset_by(&self.scalar(&args[1])?, &len, start) { return None; }
            let Expr::Binary { op: Token::Minus, left, right, .. } = self.scalar(&args[2])?.value
                else { return None };
            if !dce::same_scalar(&right, &len) { return None; }
            self.check(len, (*left).clone())?;
            len = *left;
        }
        if self.fixed(source).is_some() { return Some(Window { source, start, len }); }
        let parent = self.window(source)?;
        if !offset_by(&parent.len, &len, start) {
            let parts = self.fixed(parent.source)?;
            self.limit(&parent, size(&parts)?)?;
            self.check(plus(&len, start), parent.len)?;
        }
        Some(Window { source: parent.source, start: parent.start.checked_add(start)?, len })
    }

    fn output(&mut self, value: &'a Value) -> Option<(Window<'a>, Consumer<'a>)> {
        let value = self.resolve(value)?;
        let (bytes, checked) = match &value.value {
            Expr::Cast { value: inner, .. } if inner.ty == Ty::Bytes =>
                (self.resolve(inner)?, Some(values::width(&value.ty)?)),
            _ if value.ty == Ty::Bytes => (value, None),
            _ => return None,
        };
        let mut parts = Vec::new();
        self.flatten(bytes, &mut parts)?;
        if parts.iter().all(|v| matches!(v.value, Expr::Call { target: Target::Builtin(Builtin::Slice), .. })) {
            if checked.is_some() && value.ty == Ty::Bool { return None; }
            return Some((self.window(bytes)?, checked.map_or(Consumer::Bytes, Consumer::Checked)));
        }
        let mut input = None;
        let mut result = Vec::new();
        for part in parts {
            let part = if let Expr::Cast { value: word, .. } = &part.value
                && values::width(&word.ty) == Some(32)
                && let Expr::Cast { value: inner, .. } = &word.value
                && matches!(inner.value, Expr::Call { target: Target::Builtin(Builtin::Keccak), .. })
            {
                inner.as_ref()
            } else { part };
            if let Expr::Call { target: Target::Builtin(Builtin::Keccak), args, .. } = &part.value {
                if input.is_some() { return None; }
                input = Some(self.window(&args[0])?);
                result.push(Piece::Hash);
            } else {
                result.push(self.piece(part)?);
            }
        }
        let width = size(&result)?;
        if let Some(n) = checked {
            if n != width || value.ty == Ty::Bool { return None; }
        }
        Some((input?, Consumer::Hash(result, width, checked.is_none())))
    }

    fn plan(mut self, body: &'a [Stmt]) -> Option<Plan<'a>> {
        let (exit, setup) = body.split_last()?;
        let (value, op) = match exit {
            Stmt::Halt(Some(value)) => (value, RETURN),
            Stmt::Revert(Some(value)) => (value, REVERT),
            _ => return None,
        };
        for stmt in setup {
            match stmt {
                Stmt::Decl { binding, value } => { self.defs.insert(*binding, value); }
                Stmt::If { condition, then_body, else_branch: None }
                    if matches!(then_body.as_slice(), [Stmt::Revert(None)]) => {
                    let Expr::Binary { op, left, right, .. } = &condition.value else { return None };
                    if left.ty != Ty::Uint || right.ty != Ty::Uint { return None; }
                    let x = self.scalar(left)?;
                    let y = self.scalar(right)?;
                    match op {
                        Token::Gt => self.check(x,y)?,
                        Token::Lt => self.check(y,x)?,
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
        let (window, output) = self.output(value)?;
        let mut pieces = self.fixed(window.source)?;
        self.limit(&window, size(&pieces)?)?;
        let mut start = window.start;
        let mut skipped = 0;
        for piece in &mut pieces {
            let width = piece.width()?;
            if start < width {
                if let Piece::Raw(bytes) = piece {
                    *bytes = &bytes[start as usize..];
                    start = 0;
                }
                break;
            }
            skipped += 1;
            start -= width;
        }
        pieces.drain(..skipped);
        let extent = size(&pieces)?;
        if self.used.len() != self.defs.len() { return None; }
        if self.checks.is_empty() && !(matches!(output, Consumer::Bytes)
            && integer(&window.len).is_some() && pieces.iter().any(|p| matches!(p, Piece::Scalar(_))))
        {
            return None;
        }
        self.checks.sort_by_key(|(_,limit)| integer(limit).is_none());
        Some(Plan { pieces, start, extent, len: window.len, checks: self.checks, output, op })
    }
}

impl Generator<'_> {
    fn window_parts(&self, parts: &[Piece<'_>], mut pos: u32, hash: Option<u32>) -> Result<()> {
        for part in parts {
            let width = part.width().context("invalid byte range")?;
            match part {
                Piece::Raw(bytes) if !bytes.is_empty() => self.a.push(bytes),
                Piece::Raw(_) => (),
                Piece::Scalar(v) => self.stack(&Scope::default(), v, width, pos)?,
                Piece::Hash => self.a.dup(hash.context("missing digest")?, 32),
            }
            pos += width;
        }
        Ok(())
    }

    pub(super) fn window_exit(&self, body: &[Stmt]) -> Result<bool> {
        let Some(plan) = Resolver::default().plan(body) else { return Ok(false) };
        let a = &self.a;
        if plan.checks.is_empty() && let Some(len) = integer(&plan.len) {
            self.window_parts(&plan.pieces, 0, None)?;
            a.push(&len.to_le_bytes());
            if len != 0 { a.pair(plan.start, len, DUP); }
            a.pair(plan.extent, len + 4, plan.op);
            return Ok(true);
        }
        if matches!(plan.output, Consumer::Checked(width) if width > plan.extent - plan.start) {
            a.pair(0, 0, REVERT);
            return Ok(true);
        }
        self.stack(&Scope::default(), &plan.len, 32, 0)?;
        let fail = a.label();
        let mut shared_failure = false;
        for (left,right) in &plan.checks {
            if plan.checks.len() == 1 && dce::same_scalar(left, &plan.len)
                && let Some(limit) = integer(right).and_then(|n| n.checked_add(1))
            {
                a.dup(0, 32);
                a.push_word(limit);
                a.op(LT);
                a.require_top();
                continue;
            }
            shared_failure = true;
            for (i,v) in [left,right].into_iter().enumerate() {
                if dce::same_scalar(v,&plan.len) { a.dup(0,32); }
                else { self.stack(&Scope::default(), v, 32, 32 + 32 * i as u32)?; }
            }
            a.op(GT);
            a.branch_top(fail);
        }
        if let Consumer::Checked(width) = plan.output {
            a.dup(0,32);
            a.push_word(width);
            a.op(EQ);
            a.require_top();
        }
        let mut base = 32;
        if matches!(plan.output, Consumer::Bytes) {
            a.dup(0,32);
            a.push_word(4);
            a.op(ADD);
            base += 32;
        }
        if base == 32 && let [Piece::Scalar(word)] = plan.pieces.as_slice()
            && dce::same_scalar(word, &plan.len)
        {
            base = 0;
        } else {
            self.window_parts(&plan.pieces, base, None)?;
        }
        let ptr = base + plan.start;
        let end = base + plan.extent;
        match plan.output {
            Consumer::Checked(width) => a.pair(ptr, width, plan.op),
            Consumer::Bytes => {
                let bytes = (32 - plan.extent.leading_zeros()).div_ceil(8);
                for i in 0..bytes { a.pair(31-i,1,DUP); }
                if bytes < 4 { a.push(&[0;4][bytes as usize..]); }
                a.push(&ptr.to_be_bytes());
                a.dup(0,4);
                a.op(DUP);
                a.push(&end.to_be_bytes());
                a.dup(32,4);
                a.op(plan.op);
            }
            Consumer::Hash(parts, width, frame) => {
                let direct = matches!(parts.as_slice(), [Piece::Hash]);
                if direct && frame { a.push(&width.to_le_bytes()); }
                a.push(&ptr.to_be_bytes());
                a.dup(0,4);
                a.op(SHA3);
                if direct {
                    a.pair(end, if frame { 36 } else { 32 }, plan.op);
                } else {
                    if frame { a.push(&width.to_le_bytes()); }
                    let prefix = if frame { 4 } else { 0 };
                    self.window_parts(&parts, end + 32 + prefix, Some(end))?;
                    a.pair(end + 32,width + prefix,plan.op);
                }
            }
        }
        a.mark(fail);
        if shared_failure { a.pair(0,0,REVERT); }
        Ok(true)
    }
}
