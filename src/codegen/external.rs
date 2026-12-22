use super::*;
use crate::ir::Builtin;

enum Operand<'a> {
    Literal(&'a [u8]),
    Register(Reg),
}

impl Operand<'_> {
    fn emit(&self, a: &Asm, width: u32) {
        match self {
            Self::Literal(data) => a.push(data),
            Self::Register(r) => a.dup(*r,width),
        }
    }
}

enum Reply {
    Status,
    Length,
    Word,
    Bytes,
    Empty,
}

fn local(v: &Value,id: Local) -> bool {
    matches!(v.value,Expr::Local(key) if key==id)
}

pub(super) fn failure_guard(stmt: &Stmt,status: Local) -> bool {
    matches!(failure_payload(stmt, status), Some(None))
}

pub(super) fn failure_payload(stmt: &Stmt, status: Local) -> Option<Option<&[u8]>> {
    let Stmt::If { condition, then_body, else_branch: None } = stmt else { return None };
    let Expr::Unary { op: Token::Not, operand } = &condition.value else { return None };
    if !local(operand, status) { return None; }
    match then_body.as_slice() {
        [Stmt::Revert(None)] => Some(None),
        [Stmt::Revert(Some(Value { ty: Ty::Bytes, value: Expr::Constant(data), .. }))] => Some(Some(data)),
        _ => None,
    }
}

fn reply_word(v: &Value, data: Local) -> bool {
    matches!(&v.value,Expr::Cast {value,..} if local(value,data) && values::width(&v.ty)==Some(32))
}

fn exit(stmt: &Stmt,status: Local,data: Local) -> Option<(Reply,u8)> {
    let (value,op) = match stmt {
        Stmt::Halt(v) => (v, RETURN),
        Stmt::Revert(v) => (v, REVERT),
        _ => return None,
    };
    let Some(v) = value else {return Some((Reply::Empty,op))};
    let reply = match &v.value {
        Expr::Local(id) if *id==status => Reply::Status,
        Expr::Local(id) if *id==data => Reply::Bytes,
        Expr::Call {target:Target::Builtin(Builtin::Len),args,..} if local(&args[0],data) => Reply::Length,
        _ if reply_word(v,data) => Reply::Word,
        _ => return None,
    };
    Some((reply,op))
}

pub(super) fn direct(stmt: &Stmt,status: Local,data: Local) -> bool {
    exit(stmt,status,data).is_some() ||
        matches!(stmt,Stmt::Return(v) if matches!(v.as_slice(),[x] if reply_word(x,data)))
}

pub(super) fn is_identity(to: &[u8]) -> bool {
    to.len() == 20 && to[..19] == [0;19] && to[19] == 4
}

pub(super) struct SelectedInput {
    pub(super) id: Local,
    default: Vec<u8>,
    choices: Vec<(Value, Vec<u8>)>,
}

impl SelectedInput {
    pub(super) fn candidates(&self) -> impl Iterator<Item = &[u8]> {
        std::iter::once(self.default.as_slice())
            .chain(self.choices.iter().rev().map(|(_, data)| data.as_slice()))
    }

    fn dense_mask(&self) -> Option<&[u8]> {
        let mut mask = None;
        for (i, (condition, _)) in self.choices.iter().rev().enumerate() {
            let Expr::Binary { op: Token::EqEq, left, right, .. } = &condition.value else { return None };
            let Expr::Constant(tag) = &right.value else { return None };
            if tag.len() != 32 || tag[..28] != [0;28] || tag[28..] != u32::try_from(i+1).ok()?.to_be_bytes() {
                return None;
            }
            let Expr::Binary { op: Token::BitAnd, left, right, .. } = &left.value else { return None };
            if !matches!(left.value, Expr::Call { target: Target::Builtin(Builtin::CallValue), .. }) {
                return None;
            }
            let Expr::Constant(bits) = &right.value else { return None };
            if mask.replace(bits.as_slice()).is_some_and(|previous| previous != bits) { return None; }
        }
        mask
    }

