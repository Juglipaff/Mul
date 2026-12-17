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
        if let Some(width) = values::width(&value.ty) {
            return self.scalar_exit(scope, value, width, op);
        }
        let result = self.expr(scope, value)?;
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
        let start = self.add(result, 28);
        for i in 0..4 { self.pair(count + 31 - i, 1, DUP); }
        self.dup(start, 4);
        self.push(&4u32.to_be_bytes());
        self.op(SWAP);
        self.pop_top(4);
        (start, self.add(self.scale(count, words), 4))
    }
}
