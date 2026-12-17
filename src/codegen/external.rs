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
    let Stmt::If {condition,then_body,else_branch:None} = stmt else {return false};
    matches!(then_body.as_slice(),[Stmt::Revert(None)])
        && matches!(&condition.value,Expr::Unary {op:Token::Not,operand} if local(operand,status))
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

impl Generator<'_> {
    fn operand<'a>(&self,scope: &Scope,v: &'a Value) -> Result<Operand<'a>> {
        Ok(match &v.value {
            Expr::Constant(data) => Operand::Literal(data),
            Expr::Local(id) => Operand::Register(scope.vars[id]),
            _ => Operand::Register(self.expr(scope,v)?),
        })
    }

    fn send_raw(&self,scope: &Scope,args: &[Value],prefix: u32,accumulator: Option<Reg>) -> Result<()> {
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
            let ptr=match input.value {
                Expr::Local(id) => scope.vars[&id],
                _ => self.expr(scope,input)?,
            };
            let len=a.length(ptr);
            let start=a.add(ptr,32);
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
        let a=&self.a;
        a.dup(HP,32);
        a.reply_length();
        a.op(ADD);
        a.push_word(37);
        a.op(ADD);
        a.pair(HP, 32, SWAP);
        let result=a.take();
        a.reply_length();
        a.dup(result,4);
        a.push(&32u32.to_be_bytes());
        a.op(SWAP);
        a.pop_top(32);
        a.push(&[0;31]);
        a.pair(SCRATCH+4, 1, DUP);
        Ok(vec![a.take(),result])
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
