use super::*;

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

impl Generator<'_> {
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
        let Expr::Constant(data) = &value.value else { return Ok(false) };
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
        if offset as usize > data.len() { return Ok(false); }
        if let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &source.value {
            let Expr::Binary { op: Token::Plus, left, right, .. } = &args[2].value else { return Ok(false) };
            if analysis::local(&args[0]) != Some(*binding) || !matches!(&args[1].value,
                Expr::Constant(n) if n == &[0; 32]) || !dce::same_scalar(left, len)
                || !dce::same_scalar(right, start) { return Ok(false); }
        } else if analysis::local(source) != Some(*binding) {
            return Ok(false);
        }
        let a = &self.a;
        let pool = &data[offset as usize..];
        let limit = u32::try_from(pool.len())?;
        let result = limit.checked_add(32).context("literal too large")?;
        self.stack(&Scope::default(), len, 32, 0)?;
        a.dup(0, 32);
        a.push_word(limit + 1);
        a.op(LT);
        a.require_top();
        a.push(pool);
        if framed { a.push(&32u32.to_le_bytes()); }
        a.push(&32u32.to_be_bytes());
        a.dup(0, 4);
        a.op(SHA3);
        a.pair(result, if framed { 36 } else { 32 }, op);
        Ok(true)
    }

    pub(super) fn direct_exit(&self, body: &[Stmt]) -> Result<bool> {
        if self.conditional_bytes(body)? || self.sliced_digest(body)? { return Ok(true); }
        let (op, value) = match body {
            [Stmt::Halt(Some(v))] => (RETURN, v),
            [Stmt::Revert(Some(v))] => (REVERT, v),
            _ => return Ok(false),
        };
        if self.encoded_exit(value, op)? { return Ok(true); }
        if !expressions::stackable(value) { return Ok(false); }
        self.emit_exit(&Scope::default(), Some(value), op)?;
        Ok(true)
    }

    pub(super) fn emit_exit(&self, scope: &Scope, value: Option<&Value>, op: u8) -> Result<()> {
        let a = &self.a;
        let Some(value) = value else {
            a.pair(0, 0, op);
            return Ok(());
        };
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
            return self.scalar_exit(scope, value, width, op);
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

    fn scalar_exit(&self, scope: &Scope, value: &Value, width: u32, op: u8) -> Result<()> {
        let a = &self.a;
        if !expressions::stackable(value) {
            let reg = self.expr(scope, value)?;
            a.pair(reg + 32 - width, width, op);
            return Ok(());
        }
        self.stack(scope, value, width, 0)?;
        if a.top() == 0 {
            a.pair(0, width, op);
        } else {
            a.dup(HP, 4);
            a.push(&width.to_be_bytes());
            a.op(op);
        }
        Ok(())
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