    fn dispatch(&self, a: &Asm, mask: &[u8], packed: bool, emit: &impl Fn(&[u8],u32) -> Result<()>) -> Result<()> {
        const JUMP_BYTES: usize = 1 + size_of::<u32>();
        const REMAINING: u32 = 32 - JUMP_BYTES as u32;
        if packed && self.choices.len() < 32 / JUMP_BYTES && mask.len() == 32 && mask[..31] == [0;31] {
            let targets: Vec<_> = self.choices.iter().map(|_| a.label()).collect();
            a.push(&[0;32][..32 - JUMP_BYTES * (targets.len() + 1)]);
            for &label in &targets { a.address(&[1], label); }
            a.push(&[0;JUMP_BYTES]);
            a.push_word(8 * JUMP_BYTES as u32);
            a.push(mask);
            a.op(CALLVALUE);
            a.op(AND);
            a.op(MUL);
            a.op(SHR);
            a.op(JUMPI);
            emit(&self.default, REMAINING)?;
            for (label, (_, data)) in targets.into_iter().zip(&self.choices) {
                a.mark(label);
                emit(data, REMAINING)?;
            }
            return Ok(());
        }
        fn split(a: &Asm, input: &SelectedInput, mask: &[u8], fallback: Label,
            range: std::ops::Range<usize>, emit: &impl Fn(&[u8],u32) -> Result<()>) -> Result<()>
        {
            if range.len() == 1 {
                if range.start == 0 {
                    a.mark(fallback);
                    return emit(&input.default, 0);
                }
                if range.start > input.choices.len() {
                    a.jump(fallback);
                    return Ok(());
                }
                return emit(&input.choices[input.choices.len()-range.start].1, 0);
            }
            let mid = range.start + range.len().next_power_of_two()/2;
            let lower = a.label();
            a.op(CALLVALUE);
            a.push(mask);
            a.op(AND);
            a.push_word(u32::try_from(mid)?);
            a.op(LT);
            a.branch_top(lower);
            split(a, input, mask, fallback, mid..range.end, emit)?;
            a.mark(lower);
            split(a, input, mask, fallback, range.start..mid, emit)
        }
        split(a, self, mask, a.label(), 0..self.choices.len()+2, emit)
    }
}

impl SelectedInput {
    fn literal_assignment(stmt: &Stmt, binding: Local) -> Option<&[u8]> {
        let Stmt::Assign { target, value } = stmt else { return None };
        let Expr::Constant(data) = &value.value else { return None };
        (local(target, binding) && value.ty == Ty::Bytes).then_some(data.as_slice())
    }

    fn available(condition: &Value, binding: Local, scope: Option<&Scope>) -> bool {
        if !mutation::scalar(condition) { return false; }
        let mut available = true;
        analysis::visit(condition, &mut |expr| {
            if let Expr::Local(id) = expr {
                available &= *id != binding && scope.is_some_and(|s| s.vars.contains_key(id));
            }
        });
        available
    }

    fn parse<'a>(tail: &'a [Stmt], scope: Option<&Scope>) -> Option<(Self, &'a [Stmt])> {
        let [Stmt::Decl { binding, value }, rest @ ..] = tail else { return None };
        let Expr::Constant(default) = &value.value else { return None };
        if value.ty != Ty::Bytes { return None; }
        let mut fallback = default.as_slice();
        let mut groups = Vec::new();
        let mut after = rest;
        while let [first @ Stmt::If { .. }, remaining @ ..] = after {
            let mut branch = first;
            let mut arms = Vec::new();
            loop {
                match branch {
                    Stmt::If { condition, then_body, else_branch } => {
                        if !Self::available(condition, *binding, scope) { return None; }
                        let [assign] = then_body.as_slice() else { return None };
                        arms.push((condition, Self::literal_assignment(assign, *binding)?));
                        let Some(other) = else_branch.as_deref() else { break };
                        branch = other;
                    }
                    Stmt::Block(body) => match body.as_slice() {
                        [] => break,
                        [next] => branch = next,
                        _ => return None,
                    },
                    _ => {
                        fallback = Self::literal_assignment(branch, *binding)?;
                        groups.clear();
                        break;
                    }
                }
            }
            groups.push(arms);
            after = remaining;
        }
        if groups.is_empty() { return None; }
        Some((Self {
            id: *binding, default: fallback.to_vec(),
            choices: groups.into_iter().rev().flatten().map(|(v, data)| (v.clone(), data.to_vec())).collect(),
        }, after))
    }
}

