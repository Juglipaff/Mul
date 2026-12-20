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
    pub(super) fn direct_exit(&self, body: &[Stmt]) -> Result<bool> {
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
