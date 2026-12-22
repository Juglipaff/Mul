use super::*;
use crate::codegen::mutation::Counted;

fn appended(stmt: &Stmt, id: Local) -> Option<&Value> {
    let Stmt::Expr(Value {value:Expr::Call {target:Target::Builtin(Builtin::Push),args,..},..})=stmt
        else {return None};
    if !matches!(args[0].value,Expr::Local(k) if k==id) {return None;}
    let item=&args[1];
    if references(item,id) || !matches!(item.value,Expr::Call {target:Target::Constructor,..}) {
        return None;
    }
    Some(item)
}

fn collect_records(body: &mut Block) {
    let mut out=Vec::with_capacity(body.len());
    for stmt in std::mem::take(body) {
        if let Some(Stmt::Decl {binding,value:Value {value:Expr::Array(items),ty:Ty::Array(_,None),..}})=out.last_mut()
            && let Some(item)=appended(&stmt,*binding)
            && reusable(item)
        {
            let mut item=item.clone();
            resolve(&mut item,&HashMap::new());
            items.push(item);
            continue;
        }
        out.push(stmt);
    }
    *body=out;
}

fn read_only(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Halt(_) | Stmt::Revert(_) | Stmt::Return(_) => true,
        Stmt::If {then_body,else_branch,..} => then_body.iter().all(read_only)
            && else_branch.as_deref().is_none_or(read_only),
        Stmt::Block(body) => body.iter().all(read_only),
        _ => false,
    }
}

#[derive(Default)]
struct Column {
    field: Option<usize>,
    escaped: bool,
}

impl Column {
    fn rewrite(&mut self, v: &mut Value, id: Local, fields: &[Value]) {
        if let Expr::Field {base,index}=&v.value
            && let Expr::Index {base:array,index:at,check_bounds}=&base.value
            && matches!(array.value,Expr::Local(k) if k==id)
        {
            if self.field.is_some_and(|f|f!=*index) || values::width(&fields[*index].ty).is_none() {
                self.escaped=true;
                return;
            }
            self.field=Some(*index);
            let ty=Ty::Array(Box::new(v.ty.clone()),None);
            let mut at=at.clone();
            self.rewrite(&mut at,id,fields);
            v.value=Expr::Index {
                base:Box::new(Value {origin:array.origin.clone(),ty,value:Expr::Local(id)}),index:at,check_bounds:*check_bounds
            };
            return;
        }
        if let Expr::Call {target:Target::Builtin(Builtin::Len),args,..}=&v.value
            && matches!(args[0].value,Expr::Local(k) if k==id)
        {
            return;
        }
        if matches!(v.value,Expr::Local(k) if k==id) {self.escaped=true;}
        analysis::children(v,|child|self.rewrite(child,id,fields));
    }
}

fn project_builder(body: &mut [Stmt]) {
    let [Stmt::Decl {binding,value},init,Stmt::While(inner),tail @ ..]=body else {return};
    if !matches!(&value.value,Expr::Array(items) if items.is_empty()) || !tail.iter().all(read_only) {
        return;
    }
    let Some(counted)=Counted::parse(inner) else {return};
    if !counted.zero_based(std::slice::from_ref(init)) {return;}
    let [stmt]=counted.steps else {return};
    let Some(item)=appended(stmt,*binding) else {return};
    let Expr::Call {args:fields,..}=&item.value else {return};
    if !fields.iter().all(|field| stable(field) || mutation::scalar(field)) {return;}
    let mut column=Column::default();
    let mut rewritten=tail.to_vec();
    for stmt in &mut rewritten {
        analysis::values_mut(stmt,&mut |v|column.rewrite(v,*binding,fields));
    }
    let Some(index)=column.field else {return};
    if column.escaped {return;}
    let selected=fields[index].clone();
    let ty=Ty::Array(Box::new(selected.ty.clone()),None);
    let Stmt::Expr(Value {value:Expr::Call {args,..},..})=&mut inner[1] else {unreachable!()};
    value.ty=ty.clone();
    args[0].ty=ty.clone();
    args[1]=selected;
    for stmt in &mut rewritten {
        analysis::values_mut(stmt,&mut |v|inline::substitute(v,&[*binding],&[Value {origin:value.origin.clone(),ty:ty.clone(),value:Expr::Local(*binding)}]));
    }
    tail.clone_from_slice(&rewritten);
}

