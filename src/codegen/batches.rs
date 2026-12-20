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

struct GuardedBatch<'a> {
    selector: &'a Value,
    encoded: &'a Value,
    native: &'a Value,
    fallback: &'a Value,
    params: Vec<(Local, &'a Value)>,
    count: Local,
    index: Local,
    start: Local,
    length: Value,
    fields: Vec<Value>,
    source: &'a [u8],
    packed: Block,
}

fn bounded(v: &Value) -> Option<usize> {
    literal(v).and_then(number).or_else(|| number(literal(operands(v, Token::BitAnd)?.1)?))
}

impl<'a> GuardedBatch<'a> {
    fn parse(body: &'a [Stmt]) -> Option<Self> {
        use analysis::local;
        let [Stmt::Decl { binding: key, value: selector },
            Stmt::If { condition, then_body, else_branch: None }, Stmt::Halt(Some(fallback))] = body
            else { return None };
        let (mode, zero) = operands(condition, Token::NotEq)?;
        if selector.ty != Ty::Uint || !mutation::scalar(selector) || local(mode)? != *key
            || number(literal(zero)?)? != 0 || literal(fallback).is_none() { return None; }
        let [prefix @ .., Stmt::Decl { binding: rows, value: initial },
            Stmt::Decl { binding: index, value: first }, Stmt::While(steps),
            Stmt::If { condition: encode, then_body: yes, else_branch: None },
            Stmt::If { condition: output, then_body: no, else_branch: None }] = then_body.as_slice()
            else { return None };
        let (a, encoded) = operands(encode, Token::EqEq)?;
        let (b, native) = operands(output, Token::EqEq)?;
        if local(a)? != *key || local(b)? != *key || literal(encoded).is_none() || literal(native).is_none()
            || !matches!(&initial.value, Expr::Array(items) if items.is_empty())
            || number(literal(first)?)? != 0 || first.ty != Ty::Uint { return None; }
        let [Stmt::Halt(Some(raw))] = no.as_slice() else { return None };
        let [Stmt::Halt(Some(payload))] = yes.as_slice() else { return None };
        let Expr::Call { target: Target::Encode { .. }, args, .. } = &payload.value else { return None };
        if args.len() != 1 || local(&args[0])? != *rows || local(raw)? != *rows { return None; }
        let [Stmt::If { condition: stop, then_body: done, else_branch: None },
            Stmt::Assign { target, value }, temps @ .., push] = steps.as_slice() else { return None };
        let (i, limit) = operands(stop, Token::EqEq)?;
        let count = local(limit)?;
        let (old, one) = operands(value, Token::Plus)?;
        if local(i)? != *index || !matches!(done.as_slice(), [Stmt::Break]) || local(target)? != *index
            || local(old)? != *index || number(literal(one)?)? != 1 { return None; }
        let mut params = Vec::new();
        let mut buffer = None;
        for stmt in prefix {
            let Stmt::Decl { binding, value } = stmt else { return None };
            if value.ty == Ty::Bytes && buffer.is_none() {
                buffer = Some((*binding, literal(value)?));
            } else if mutation::scalar(value) && available(value, &Scope::default()) {
                params.push((*binding, value));
            } else { return None; }
        }
        let (pool, source) = buffer?;
        let param = |id| params.iter().find(|(x, _)| *x == id).map(|p| p.1);
        if bounded(param(count)?)? > u16::MAX as usize || source.len() > u32::MAX as usize { return None; }
        let mut item = appended(push, *rows)?.clone();
        for stmt in temps.iter().rev() {
            let Stmt::Decl { binding, value } = stmt else { return None };
            if !expressions::stackable(value) || analysis::uses(&item, *binding) != 1 { return None; }
            inline::substitute(&mut item, &[*binding], std::slice::from_ref(value));
        }
        if references(&item, *key) { return None; }
        let Expr::Call { args, .. } = &item.value else { return None };
        let (tail, fields) = args.split_last()?;
        if fields.len() > 32 || !fields.iter().all(mutation::scalar) { return None; }
        let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &tail.value else { return None };
        let [data, offset, length] = args.as_slice() else { return None };
        if local(data)? != pool { return None; }
        let start = local(offset)?;
        let (maximum, cut) = operands(length, Token::Minus)?;
        let width = local(maximum)?;
        let (factor, divisor) = operands(cut, Token::Percent)?;
        let (base, add) = operands(divisor, Token::Plus)?;
        if !mutation::scalar(factor) || local(base)? != width || number(literal(add)?)? != 1
            || bounded(param(width)?)? > 255 || bounded(param(start)?)? > 255
        { return None; }
        let mut packed = then_body[..then_body.len()-2].to_vec();
        packed.push(yes[0].clone());
        Some(Self { selector, encoded, native, fallback, params, count, index: *index,
            start, length: length.clone(), fields: fields.to_vec(), source, packed })
    }
}

