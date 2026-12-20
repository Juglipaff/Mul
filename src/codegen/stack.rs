use super::*;
use Token::*;

impl Generator<'_> {
    pub(super) fn stack(&self, scope: &Scope, node: &Value, width: u32, depth: u32) -> Result<()> {
        let a = &self.a;
        let native = values::width(&node.ty).context("expected scalar")?;
        if let Expr::Local(id) = &node.value {
            a.dup(*scope.vars.get(id).context("missing local")?,width);
            return Ok(());
        }
        let padding = width.checked_sub(native).context("narrow scalar result")?;
        if padding != 0 { a.push(&[0;32][..padding as usize]); }
        let depth = depth + padding;
        match &node.value {
            Expr::Constant(data) => a.push(data),
            Expr::Call {target:Target::Builtin(crate::ir::Builtin::Len),args,..} => {
                let id = analysis::local(&args[0]).context("expected sequence local")?;
                a.load_word(*scope.vars.get(&id).context("missing sequence local")?);
            }
            Expr::Index {base,index,check_bounds} => {
                let id = analysis::local(base).context("expected array local")?;
                let ptr = *scope.vars.get(&id).context("missing array local")?;
                self.stack(scope, index, 32, depth)?;
                a.stack_element(ptr, *check_bounds, depth);
            }
            Expr::Call { target: Target::Builtin(name),args,.. } => {
                for arg in args {
                    self.stack(scope,arg,values::width(&arg.ty).context("builtin input")?,depth)?;
                }
                a.op(opcode::builtin(*name).context("expected scalar builtin")?);
            }
            Expr::Cast { value,.. } if node.ty == Ty::Bool && value.ty != Ty::Bool => {
                a.push(&[0;32]);
                self.stack(scope,value,32,depth+32)?;
                a.op(LT);
            }
            Expr::Cast { value,.. } => self.stack(scope,value,native,depth)?,
            Expr::Unary { op,operand } => {
                if *op == Minus {
                    a.push(&[0;32]);
                    self.stack(scope,operand,32,depth+32)?;
                    a.op(SUB);
                } else {
                    self.stack(scope,operand,32,depth)?;
                    if node.ty == Ty::Bool {
                        a.push(&[0;32]);
                        a.op(EQ);
                    } else {
                        a.op(NOT);
                    }
                }
            }
            Expr::Binary { op: op @ (And | Or),left,right,.. } => {
                let yes = a.label();
                let end = a.label();
                self.stack(scope,left,1,depth)?;
                a.branch_top(yes);
                if *op == Or { self.stack(scope,right,1,depth)?; } else { a.push(&[0]); }
                a.jump(end);
                a.mark(yes);
                if *op == And { self.stack(scope,right,1,depth)?; } else { a.push(&[1]); }
                a.mark(end);
            }
            Expr::Binary { op,left,right,check_divisor } => {
                self.stack_binary(scope, op, left, right, *check_divisor, depth)?;
            }
            _ => bail!("expected stack expression"),
        }
        Ok(())
    }

    fn stack_binary(
        &self, scope: &Scope, op: &Token, left: &Value, right: &Value, check_divisor: bool, depth: u32,
    ) -> Result<()> {
        let a = &self.a;
        let invert = matches!(op, Le | Ge | NotEq);
        let boolean_bits = left.ty == Ty::Bool && matches!(op, BitAnd | BitOr | BitXor);
        let prefix = if invert { 31 } else if boolean_bits { 32 } else { 0 };
        if prefix != 0 { a.push(&[0; 32][..prefix]); }
        let base = depth + prefix as u32;
        self.stack(scope, left, 32, base)?;
        self.stack(scope, right, 32, base + 32)?;
        if check_divisor { self.guard_divisor(base + 32); }
        if matches!(op, Shl | Shr)
            && !matches!(&right.value, Expr::Constant(bytes) if bytes.iter().rev().skip(1).all(|&b| b == 0))
        {
            a.push_word(255);
            a.op(AND);
        }
        a.op(opcode::binary(op, &left.ty)?);
        if invert {
            a.push_word(0);
            a.op(EQ);
        } else if boolean_bits {
            a.op(LT);
        }
        Ok(())
    }

    fn guard_divisor(&self, offset: u32) {
        let a = &self.a;
        let framed = a.top() != 0;
        if framed { a.pair(SCRATCH, 32, SWAP); }
        a.push(&[0;32]);
        a.dup(if framed { SCRATCH } else { offset },32);
        a.op(LT);
        a.require_top();
        if framed { a.pair(SCRATCH, 32, SWAP); }
    }
}

impl Asm {
    pub(super) fn stack_element(&self, ptr: Reg, check_bounds: bool, depth: u32) {
        if check_bounds {
            self.pair(SCRATCH, 32, SWAP);
            self.dup(SCRATCH, 32);
            self.load_word(ptr);
            self.op(LT);
            self.require_top();
            self.pair(SCRATCH, 32, SWAP);
        }
        self.word_address(ptr);
        if depth == 0 {
            self.store(SCRATCH);
            self.load_word(SCRATCH);
        } else {
            self.pair(SCRATCH, 32, SWAP);
            self.push_word(0);
            self.op(AND);
            self.load_word(SCRATCH);
            self.op(OR);
        }
    }
}