pub(super) fn simplify(body: &mut Block) {
    collect_records(body);
    for i in 0..body.len() {
        project_builder(&mut body[i..]);
    }
}

fn operand(v: &Value) -> bool {
    matches!(v.value,Expr::Local(_) | Expr::Constant(_))
}

pub(super) struct Submission {
    target: Value,
    amount: Value,
    bubble: bool,
    exit: u8,
}

impl Submission {
    fn parse(tail: &[Stmt]) -> Option<Self> {
        let [Stmt::TupleDecl {bindings,value},Stmt::If {condition,then_body,else_branch:None},end]=tail
            else {return None};
        let [status,data]=bindings.as_slice() else {return None};
        let Expr::Call {target:Target::Builtin(Builtin::Call),args,..}=&value.value else {return None};
        if !operand(&args[0]) || !operand(&args[1]) {return None;}
        let Expr::Unary {op:Token::Not,operand}=&condition.value else {return None};
        if !matches!(operand.value,Expr::Local(k) if k==*status) {return None;}
        let bubble=match then_body.as_slice() {
            [Stmt::Revert(None)] => false,
            [Stmt::Revert(Some(Value {value:Expr::Local(k),..}))] if k==data => true,
            _ => return None,
        };
        let (result,exit)=match end {
            Stmt::Halt(Some(v)) => (v, RETURN),
            Stmt::Revert(Some(v)) => (v, REVERT),
            _ => return None,
        };
        let Expr::Cast {value:raw,..}=&result.value else {return None};
        if values::width(&result.ty)!=Some(32) || !matches!(raw.value,Expr::Local(k) if k==*data) {
            return None;
        }
        Some(Self {target:args[0].clone(),amount:args[1].clone(),bubble,exit})
    }

    pub(super) fn direct(tail: &[Stmt], id: Local) -> Option<Self> {
        let call = Self::parse(tail)?;
        let Stmt::TupleDecl { value, .. } = &tail[0] else { return None };
        let Expr::Call { args, .. } = &value.value else { return None };
        if !call.bubble || analysis::local(&args[2]) != Some(id)
            || literal(&call.target).is_none() || literal(&call.amount).is_none()
        { return None; }
        Some(call)
    }

    pub(super) fn literal_call(&self, a: &Asm, start: u32, size: Option<Reg>, fixed: u32) {
        a.push(literal(&self.target).unwrap());
        a.push(literal(&self.amount).unwrap());
        if let Some(size) = size { a.dup(size,4); }
        else { a.push(&fixed.to_be_bytes()); }
        a.op(CALL);
        let success = a.label();
        a.branch_top(success);
        a.pair(SCRATCH,4,SWAP);
        a.push(&start.to_be_bytes());
        a.pair(HP+28,4,SWAP);
        a.exit_reply_bytes(REVERT);
        a.mark(success);
        a.push(&[0;28]);
        a.push_parts(&32u32.to_be_bytes(), &[0;28]);
        a.op(EQ);
        a.require_top();
        a.pair(start+4,32,self.exit);
    }

    fn finish(&self, genr: &Generator<'_>, scope: &Scope, size: Reg, start: Reg) -> Result<()> {
        let a=&genr.a;
        genr.stack(scope,&self.target,20,1)?;
        genr.stack(scope,&self.amount,32,21)?;
        a.dup(size,4);
        a.op(CALL);
        a.pair(SCRATCH, 5, SWAP);
        a.pair(SCRATCH+4, 1, DUP);
        if self.bubble {
            let success=a.label();
            a.branch_top(success);
            a.exit_reply_bytes(REVERT);
            a.mark(success);
        } else {
            a.require_top();
        }
        a.require_reply_word();
        a.dup(start,4);
        a.push(&32u32.to_be_bytes());
        a.op(self.exit);
        Ok(())
    }
}

struct Read<'a> {
    binding: Local,
    args: &'a [Value],
}