impl Generator<'_> {
    pub(in crate::codegen) fn guarded_batch_entry(&self, body: &[Stmt]) -> Result<bool> {
        let Some(plan) = GuardedBatch::parse(body) else { return Ok(false) };
        let a = &self.a;
        let scope = Scope::default();
        let Some((source, bits)) = operands(plan.selector, Token::Shr) else { return Ok(false) };
        let Some(shift) = literal(bits).and_then(number).filter(|&n| n < 224) else { return Ok(false) };
        let Some(tag) = literal(plan.encoded).and_then(number) else { return Ok(false) };
        let Some(other) = literal(plan.native).and_then(number) else { return Ok(false) };
        if tag == 0 || tag >= other || !matches!(source.value, Expr::Call {target:Target::Builtin(Builtin::CallValue),..})
            || plan.fallback.ty != Ty::Bytes || !Self::supports_single_tail(&plan.packed) { return Ok(false); }
        let Some(lane) = plan.params.iter().find(|(k,_)| *k == plan.count).and_then(|(_,v)| input_byte(v))
            else { return Ok(false) };
        let base = a.reg_group(plan.params.len() as u32);
        let regs = std::array::from_fn(|_| a.reg());
        let raw = a.peak();
        let fallback = a.label();
        let encoded = a.label();
        let output = literal(plan.fallback).unwrap();
        let blank = Self::empty_single_tail(&plan.packed);
        let fast_empty = lane == 31 && shift >= 8 && output == blank;
        let threshold = |word: usize,target| {
            let bytes = (num_bigint::BigUint::from(word) << shift).to_bytes_be();
            a.push_parts(&[0;32][bytes.len()..], &bytes);
            a.op(LT);
            a.branch_top(target);
        };
        a.op(CALLVALUE);
        if fast_empty {
            let nonempty = a.label();
            let check = a.label();
            a.branch_top(nonempty);
            a.push(&[0]);
            threshold(other,fallback);
            a.jump(check);
            a.mark(nonempty);
            a.push(&[0]);
            threshold(1,fallback);
            a.op(CALLVALUE);
            threshold(other,encoded);
            a.mark(check);
        } else {
            threshold(1,fallback);
            a.op(CALLVALUE);
            threshold(other,encoded);
        }
        self.stack(&scope,plan.selector,32,0)?;
        self.stack(&scope,plan.native,32,32)?;
        a.op(EQ);
        let native = a.label();
        a.branch_top(native);
        a.mark(encoded);
        a.op(CALLVALUE);
        let live = a.label();
        a.pair(raw+lane,1,DUP);
        a.branch_top(live);
        if fast_empty {
            a.pair(raw,32,POP);
            a.jump(fallback);
        } else {
            a.push_word(shift as u32);
            a.op(SHR);
            a.push_word(tag as u32);
            a.op(EQ);
            let empty = a.label();
            a.branch_top(empty);
            a.jump(fallback);
            a.mark(empty);
            a.push_parts(&(blank.len() as u32).to_le_bytes(),&blank);
            a.pair(raw,blank.len() as u32+4,RETURN);
        }
        a.mark(native);
        self.guarded_native(&plan,base,regs)?;
        a.mark(fallback);
        let len = u32::try_from(output.len())?;
        a.push_parts(&len.to_le_bytes(), output);
        a.pair(raw,len.checked_add(4).context("output too large")?,RETURN);
        a.mark(live);
        self.guarded_single_tail(&plan.packed, Some((plan.selector, plan.encoded, fallback)))
    }

    fn guarded_native(&self, plan: &GuardedBatch<'_>, base: Reg, regs: [Reg;6]) -> Result<()> {
        let a = &self.a;
        let [index,data,width,output,size,total] = regs;
        let mut scope = Scope::default();
        for (_, value) in &plan.params { self.stack(&scope, value, 32, 0)?; }
        let params = plan.params.len() as u32*32;
        a.pair(base,params,SWAP);
        a.pop_top(params);
        for (pos, (id, _)) in plan.params.iter().enumerate() {
            scope.vars.insert(*id, base + 32 * pos as u32);
        }
        let count = scope.vars[&plan.count];
        scope.vars.insert(plan.index, index);
        a.push_word(1);
        a.store(index);
        let start = scope.vars[&plan.start];
        a.dup(HP,32);
        a.dup(start,32);
        a.op(ADD);
        a.store(data);
        let fixed = 4 + plan.fields.iter().map(|field| values::width(&field.ty).unwrap()).sum::<u32>();
        a.push(plan.source);
        a.bump(plan.source.len() as u32);
        a.set(output,HP);
        a.push_prefix(count);
        a.bump(4);
        let head = a.label();
        let done = a.label();
        a.mark(head);
        a.dup(index, 32);
        a.dup(count, 32);
        a.op(GT);
        a.branch_top(done);
        self.stack(&scope, &plan.length, 32, 0)?;
        a.store(width);
        a.dup(width, 32);
        a.dup(start, 32);
        a.op(ADD);
        a.push_word(plan.source.len() as u32);
        a.op(GT);
        let failed = a.label();
        a.branch_top(failed);
        a.dup(width,32);
        a.push_word(fixed);
        a.op(ADD);
        a.store(size);
        a.dup(size,32);
        a.push_word(4);
        a.op(ADD);
        a.store(total);
        a.push_prefix(size);
        let mut depth = 4;
        for field in &plan.fields {
            let n = values::width(&field.ty).unwrap();
            self.stack(&scope, field, n, depth)?;
            depth += n;
        }
        a.push_prefix(width);
        a.dup(data, 4);
        a.dup(width, 4);
        a.op(DUP);
        a.advance(total);
        a.dup(index, 32);
        a.push_word(1);
        a.op(ADD);
        a.store(index);
        a.jump(head);
        a.mark(failed);
        a.pair(0, 0, REVERT);
        a.mark(done);
        a.dup(HP,32);
        a.dup(output,32);
        a.op(SUB);
        a.store(total);
        a.dup(output, 4);
        a.dup(total, 4);
        a.op(RETURN);
        Ok(())
    }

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