impl Generator<'_> {
    pub(super) fn selected_input(&self, scope: &mut Scope, tail: &[Stmt]) -> Result<Option<usize>> {
        let Some((input, rest)) = SelectedInput::parse(tail, Some(scope)) else { return Ok(None) };
        let [Stmt::TupleDecl { value, .. }, after @ ..] = rest else { return Ok(None) };
        let Expr::Call { target: Target::Builtin(Builtin::Call), args, .. } = &value.value else { return Ok(None) };
        if !local(&args[2], input.id) || !args[..2].iter().all(|v| matches!(&v.value, Expr::Constant(_)))
            || analysis::escapes(after, &[input.id]) { return Ok(None); }
        scope.selected = Some(std::rc::Rc::new(input));
        Ok(Some(tail.len() - rest.len()))
    }

    pub(super) fn send_selected(&self, scope: &Scope, input: &SelectedInput, args: &[Value],
        prefix: u32, accumulator: Option<Reg>) -> Result<()>
    {
        let a = &self.a;
        let end = a.label();
        let emit = |data: &[u8]| -> Result<()> {
            let size = u32::try_from(data.len())?;
            if let Some(r) = accumulator { a.dup(r, 32); }
            a.push_parts(&[0; 32][..prefix as usize], data);
            let (Expr::Constant(to), Expr::Constant(amount)) = (&args[0].value, &args[1].value)
                else { bail!("expected constant call operands") };
            a.push(to);
            a.push_parts(amount, &size.to_be_bytes());
            Ok(())
        };
        let mut branches = Vec::new();
        for (condition, data) in &input.choices {
            let label = a.label();
            self.stack(scope, condition, 1, 0)?;
            a.branch_top(label);
            branches.push((label, data));
        }
        emit(&input.default)?;
        for (label, data) in branches {
            a.jump(end);
            a.mark(label);
            emit(data)?;
        }
        a.mark(end);
        a.op(CALL);
        Ok(())
    }

    pub(super) fn emit_choices(&self, input: &SelectedInput, emit: impl Fn(&[u8], u32) -> Result<()>) -> Result<()> {
        if let Some(mask) = input.dense_mask() {
            return input.dispatch(&self.a, mask, true, &emit);
        }
        let mut targets = Vec::new();
        for (condition, data) in &input.choices {
            let label = self.a.label();
            self.stack(&Scope::default(), condition, 1, 0)?;
            self.a.branch_top(label);
            targets.push((label, data));
        }
        emit(&input.default, 0)?;
        for (label, data) in targets {
            self.a.mark(label);
            emit(data, 0)?;
        }
        Ok(())
    }

    pub(super) fn selected_entry(&self, body: &[Stmt]) -> Result<bool> {
        let Some((input, rest)) = SelectedInput::parse(body, None) else { return self.identity_literal(body) };
        if let [Stmt::TupleDecl { bindings, value }, check, terminal] = rest
            && let [status, data] = bindings.as_slice()
            && let Expr::Call { target: Target::Builtin(Builtin::Call), args, .. } = &value.value
            && local(&args[2], input.id)
            && args[..2].iter().all(|v| matches!(v.value, Expr::Constant(_)))
            && failure_guard(check, *status)
            && let Some((Reply::Bytes, op)) = exit(terminal, *status, *data)
            && let Some(mask) = input.dense_mask()
        {
            self.forward_selected(&input, mask, args, op)?;
            return Ok(true);
        }
        let Some(plan) = SelectedReply::parse(input, rest) else { return Ok(false) };
        if self.identity_batch(&plan)? { return Ok(true); }
        self.a.reserve_prefix(ARGS);
        self.checked_batch_entry(&plan)
    }

    fn forward_selected(&self, input: &SelectedInput, mask: &[u8], args: &[Value], op: u8) -> Result<()> {
        let (Expr::Constant(to), Expr::Constant(amount)) = (&args[0].value, &args[1].value)
            else { bail!("expected constant call operands") };
        let a = &self.a;
        if !is_identity(to) { a.reserve_prefix(ARGS); }
        let dynamic = a.label();
        input.dispatch(a, mask, is_identity(to), &|data, extra| {
            let size = u32::try_from(data.len())?;
            let total = size.checked_add(4).context("call payload too large")?;
            a.push_parts(&size.to_le_bytes(), data);
            a.push(to);
            a.push_parts(amount, &size.to_be_bytes());
            a.op(CALL);
            if is_identity(to) {
                a.require_top();
                a.pair(a.peak() + extra, total, op);
                return Ok(());
            }
            a.pair(SCRATCH, 5, SWAP);
            a.dup(SCRATCH, 32);
            let mut expected = [0;32];
            expected[..4].copy_from_slice(&size.to_be_bytes());
            expected[4] = 1;
            a.push(&expected);
            a.op(EQ);
            let exact = a.label();
            a.branch_top(exact);
            a.jump(dynamic);
            a.mark(exact);
            a.pair(a.peak(), total, op);
            Ok(())
        })?;
        if is_identity(to) { return Ok(()); }
        a.mark(dynamic);
        a.pair(SCRATCH + 4, 1, DUP);
        a.require_top();
        a.exit_reply_bytes(op);
        Ok(())
    }

    fn operand<'a>(&self,scope: &Scope,v: &'a Value) -> Result<Operand<'a>> {
        Ok(match &v.value {
            Expr::Constant(data) => Operand::Literal(data),
            Expr::Local(id) => Operand::Register(scope.vars[id]),
            _ => Operand::Register(self.expr(scope,v)?),
        })
    }

    pub(super) fn send_raw(&self,scope: &Scope,args: &[Value],prefix: u32,accumulator: Option<Reg>) -> Result<()> {
        if let Some(input) = &scope.selected && local(&args[2], input.id) {
            return self.send_selected(scope, input, args, prefix, accumulator);
        }
        let a=&self.a;
        let to=self.operand(scope,&args[0])?;
        let value=self.operand(scope,&args[1])?;
        let input=&args[2];
        let begin = || {
            if let Some(reg) = accumulator { a.dup(reg,32); }
            if prefix!=0 { a.push(&[0;32][..prefix as usize]); }
        };
        let length;
        let len = if let Expr::Constant(data)=&input.value {
            length=u32::try_from(data.len())?.to_be_bytes();
            begin();
            if !data.is_empty() {a.push(data);}
            Operand::Literal(&length)
        } else if let Expr::Cast {value:scalar,..}=&input.value
            && input.ty==Ty::Bytes && expressions::stackable(scalar)
        {
            let size=values::width(&scalar.ty).context("scalar call input")?;
            length=size.to_be_bytes();
            begin();
            self.stack(scope,scalar,size,prefix+if accumulator.is_some() {32} else {0})?;
            Operand::Literal(&length)
        } else if let Some(layout)=abi_fold::layout(input) {
            let size=layout.len()?;
            let depth = prefix + if accumulator.is_some() {32} else {0};
            size.checked_add(depth).context("call payload too large")?;
            length=size.to_be_bytes();
            begin();
            layout.emit(self,scope,depth)?;
            Operand::Literal(&length)
        } else {
            let (start, len) = self.hash_range(scope, input)?;
            begin();
            a.dup(start,4);
            a.dup(len,4);
            a.op(DUP);
            Operand::Register(len)
        };
        to.emit(a,20);
        if let (Operand::Literal(amount),Operand::Literal(size)) = (&value,&len) {
            a.push_parts(amount, size);
        } else {
            value.emit(a,32);
            len.emit(a,4);
        }
        a.op(CALL);
        Ok(())
    }

    fn send(&self,scope: &Scope,args: &[Value],prefix: u32) -> Result<()> {
        self.send_raw(scope,args,prefix,None)?;
        self.a.pair(SCRATCH, 5, SWAP);
        Ok(())
    }

    pub(super) fn discard_call(&self,scope: &Scope,args: &[Value]) -> Result<()> {
        self.drop_response(scope, args, false)
    }

    pub(super) fn checked_word(&self, scope: &Scope, args: &[Value], accumulator: Option<Reg>) -> Result<()> {
        let a = &self.a;
        self.send_raw(scope,args,0,accumulator)?;
        let mut expected = [0;32];
        expected[..4].copy_from_slice(&32u32.to_be_bytes());
        expected[4] = 1;
        a.push(&[0;27]);
        a.push(&expected);
        a.op(EQ);
        a.require_top();
        Ok(())
    }

    pub(super) fn project_call(&self,scope: &mut Scope,value: &Value,status: Local,
        data: Local,plan: responses::Plan) -> Result<()> {
        use responses::Projection::*;
        let Expr::Call {args,..} = &value.value else { unreachable!() };
        let a = &self.a;
        let mark = a.checkpoint();
        let mut keep = Vec::new();
        if let Some((id,op)) = plan.accumulate {
            let target = scope.vars[&id];
            self.checked_word(scope,args,Some(target))?;
            a.op(op);
            a.store(target);
            a.release(mark,&[]);
            return Ok(());
        }
        let result = match plan.projection {
            Some(Word | Boolean) => {
                let r = self.project_word(scope, args, plan.guard)?;
                if plan.projection == Some(Boolean) {
                    a.dup(r, 32);
                    a.push_word(2);
                    a.op(LT);
                    a.require_top();
                }
                Some(r)
            }
            Some(Length) | None => {
                self.drop_response(scope, args, plan.guard)?;
                plan.projection.map(|_| {
                    a.reply_length();
                    a.take()
                })
            }
        };
        if let Some(r) = result {
            scope.vars.insert(data,r);
            keep.push(r);
        }
        if plan.status {
            if plan.guard {
                a.push_word(1);
            } else {
                a.push(&[0;31]);
                a.pair(SCRATCH+4, 1, DUP);
            }
            let flag = a.take();
            scope.vars.insert(status,flag);
            keep.push(flag);
        }
        a.release(mark,&keep);
        Ok(())
    }

    fn project_word(&self, scope: &Scope, args: &[Value], guard: bool) -> Result<Reg> {
        if guard {
            self.checked_word(scope, args, None)?;
            return Ok(self.a.take());
        }
        self.send(scope, args, 0)?;
        let result = self.a.reg();
        self.a.store_reply_word(result);
        Ok(result)
    }

    fn drop_response(&self, scope: &Scope, args: &[Value], guard: bool) -> Result<()> {
        if guard {
            self.send_raw(scope, args, 0, None)?;
            self.a.require_top();
            self.a.pair(SCRATCH, 4, SWAP);
            self.a.drop_trailer(4);
        } else {
            self.send(scope, args, 0)?;
            self.a.drop_trailer(5);
        }
        Ok(())
    }

    pub(super) fn external(&self,scope: &Scope,args: &[Value]) -> Result<Vec<Reg>> {
        self.send(scope,args,32)?;
        let result = self.save_reply(5);
        self.a.push(&[0;31]);
        self.a.pair(SCRATCH+4, 1, DUP);
        Ok(vec![self.a.take(),result])
    }

    pub(super) fn checked_bytes_call(&self, scope: &mut Scope, tail: &[Stmt]) -> Result<bool> {
        let [Stmt::TupleDecl { bindings, value }, check, rest @ ..] = tail else { return Ok(false) };
        let Expr::Call { target: Target::Builtin(Builtin::Call), args, .. } = &value.value else { return Ok(false) };
        let [status, data] = bindings.as_slice() else { return Ok(false) };
        if !failure_guard(check, *status) || analysis::escapes(rest, &[*status]) { return Ok(false); }
        let a = &self.a;
        let mark = a.checkpoint();
        self.send_raw(scope, args, 32, None)?;
        a.require_top();
        a.pair(SCRATCH, 4, SWAP);
        let result = self.save_reply(4);
        a.release(mark, &[result]);
        scope.vars.insert(*data, result);
        Ok(true)
    }

    pub(super) fn save_reply(&self, trailer: u32) -> Reg {
        let a=&self.a;
        a.dup(HP,32);
        a.reply_length();
        a.op(ADD);
        a.push_word(32 + trailer);
        a.op(ADD);
        a.pair(HP, 32, SWAP);
        let result=a.take();
        a.reply_length();
        a.dup(result,4);
        a.push(&32u32.to_be_bytes());
        a.op(SWAP);
        a.pop_top(32);
        result
    }

    pub(super) fn checked_boolean_call(&self, scope: &Scope, tail: &[Stmt]) -> Result<bool> {
        let [Stmt::TupleDecl { bindings, value },
            Stmt::If { condition, then_body, else_branch: None }, rest @ ..] = tail else { return Ok(false) };
        let Expr::Call { target: Target::Builtin(Builtin::Call), args, .. } = &value.value else { return Ok(false) };
        let [status, data] = bindings.as_slice() else { return Ok(false) };
        let Expr::Binary { op: Token::Or, left, right, .. } = &condition.value else { return Ok(false) };
        let Expr::Unary { op: Token::Not, operand: ok } = &left.value else { return Ok(false) };
        let Expr::Unary { op: Token::Not, operand: flag } = &right.value else { return Ok(false) };
        let Expr::Call { target: Target::Decode { slots, selector: None }, args: input, .. } = &flag.value
            else { return Ok(false) };
        if !local(ok, *status) || !local(&input[0], *data)
            || !matches!(slots.as_slice(), [crate::abi::Slot::Bool])
            || !matches!(then_body.as_slice(), [Stmt::Revert(_)])
            || analysis::escapes(then_body, bindings) || analysis::escapes(rest, bindings)
        {
            return Ok(false);
        }
        let a = &self.a;
        let mark = a.checkpoint();
        let success = a.label();
        let fail = a.label();
        let done = a.label();
        self.send_raw(scope, args, 0, None)?;
        a.branch_top(success);
        a.pair(SCRATCH, 4, SWAP);
        a.drop_trailer(4);
        a.jump(fail);
        a.mark(success);
        let mut expected = [0; 32];
        expected[..4].copy_from_slice(&32u32.to_be_bytes());
        a.push(&[0; 28]);
        a.push(&expected);
        a.op(EQ);
        a.require_top();
        a.load_word(HP);
        a.push_word(2);
        a.op(LT);
        a.require_top();
        a.push_word(1);
        a.op(EQ);
        a.branch_top(done);
        a.mark(fail);
        self.block(scope, then_body)?;
        a.mark(done);
        a.release(mark, &[]);
        Ok(true)
    }

    fn send_checked(&self,scope: &Scope,args: &[Value],prefix: u32,guard: bool) -> Result<()> {
        self.send(scope,args,prefix)?;
        if guard {
            self.a.pair(SCRATCH+4, 1, DUP);
            self.a.require_top();
        }
        Ok(())
    }

    pub(super) fn call_exit(&self,scope: &Scope,tail: &[Stmt]) -> Result<bool> {
        let [Stmt::TupleDecl {bindings,value},rest @ ..]=tail else {return Ok(false)};
        let Expr::Call {target:Target::Builtin(Builtin::Call),args,..}=&value.value else {return Ok(false)};
        let [status,data]=bindings.as_slice() else {return Ok(false)};
        let (guard,stmt)=match rest {
            [stmt] => (false,stmt),
            [check,stmt] if failure_guard(check,*status) => (true,stmt),
            _ => return Ok(false),
        };
        if let Stmt::Return(values) = stmt
            && let [v] = values.as_slice()
            && reply_word(v,*data)
        {
            self.send_checked(scope,args,0,guard)?;
            self.a.store_reply_word(ARGS);
            self.ret(scope,&[])?;
            return Ok(true);
        }
        let Some((reply,op))=exit(stmt,*status,*data) else {return Ok(false)};
        let a=&self.a;
        self.send_checked(scope,args,if matches!(reply,Reply::Bytes) {4} else {0},guard)?;
        match reply {
            Reply::Empty => a.pair(0,0,op),
            Reply::Status => a.pair(SCRATCH+4,1,op),
            Reply::Length => {
                a.reply_length();
                a.pair(SCRATCH, 32, SWAP);
                a.pair(SCRATCH,32,op);
            }
            Reply::Word => {
                a.require_reply_word();
                a.dup(HP,4);
                a.push(&32u32.to_be_bytes());
                a.op(op);
            }
            Reply::Bytes => a.exit_reply_bytes(op),
        }
        Ok(true)
    }
}

impl Asm {
    fn store_reply_word(&self, target: Reg) {
        self.require_reply_word();
        self.load_word(HP);
        self.pair(target, 32, SWAP);
        self.pop_top(32 + 5 + 32);
    }

    fn drop_trailer(&self, size: u32) {
        self.pop_top(size);
        self.dup(HP,4);
        self.pair(SCRATCH, 4, DUP);
        self.op(POP);
    }

    pub(super) fn exit_reply_bytes(&self, op: u8) {
        for i in (0..4).rev() { self.pair(SCRATCH+i, 1, DUP); }
        self.dup(HP,4);
        self.push(&4u32.to_be_bytes());
        self.op(SWAP);
        self.reply_length();
        self.push_word(4);
        self.op(ADD);
        self.pair(SCRATCH, 32, SWAP);
        self.dup(HP,4);
        self.dup(SCRATCH,4);
        self.op(op);
    }

    pub(super) fn require_reply_word(&self) {
        self.reply_length();
        self.push_word(32);
        self.op(EQ);
        self.require_top();
    }

    fn reply_length(&self) {
        self.push(&[0;28]);
        self.pair(SCRATCH, 4, DUP);
    }
}
