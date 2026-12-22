use super::*;
use crate::ir::Builtin;

enum SequenceLength {
    Known(u32),
    AtPointer(Reg),
}

struct CheckedCall<'a> {
    args: &'a [Value],
    reply: Local,
    error: Option<&'a [u8]>,
}

impl<'a> CheckedCall<'a> {
    fn parse(call: &'a Stmt, guard: &'a Stmt) -> Option<Self> {
        let Stmt::TupleDecl { bindings, value } = call else { return None };
        let [ok, reply] = bindings.as_slice() else { return None };
        let Expr::Call { target: Target::Builtin(Builtin::Call), args, .. } = &value.value else { return None };
        let Stmt::If { condition, then_body, else_branch: None } = guard else { return None };
        let Expr::Unary { op: Token::Not, operand } = &condition.value else { return None };
        if analysis::local(operand)? != *ok { return None; }
        let error = match then_body.as_slice() {
            [Stmt::Revert(None)] => None,
            [Stmt::Revert(Some(Value { ty: Ty::Bytes, value: Expr::Constant(data), .. }))] => Some(data.as_slice()),
            _ => return None,
        };
        Some(Self { args, reply: *reply, error })
    }
}

pub(super) struct SelectedReply<'a> {
    pub(super) slots: &'a [crate::abi::Slot],
    pub(super) ty: &'a Ty,
    pub(super) reply: Local,
    pub(super) binding: Local,
    pub(super) rest: &'a [Stmt],
    pub(super) input: external::SelectedInput,
    prior: Option<CheckedCall<'a>>,
    request: CheckedCall<'a>,
}

impl<'a> SelectedReply<'a> {
    pub(super) fn parse(input: external::SelectedInput, tail: &'a [Stmt]) -> Option<Self> {
        let (prior, tail) = match tail {
            [call, guard, Stmt::TupleDecl { .. }, ..] => {
                let prior = CheckedCall::parse(call, guard)?;
                if !matches!(prior.args[0].value, Expr::Constant(_) | Expr::Call { target: Target::Builtin(Builtin::Caller), .. })
                    || !prior.args[1..].iter().all(|v| matches!(v.value, Expr::Constant(_)))
                { return None; }
                (Some(prior), &tail[2..])
            }
            _ => (None, tail),
        };
        let [send, ok, Stmt::Decl { binding, value: decode }, rest @ ..] = tail else { return None };
        let request = CheckedCall::parse(send, ok)?;
        let Expr::Call { target: Target::Decode { slots, selector: None }, args, .. } = &decode.value
            else { return None };
        if analysis::local(&args[0])? != request.reply || analysis::local(&request.args[2])? != input.id
            || !request.args[..2].iter().all(|v| matches!(v.value, Expr::Constant(_)))
        { return None; }
        Some(Self { slots, ty: &decode.ty, reply: request.reply, binding: *binding, rest, input, prior, request })
    }

    pub(super) fn identity(&self) -> Option<(&[u8], &[u8], Option<&[u8]>)> {
        let [Value { value: Expr::Constant(to), .. }, Value { value: Expr::Constant(amount), .. }, _]
            = self.request.args else { return None };
        external::is_identity(to).then_some((to, amount, self.request.error))
    }

    pub(super) fn has_prior(&self) -> bool { self.prior.is_some() }
}

impl Generator<'_> {
    pub(super) fn send_prior(&self, plan: &SelectedReply<'_>, raw: Reg) -> Result<()> {
        let a = &self.a;
        let scope = Scope::default();
        if let Some(prior) = &plan.prior {
            let [recipient, amount, payload] = prior.args else { unreachable!() };
            let (Expr::Constant(amount), Expr::Constant(payload)) = (&amount.value, &payload.value) else { unreachable!() };
            if !payload.is_empty() { a.push(payload); }
            self.stack(&scope, recipient, 20, 0)?;
            a.push_parts(amount, &u32::try_from(payload.len())?.to_be_bytes());
            a.op(CALL);
            a.checked_response(raw, prior.error, true)?;
        }
        Ok(())
    }

    pub(super) fn send_selected_reply(&self, plan: &SelectedReply<'_>, raw: Reg) -> Result<()> {
        self.send_prior(plan, raw)?;
        let a = &self.a;
        self.send_selected(&Scope::default(), &plan.input, plan.request.args, 32, None)?;
        a.checked_response(raw, plan.request.error, false)
    }
}

impl Asm {
    fn checked_response(&self, raw: Reg, error: Option<&[u8]>, discard: bool) -> Result<()> {
        let success = self.label();
        self.branch_top(success);
        let drop_bytes = || {
            self.pair(SCRATCH, 4, SWAP);
            self.pair(raw, 4, POP);
            self.push(&raw.to_be_bytes());
            self.pair(SCRATCH, 4, DUP);
            self.op(POP);
        };
        if let Some(data) = error {
            drop_bytes();
            let size = u32::try_from(data.len())?;
            self.push_parts(&size.to_le_bytes(), data);
            self.pair(if discard { raw } else { raw + 32 }, size.checked_add(4).context("error too large")?, REVERT);
        } else {
            self.pair(0, 0, REVERT);
        }
        self.mark(success);
        if discard { drop_bytes(); }
        Ok(())
    }
}