fn read_word<'a>(scope: &Scope, steps: &'a [Stmt]) -> Option<Read<'a>> {
    let [Stmt::TupleDecl {bindings,value},alias @ ..]=steps else {return None};
    let [_,data]=bindings.as_slice() else {return None};
    let plan=scope.responses.get(data)?;
    if !plan.guard || plan.status || plan.accumulate.is_some() ||
        plan.projection!=Some(responses::Projection::Word) {return None;}
    let Expr::Call {target:Target::Builtin(Builtin::Call),args,..}=&value.value else {return None};
    if !operand(&args[0]) || !operand(&args[1]) {return None;}
    if literal(&args[2]).is_none() && !layout(&args[2]).is_some_and(|l|l.words.iter().all(|(_,v)|stable(v))) {
        return None;
    }
    let binding=match alias {
        [] => *data,
        [Stmt::Decl {binding,value}] if matches!(value.value,Expr::Local(k) if k==*data) => *binding,
        _ => return None,
    };
    Some(Read {binding,args})
}

impl Generator<'_> {
    pub(super) fn stream_batch(&self, scope: &Scope, prefix: &[Stmt], body: &Block, tail: &[Stmt],
        plan: &Layout<'_>, selector: Option<[u8;4]>) -> Result<bool>
    {
        let Some(submit)=Submission::parse(tail) else {return Ok(false)};
        let Some(counted)=Counted::parse(body) else {return Ok(false)};
        if !counted.zero_based(prefix) {return Ok(false);}
        let [before @ ..,Stmt::Expr(_)] = counted.steps else {return Ok(false)};
        let read=if before.is_empty() {None} else {
            let Some(read)=read_word(scope,before) else {return Ok(false)};
            Some(read)
        };
        let mut reply=None;
        for &(pos,v) in &plan.words {
            if !stable(v) {return Ok(false);}
            if let Expr::Local(k)=v.value && read.as_ref().is_some_and(|r|r.binding==k) {
                if reply.replace(pos).is_some() {return Ok(false);}
            } else if !available(v,scope) {return Ok(false);}
        }
        if read.is_some()!=reply.is_some() {return Ok(false);}
        let width=plan.len()?;
        let stride=width.checked_add(32).context("batch element too large")?;
        let header=if selector.is_some() {68} else {64};
        let a=&self.a;
        let mark=a.checkpoint();
        let count=self.expr(scope,counted.limit)?;
        let start=if submit.bubble {a.add(HP,4)} else {HP};
        let offset=a.scale(count,true);
        a.dup(count,32);
        a.push_word(stride);
        a.op(MUL);
        let stop=a.take();
        let size=a.add(stop,header);
        a.dup(count,32);
        a.push_word(1);
        a.op(SUB);
        let last=a.take();
        if submit.bubble {a.push(&[0;4]);}
        if let Some(sig)=selector {a.push(&sig);}
        a.push_word(32);
        a.dup(count,32);
        let ready=a.label();
        a.dup(count,32);
        a.push_word(0);
        a.op(EQ);
        a.branch_top(ready);
        let offsets=a.label();
        a.mark(offsets);
        a.dup(offset,32);
        a.push_word(width);
        a.op(ADD);
        a.pair(offset, 32, SWAP);
        a.dup(offset,32);
        a.dup(stop,32);
        a.op(LT);
        a.branch_top(offsets);
        let rows=a.label();
        a.mark(rows);
        let mut cursor=0;
        for &(pos,v) in &plan.words {
            if cursor<pos {a.push(&plan.data[cursor..pos]);}
            if let Some(read)=&read && reply==Some(pos) {
                self.checked_word(scope,read.args,None)?;
            } else {
                self.stack(scope,v,32,1)?;
            }
            cursor=pos+32;
        }
        if cursor<plan.data.len() {a.push(&plan.data[cursor..]);}
        counted.advance(a,scope,true);
        a.dup(last,32);
        a.op(LT);
        a.branch_top(rows);
        a.mark(ready);
        submit.finish(self,scope,size,start)?;
        a.release(mark,&[]);
        Ok(true)
    }
}

fn available(v: &Value, scope: &Scope) -> bool {
    let mut known=true;
    analysis::visit(v,&mut |e| {
        if let Expr::Local(k)=e {known &= scope.vars.contains_key(k);}
    });
    known
}
