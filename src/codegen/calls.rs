use super::*;
use crate::ir::Builtin;

impl Generator<'_> {
    pub(super) fn invoke(&self, scope: &Scope, node: &Value) -> Result<Vec<Reg>> {
        at_expression(node, self.invoke_inner(scope, node))
    }

    fn invoke_inner(&self, scope: &Scope, node: &Value) -> Result<Vec<Reg>> {
        let Expr::Call { target, args, checks } = &node.value else { bail!("expected call") };
        let required = !matches!(checks, Checks::Proven);
        match target {
            Target::Function(id) => self.function(scope, *id, args, &node.ty),
            Target::Constructor => Ok(vec![self.a.sequence(&self.args(scope, args)?)]),
            Target::Decode { slots, selector } => {
                let input = match args[0].value {
                    Expr::Local(id) => scope.vars[&id],
                    _ => self.expr(scope, &args[0])?,
                };
                self.decode(slots, *selector, input)
            }
            Target::Encode { slots, selector } => {
                if let Some(plan) = abi_fold::layout(node) {
                    return self.emit_layout(scope, plan);
                }
                let proven = match checks {
                    Checks::Encoding(flags) => flags.as_slice(),
                    _ => &[],
                };
                self.encode(slots, *selector, &self.args(scope, args)?, proven)
            }
            Target::Builtin(Builtin::Keccak) => {
                let digest = self.hash_bytes(scope, &args[0])?;
                Ok(vec![self.a.wrap(digest, 32)])
            }
            Target::Builtin(Builtin::Call) => self.external(scope, args),
            Target::Builtin(Builtin::Push | Builtin::Pop) => self.resize_array(scope, args, required),
            Target::Builtin(Builtin::Slice) if node.ty == Ty::Bytes
                && matches!(args[0].value, Expr::Constant(_))
                && matches!(&args[1].value, Expr::Constant(n) if n.iter().all(|&b| b == 0)) =>
                self.literal_prefix(scope, args, required),
            Target::Builtin(op @ (Builtin::Slice | Builtin::Concat))
                if scope.jumps.is_some() && node.ty == Ty::Bytes =>
                self.loop_bytes(scope, *op, args, required),
            Target::Builtin(name) => {
                let regs = self.args(scope, args)?;
                self.emit_builtin(*name, &regs, &node.ty, required)
            }
        }
    }

    pub(super) fn hash_bytes(&self, scope: &Scope, input: &Value) -> Result<Reg> {
        let mark = self.a.checkpoint();
        let (ptr, len) = self.hash_range(scope, input)?;
        let digest = self.a.hash(ptr, len);
        self.a.release(mark, &[digest]);
        Ok(digest)
    }

    pub(super) fn hash_range(&self, scope: &Scope, input: &Value) -> Result<(Reg, Reg)> {
        let a = &self.a;
        match &input.value {
            Expr::Cast { value, .. } if let Some(width) = values::width(&value.ty) => {
                let reg = self.expr(scope, value)?;
                Ok((a.num(reg + 32 - width), a.num(width)))
            }
            Expr::Call { target: Target::Builtin(Builtin::Slice), args, checks } => {
                let (ptr, size) = self.hash_range(scope, &args[0])?;
                if matches!(&args[1].value, Expr::Constant(bytes) if bytes.iter().all(|&b| b == 0)) {
                    let len = self.expr(scope, &args[2])?;
                    if !matches!(checks, Checks::Proven) {
                        a.dup(len, 32);
                        a.dup(size, 32);
                        a.push_word(1);
                        a.op(ADD);
                        a.op(LT);
                        a.require_top();
                    }
                    return Ok((ptr, len));
                }
                let offset = self.expr(scope, &args[1])?;
                let len = self.expr(scope, &args[2])?;
                if !matches!(checks, Checks::Proven) {
                    self.slice_bounds(|| a.dup(size, 32), offset, len);
                }
                Ok((a.bin(ptr, ADD, offset), len))
            }
            Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } => {
                let (left, x) = self.hash_range(scope, &args[0])?;
                let (right, y) = self.hash_range(scope, &args[1])?;
                let start = a.copy(HP);
                let len = a.bin(x, ADD, y);
                for (ptr, len) in [(left, x), (right, y)] {
                    a.dup(ptr, 4);
                    a.dup(len, 4);
                    a.op(DUP);
                }
                a.advance(len);
                Ok((start, len))
            }
            _ => {
                let ptr = match input.value {
                    Expr::Local(id) => scope.vars[&id],
                    _ => self.expr(scope, input)?,
                };
                Ok((a.add(ptr, 32), a.length(ptr)))
            }
        }
    }

    fn slice_bounds(&self, size: impl Fn(), offset: Reg, len: Reg) {
        let a = &self.a;
        let fail = a.label();
        let valid = a.label();
        size();
        a.dup(offset, 32);
        a.op(LT);
        a.branch_top(fail);
        size();
        a.dup(offset, 32);
        a.op(SUB);
        a.dup(len, 32);
        a.op(LT);
        a.branch_top(fail);
        a.jump(valid);
        a.mark(fail);
        a.pair(0, 0, REVERT);
        a.mark(valid);
    }

    fn loop_bytes(&self, scope: &Scope, op: Builtin, args: &[Value], required: bool) -> Result<Vec<Reg>> {
        let a = &self.a;
        let operand = |v: &Value| match v.value {
            Expr::Local(id) => Ok(scope.vars[&id]),
            _ => self.expr(scope, v),
        };
        let x = operand(&args[0])?;
        let y = operand(&args[1])?;
        let mut parts = Vec::with_capacity(2);
        if op == Builtin::Slice {
            let len = operand(&args[2])?;
            if required {
                self.slice_bounds(|| a.load_word(x), y, len);
            }
            a.dup(x, 32);
            a.dup(y, 32);
            a.op(ADD);
            a.push_word(32);
            a.op(ADD);
            parts.push((a.take(), len));
        } else {
            for ptr in [x, y] {
                parts.push((a.add(ptr, 32), a.length(ptr)));
            }
        }
        let result = a.copy(HP);
        a.dup(parts[0].1, 32);
        if let Some(&(_, len)) = parts.get(1) {
            a.dup(len, 32);
            a.op(ADD);
        }
        for &(ptr, len) in &parts {
            a.dup(ptr, 4);
            a.dup(len, 4);
            a.op(DUP);
        }
        a.dup(HP, 32);
        a.push_word(32);
        a.op(ADD);
        for (_, len) in parts {
            a.dup(len, 32);
            a.op(ADD);
        }
        a.store(HP);
        Ok(vec![result])
    }

    fn emit_layout(&self, scope: &Scope, plan: abi_fold::Layout<'_>) -> Result<Vec<Reg>> {
        let ptr = self.a.copy(HP);
        let len = plan.len()?;
        self.a.push_word(len);
        plan.emit(self, scope, 32)?;
        self.a.bump(len.checked_add(32).context("ABI result too large")?);
        Ok(vec![ptr])
    }

    fn resize_array(&self, scope: &Scope, args: &[Value], required: bool) -> Result<Vec<Reg>> {
        let a = &self.a;
        let place = self.place(scope, &args[0])?;
        let ptr = place.get(a);
        let value = if let Some(item) = args.get(1) {
            let item = self.expr(scope, item)?;
            a.concat(ptr, a.sequence(&[item]), true)
        } else {
            let len = a.length(ptr);
            if required { a.require(a.bin(a.num(0), LT, len)); }
            a.slice(ptr, a.num(0), a.bin(len, SUB, a.num(1)), true, false)
        };
        self.replace(place, value);
        Ok(Vec::new())
    }

    fn literal_prefix(&self, scope: &Scope, args: &[Value], required: bool) -> Result<Vec<Reg>> {
        let Expr::Constant(data) = &args[0].value else { bail!("expected literal bytes") };
        let a = &self.a;
        let len = self.expr(scope, &args[2])?;
        let size = u32::try_from(data.len())?;
        if required {
            a.dup(len, 32);
            a.push_word(size.checked_add(1).context("slice too large")?);
            a.op(LT);
            a.require_top();
        }
        let ptr = a.copy(HP);
        a.dup(len, 32);
        a.push(data);
        a.bump(size.checked_add(32).context("slice too large")?);
        Ok(vec![ptr])
    }

    fn emit_builtin(&self, name: Builtin, regs: &[Reg], ty: &Ty, required: bool) -> Result<Vec<Reg>> {
        use Builtin::*;
        let a = &self.a;
        let result = match name {
            Len => a.length(regs[0]),
            Concat => a.concat(regs[0], regs[1], *ty != Ty::Bytes),
            Slice => a.slice(regs[0], regs[1], regs[2], *ty != Ty::Bytes, required),
            Create | Create2 => return Ok(self.deploy(regs, required)),
            ExtCodeCopy => a.copy_code(regs[0], regs[1], regs[2]),
            _ => {
                let op = opcode::builtin(name).context("unexpected builtin")?;
                if *ty == Ty::Address { a.push(&[0; 12]); }
                if let Some(&arg) = regs.first() {
                    a.dup(arg, if name == BlockHash { 32 } else { 20 });
                }
                a.op(op);
                let result = a.take();
                if *ty == Ty::Bytes { a.wrap(result, 32) } else { result }
            }
        };
        Ok(vec![result])
    }

    fn deploy(&self, args: &[Reg], check_salt: bool) -> Vec<Reg> {
        let a = &self.a;
        let (data,value) = (args[args.len()-1],args[args.len()-2]);
        let salt = if args.len()==3 {
            if check_salt { a.require(a.bin(a.length(args[0]),EQ,a.num(32))); }
            Some(a.read(a.add(args[0],32),32))
        } else { None };
        let ptr = a.add(data,32);
        let len = a.length(data);
        a.dup(ptr,4);
        a.dup(len,4);
        a.op(DUP);
        a.dup(value,32);
        if let Some(salt) = salt {
            a.dup(salt,32);
        }
        a.dup(len,4);
        a.op(if salt.is_some() { CREATE2 } else { CREATE });
        a.pair(SCRATCH, 21, SWAP);
        a.pop_top(21);
        a.push(&[0;12]);
        a.pair(SCRATCH, 20, DUP);
        let addr = a.take();
        a.push(&[0;31]);
        a.pair(SCRATCH+20, 1, DUP);
        vec![a.take(),addr]
    }
}

impl Asm {
    fn copy_code(&self, address: Reg, offset: Reg, len: Reg) -> Reg {
        let max = self.num(u32::MAX);
        let in_range = self.label();
        self.branch(self.le(offset, max), in_range);
        self.set(offset, max);
        self.mark(in_range);
        self.require(self.le(len, max));
        let ptr = self.copy(HP);
        self.append(len, 32);
        self.dup(address, 20);
        self.dup(offset, 4);
        self.dup(len, 4);
        self.op(EXTCODECOPY);
        self.advance(len);
        ptr
    }
}