fn zero(value: &Value) -> bool {
    matches!(&value.value, Expr::Constant(bytes) if bytes.iter().all(|&byte| byte == 0))
}

fn joined_prefix(args: &[Value]) -> Option<(Local, Local, Local)> {
    fn slice(v: &Value) -> Option<&[Value]> {
        match &v.value {
            Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } => Some(args),
            _ => None,
        }
    }
    let [base, start, cut] = slice(&args[0])? else { return None };
    let [source, offset, len] = slice(&args[1])? else { return None };
    let Expr::Binary { op: Token::Minus, left, right, .. } = &len.value else { return None };
    let base = analysis::local(base)?;
    let cut = analysis::local(cut)?;
    if !zero(start) || analysis::local(source) != Some(base)
        || analysis::local(offset) != Some(cut) || analysis::local(right) != Some(cut)
    {
        return None;
    }
    Some((base, cut, analysis::local(left)?))
}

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
            Target::Builtin(Builtin::Len) if let Expr::Call {
                target: Target::Builtin(Builtin::Slice), args: parts, checks
            } = &args[0].value => self.slice_length(scope, parts, checks),
            Target::Builtin(Builtin::Push | Builtin::Pop) => self.resize_array(scope, args, required),
            Target::Builtin(Builtin::Slice) if node.ty == Ty::Bytes
                && matches!(args[0].value, Expr::Constant(_))
                && matches!(&args[1].value, Expr::Constant(n) if n.iter().all(|&b| b == 0)) =>
                self.literal_prefix(scope, args, required),
            Target::Builtin(op @ (Builtin::Slice | Builtin::Concat))
                if node.ty == Ty::Bytes =>
                self.build_bytes(scope, *op, args, required),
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
                let reg = self.read_operand(scope, value)?;
                Ok((a.num(reg + 32 - width), a.num(width)))
            }
            Expr::Call { target: Target::Builtin(Builtin::Slice), args, checks }
                if let Expr::Constant(data) = &args[0].value && zero(&args[1]) =>
            {
                let (len, size) = self.prefix_length(scope, &args[2], data.len(), !matches!(checks, Checks::Proven))?;
                let ptr = a.copy(HP);
                if size != 0 {
                    a.push(data);
                    a.bump(size);
                }
                Ok((ptr, len))
            }
            Expr::Call { target: Target::Builtin(Builtin::Slice), args, checks }
                if let Some(base) = analysis::local(&args[0]) && zero(&args[1]) =>
            {
                let base = scope.vars[&base];
                let len = self.read_operand(scope, &args[2])?;
                if !matches!(checks, Checks::Proven) { a.check_prefix(base, len); }
                Ok((a.add(base, 32), len))
            }
            Expr::Call { target: Target::Builtin(Builtin::Slice), args, checks } => {
                if let Expr::Call { target: Target::Builtin(Builtin::Slice), args: inner, checks: first } = &args[0].value
                    && let Some(id) = analysis::local(&inner[0]) && zero(&inner[1])
                    && let Expr::Constant(bytes) = &args[1].value
                    && bytes.len() == 32 && bytes[..28].iter().all(|&b| b == 0)
                    && let offset = u32::from_be_bytes(bytes[28..].try_into()?)
                    && offset > 0 && offset <= u32::MAX - 32
                {
                    let base = scope.vars[&id];
                    let size = self.read_operand(scope, &inner[2])?;
                    if !matches!(first, Checks::Proven) { a.check_prefix(base, size); }
                    let len = self.read_operand(scope, &args[2])?;
                    if !matches!(checks, Checks::Proven) {
                        a.push_word(offset - 1);
                        a.dup(size, 32);
                        a.op(LT);
                        a.require_top();
                        a.dup(len, 32);
                        a.dup(size, 32);
                        a.push_word(offset - 1);
                        a.op(SUB);
                        a.op(LT);
                        a.require_top();
                    }
                    return Ok((a.add(base, 32 + offset), len));
                }
                let (ptr, size) = self.hash_range(scope, &args[0])?;
                if matches!(&args[1].value, Expr::Constant(bytes) if bytes.iter().all(|&b| b == 0)) {
                    let len = self.read_operand(scope, &args[2])?;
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
                let offset = self.read_operand(scope, &args[1])?;
                let len = self.read_operand(scope, &args[2])?;
                if !matches!(checks, Checks::Proven) {
                    self.slice_bounds(|| a.dup(size, 32), offset, len);
                }
                Ok((a.bin(ptr, ADD, offset), len))
            }
            Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } => {
                if let Some((base, cut, end)) = joined_prefix(args) {
                    let (base, cut, end) = (scope.vars[&base], scope.vars[&cut], scope.vars[&end]);
                    a.check_prefix(base, end);
                    a.dup(cut, 32);
                    a.dup(end, 32);
                    a.push_word(1);
                    a.op(ADD);
                    a.op(LT);
                    a.require_top();
                    return Ok((a.add(base, 32), end));
                }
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

    fn slice_length(&self, scope: &Scope, args: &[Value], checks: &Checks) -> Result<Vec<Reg>> {
        let size = match &args[0].value {
            Expr::Constant(bytes) if args[0].ty == Ty::Bytes =>
                SequenceLength::Known(u32::try_from(bytes.len())?),
            Expr::Cast { value, check_width: false } if let Some(width) = values::width(&value.ty)
                && analysis::discardable(value, &Default::default()) && analysis::repeatable(value) =>
                SequenceLength::Known(width),
            _ => SequenceLength::AtPointer(self.read_operand(scope, &args[0])?),
        };
        let offset = self.read_operand(scope, &args[1])?;
        let len = self.expr(scope, &args[2])?;
        if !matches!(checks, Checks::Proven) {
            self.slice_bounds(|| match size {
                SequenceLength::Known(n) => self.a.push_word(n),
                SequenceLength::AtPointer(ptr) => self.a.load_word(ptr),
            }, offset, len);
        }
        Ok(vec![len])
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

    fn extend_sequence(&self, ptr: Reg, array: bool, size: u32, emit: impl FnOnce(&Asm)) -> Result<Reg> {
        let a = &self.a;
        let len = a.length(ptr);
        let payload = a.scale(len, array);
        let from = a.add(ptr, 32);
        let result = a.copy(HP);
        a.dup(len, 32);
        a.push_word(if array { 1 } else { size });
        a.op(ADD);
        a.dup(from, 4);
        a.dup(payload, 4);
        a.op(DUP);
        emit(a);
        a.dup(HP, 32);
        a.push_word(size.checked_add(32).context("sequence suffix too large")?);
        a.op(ADD);
        a.dup(payload, 32);
        a.op(ADD);
        a.store(HP);
        Ok(result)
    }

    fn build_bytes(&self, scope: &Scope, op: Builtin, args: &[Value], required: bool) -> Result<Vec<Reg>> {
        let a = &self.a;
        let x = self.read_operand(scope, &args[0])?;
        if scope.jumps.is_some() && op == Builtin::Concat && let Expr::Constant(data) = &args[1].value {
            return Ok(vec![self.extend_sequence(x, false, u32::try_from(data.len())?, |a| a.push(data))?]);
        }
        let mut parts = Vec::with_capacity(2);
        if op == Builtin::Slice && zero(&args[1]) {
            let len = self.read_operand(scope, &args[2])?;
            if required { a.check_prefix(x, len); }
            parts.push((a.add(x, 32), len));
        } else if op == Builtin::Slice {
            let y = self.read_operand(scope, &args[1])?;
            let len = self.read_operand(scope, &args[2])?;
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
            let y = self.read_operand(scope, &args[1])?;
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
            if scope.jumps.is_some() {
                let item = self.read_operand(scope, item)?;
                self.extend_sequence(ptr, true, 32, |a| a.dup(item, 32))?
            } else {
                let item = self.expr(scope, item)?;
                a.concat(ptr, a.sequence(&[item]), true)
            }
        } else {
            let len = a.length(ptr);
            if required { a.require(a.bin(a.num(0), LT, len)); }
            a.slice(ptr, a.num(0), a.bin(len, SUB, a.num(1)), true, false)
        };
        self.replace(place, value);
        Ok(Vec::new())
    }

    fn prefix_length(&self, scope: &Scope, value: &Value, size: usize, required: bool) -> Result<(Reg, u32)> {
        let a = &self.a;
        let len = self.read_operand(scope, value)?;
        let size = u32::try_from(size)?;
        if required {
            a.dup(len, 32);
            a.push_word(size.checked_add(1).context("slice too large")?);
            a.op(LT);
            a.require_top();
        }
        Ok((len, size))
    }

    fn literal_prefix(&self, scope: &Scope, args: &[Value], required: bool) -> Result<Vec<Reg>> {
        let Expr::Constant(data) = &args[0].value else { bail!("expected literal bytes") };
        let a = &self.a;
        let (len, size) = self.prefix_length(scope, &args[2], data.len(), required)?;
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
    pub(super) fn check_prefix(&self, base: Reg, len: Reg) {
        self.dup(len, 32);
        self.load_word(base);
        self.push_word(1);
        self.op(ADD);
        self.op(LT);
        self.require_top();
    }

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
