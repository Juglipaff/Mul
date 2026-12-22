use super::*;
use analysis::local;
use crate::ir::Builtin;
#[path = "updates.rs"]
mod updates;

pub(super) fn scalar(v: &Value) -> bool {
    match &v.value {
        Expr::Constant(_) | Expr::Local(_) => values::width(&v.ty).is_some(),
        Expr::Call {target:Target::Builtin(Builtin::CallValue | Builtin::Caller | Builtin::SelfAddress),..} => true,
        Expr::Unary {operand,..} => scalar(operand),
        Expr::Binary {left,right,check_divisor:false,..} => scalar(left) && scalar(right),
        _ => false,
    }
}

fn integer(v: &Value) -> Option<u32> {
    let Expr::Constant(data)=&v.value else {return None};
    if data.len()!=32 || data[..28]!=[0;28] {return None;}
    Some(u32::from_be_bytes(data[28..].try_into().ok()?))
}

fn push(stmt: &Stmt) -> Option<(Local,&Value)> {
    let Stmt::Expr(Value {value:Expr::Call {target:Target::Builtin(Builtin::Push),args,..},..})=stmt else {return None};
    Some((local(&args[0])?,&args[1]))
}

fn builder_value(value: &Value) -> bool {
    match &value.value {
        Expr::Local(_) | Expr::Constant(_) => true,
        Expr::Call { target: Target::Constructor, args, .. } => args.iter().all(builder_value),
        _ => scalar(value),
    }
}

fn expand_builder(stmt: &Stmt, functions: &[crate::ir::Function]) -> Option<Stmt> {
    let Stmt::Assign {target,value}=stmt else {return None};
    let Expr::Call {target:Target::Function(id),args,..}=&value.value else {return None};
    let f=functions.iter().find(|f|f.id==*id)?;
    let [action,Stmt::Return(ret)]=f.body.as_slice() else {return None};
    let first=*f.params.first()?;
    if ret.len()!=1 || local(&ret[0])!=Some(first) || local(args.first()?)?!=local(target)? {return None;}
    if !args[1..].iter().all(|v| matches!(v.value, Expr::Local(_)) || scalar(v)) {return None;}
    let action_body=match action {
        Stmt::If {condition,then_body,else_branch:None} if scalar(condition) && then_body.len()==1 => &then_body[0],
        _ => action,
    };
    let (dst,item)=push(action_body)?;
    if dst!=first || !builder_value(item) {return None;}
    for (param, arg) in f.params.iter().zip(args).skip(1) {
        if !matches!(arg.value, Expr::Local(_) | Expr::Constant(_)) {
            let condition = match action {
                Stmt::If { condition, .. } => analysis::uses(condition, *param),
                _ => 0,
            };
            if condition + analysis::uses(item, *param) > 1 { return None; }
        }
    }
    let mut expanded=action.clone();
    analysis::values_mut(&mut expanded,&mut |v|inline::substitute(v,&f.params,args));
    Some(expanded)
}

pub(super) fn inline_builders(program: &mut Program) {
    fn expand(body: &mut Block, functions: &[crate::ir::Function]) {
        for stmt in body {
            match stmt {
                Stmt::While(inner) | Stmt::Block(inner) => expand(inner,functions),
                Stmt::If {then_body,..} => expand(then_body,functions),
                _ => if let Some(new)=expand_builder(stmt,functions) {*stmt=new;},
            }
        }
    }
    expand(&mut program.body,&program.functions);
}

fn initializer(prefix: &[Stmt], id: Local) -> Option<&Value> {
    for stmt in prefix.iter().rev() {
        match stmt {
            Stmt::Decl {binding,value} if *binding==id => return Some(value),
            Stmt::Decl {..} | Stmt::TupleDecl {..} | Stmt::Reserve(_) => (),
            _ => break,
        }
    }
    None
}

pub(super) struct Counted<'a> {
    pub(super) id: Local,
    pub(super) limit: &'a Value,
    pub(super) steps: &'a [Stmt],
    ge: bool,
}

impl<'a> Counted<'a> {
    pub(super) fn parse(body: &'a [Stmt]) -> Option<Self> {
        let [Stmt::If {condition,then_body,else_branch:None},steps @ ..,Stmt::Assign {target,value}]=body else {return None};
        if !matches!(then_body.as_slice(),[Stmt::Break]) {return None;}
        let Expr::Binary {op:op @ (Token::EqEq|Token::Ge),left,right,..}=&condition.value else {return None};
        let id=local(left)?;
        if left.ty!=Ty::Uint || local(target)!=Some(id) || !scalar(right) {return None;}
        let Expr::Binary {op:Token::Plus,left:x,right:y,..}=&value.value else {return None};
        if local(x)!=Some(id) || integer(y)!=Some(1) {return None;}
        Some(Self {id,limit:right,steps,ge:*op==Token::Ge})
    }

    pub(super) fn zero_based(&self, prefix: &[Stmt]) -> bool {
        initializer(prefix,self.id).and_then(integer)==Some(0)
            && matches!(self.limit.value,Expr::Constant(_) | Expr::Call {target:Target::Builtin(Builtin::CallValue),..})
    }

    fn begin(&self, genr: &Generator<'_>, scope: &Scope) -> Result<(Label,Label)> {
        let a=&genr.a;
        let head=a.label();
        let end=a.label();
        a.mark(head);
        a.dup(scope.vars[&self.id],32);
        genr.stack(scope,self.limit,32,32)?;
        if self.ge {
            let enter=a.label();
            a.op(LT);
            a.branch_top(enter);
            a.jump(end);
            a.mark(enter);
        } else {
            a.op(EQ);
            a.branch_top(end);
        }
        Ok((head,end))
    }

    pub(super) fn advance(&self, a: &Asm, scope: &Scope, keep_old: bool) {
        let index=scope.vars[&self.id];
        a.dup(index,32);
        a.push_word(1);
        a.op(ADD);
        a.pair(index, 32, SWAP);
        if !keep_old {a.pop_top(32);}
    }
}

enum Item<'a> {
    Scalar(&'a Value,u32),
    Blob(&'a [u8]),
}

struct Append<'a> {
    dst: Local,
    item: Item<'a>,
    bytes: bool,
}

impl<'a> Append<'a> {
    fn parse(stmt: &'a Stmt, prefix: &'a [Stmt]) -> Option<Self> {
        if let Some((dst,v))=push(stmt) {
            if !scalar(v) {return None;}
            return Some(Self {dst,item:Item::Scalar(v,32),bytes:false});
        }
        let Stmt::Assign {target,value}=stmt else {return None};
        let dst=local(target)?;
        let Expr::Call {target:Target::Builtin(Builtin::Concat),args,..}=&value.value else {return None};
        if target.ty!=Ty::Bytes || local(&args[0])!=Some(dst) {return None;}
        let item=match &args[1].value {
            Expr::Cast {value,..} if scalar(value) => Item::Scalar(value,values::width(&value.ty)?),
            Expr::Constant(data) => Item::Blob(data),
            Expr::Local(id) if *id!=dst => {
                let Expr::Constant(data)=&initializer(prefix,*id)?.value else {return None};
                Item::Blob(data)
            }
            _ => return None,
        };
        Some(Self {dst,item,bytes:true})
    }

    fn emit(&self, genr: &Generator<'_>, scope: &Scope) -> Result<()> {
        let n=match self.item {
            Item::Scalar(v,n) => {genr.stack(scope,v,n,0)?;n}
            Item::Blob(data) => {genr.a.push(data);u32::try_from(data.len())?}
        };
        genr.a.bump(n);
        Ok(())
    }
}

impl Generator<'_> {
    fn skip_if(&self, scope: &Scope, test: &Value, truth: bool, skip: Label) -> Result<()> {
        let a=&self.a;
        if let Expr::Binary {op:op @ (Token::EqEq|Token::NotEq),left,right,..}=&test.value
            && scalar(left) && scalar(right) && (*op==Token::EqEq)==truth {
            self.stack(scope,left,32,0)?;
            self.stack(scope,right,32,32)?;
            a.op(EQ);
            a.branch_top(skip);
        } else {
            self.stack(scope,test,1,0)?;
            if truth {a.branch_top(skip);} else {
                let enter=a.label();
                a.branch_top(enter);
                a.jump(skip);
                a.mark(enter);
            }
        }
        Ok(())
    }

    fn stream(&self, scope: &Scope, prefix: &[Stmt], counted: &Counted<'_>, append: &Append<'_>,
        filter: Option<(&Value,bool)>, nested: Option<&Counted<'_>>) -> Result<()> {
        let a=&self.a;
        let mark=a.checkpoint();
        let ptr=scope.vars[&append.dst];
        if !buffers::fresh_tail(prefix,append.dst) {a.detach(ptr,append.bytes);}
        let fused=filter.is_none() && nested.is_none()
            && matches!(append.item,Item::Scalar(x,32) if local(x)==Some(counted.id));
        let initial=fused.then(||a.copy(scope.vars[&counted.id]));
        let (head,end)=counted.begin(self,scope)?;
        let next=a.label();
        if let Some((test,truth))=filter {self.skip_if(scope,test,truth,next)?;}
        if let Some(inner)=nested {
            let mut child=scope.clone();
            child.vars.insert(inner.id,a.num(0));
            let (inner_head,inner_end)=inner.begin(self,&child)?;
            append.emit(self,&child)?;
            inner.advance(a,&child,false);
            a.jump(inner_head);
            a.mark(inner_end);
        } else if !fused {
            append.emit(self,scope)?;
        }
        a.mark(next);
        counted.advance(a,scope,fused);
        a.jump(head);
        a.mark(end);
        if let Some(old)=initial {
            a.dup(HP,32);
            a.dup(scope.vars[&counted.id],32);
            a.dup(old,32);
            a.op(SUB);
            a.push_word(32);
            a.op(MUL);
            a.op(ADD);
            a.store(HP);
        }
        a.dup(HP,32);
        a.dup(ptr,32);
        a.op(SUB);
        a.push_word(32);
        a.op(SUB);
        if !append.bytes {a.push_word(5);a.op(SHR);}
        a.store_at(ptr);
        a.release(mark,&[]);
        Ok(())
    }

    fn fill_prefix(&self, scope: &Scope, prefix: &[Stmt], loop_: &Counted<'_>, dst: Local) -> Result<()> {
        let a=&self.a;
        let mark=a.checkpoint();
        let ptr=scope.vars[&dst];
        if !buffers::fresh_tail(prefix,dst) {a.detach(ptr,false);}
        a.load_word(ptr);
        self.stack(scope,loop_.limit,32,32)?;
        a.op(LT);
        let fail=a.label();
        let done=a.label();
        a.branch_top(fail);
        let start=a.add(ptr,32);
        self.stack(scope,loop_.limit,32,0)?;
        a.push_word(32);
        a.op(MUL);
        let size=a.take();
        let (head,end)=loop_.begin(self,scope)?;
        loop_.advance(a,scope,true);
        a.jump(head);
        a.mark(end);
        a.dup(start,4);
        a.dup(size,4);
        a.op(SWAP);
        a.dup(HP,4);
        a.dup(size,4);
        a.op(POP);
        a.jump(done);
        a.mark(fail);
        a.pair(0, 0, REVERT);
        a.mark(done);
        a.release(mark,&[]);
        Ok(())
    }
}

fn normalized(body: &Block) -> Option<Block> {
    let [guard,Stmt::Decl {binding,value},inc,Stmt::If {condition,then_body,else_branch:None},append]=body.as_slice() else {return None};
    if !matches!(then_body.as_slice(),[Stmt::Continue]) || !scalar(condition) {return None;}
    let id=local(value)?;
    let Stmt::Assign {target,..}=inc else {return None};
    if local(target)!=Some(id) || !scalar(push(append)?.1) {return None;}
    let mut action=Stmt::If {condition:condition.clone(),then_body:vec![append.clone()],else_branch:None};
    let mut depends=false;
    analysis::values_mut(&mut action,&mut |v| {
        depends |= analysis::references(v, id);
        inline::substitute(v,&[*binding],std::slice::from_ref(value));
    });
    if depends {return None;}
    Some(vec![guard.clone(),action,inc.clone()])
}

impl Generator<'_> {
    pub(super) fn range_digest(&self, body: &[Stmt]) -> Result<bool> {
        use crate::abi::Slot;
        let [Stmt::Decl { binding: array, value: init }, Stmt::Decl { binding: i, .. },
            Stmt::While(inner), Stmt::Halt(Some(result))] = body else { return Ok(false) };
        let Expr::Array(items) = &init.value else { return Ok(false) };
        let Some(range) = Counted::parse(inner) else { return Ok(false) };
        let [step] = range.steps else { return Ok(false) };
        if range.id != *i || !range.zero_based(&body[..2]) { return Ok(false); }
        let digest = match &result.value {
            Expr::Cast { value, .. } if values::width(&result.ty) == Some(32) => value.as_ref(),
            _ => return Ok(false),
        };
        let Expr::Call { target: Target::Builtin(Builtin::Keccak), args, .. } = &digest.value
            else { return Ok(false) };
        let Expr::Call { target: Target::Encode { slots, selector: None }, args, .. } = &args[0].value
            else { return Ok(false) };
        if !matches!(slots.as_slice(), [Slot::Array(t, None)] if **t == Slot::Uint(256))
            || local(&args[0]) != Some(*array) { return Ok(false); }
        let fixed = match step {
            Stmt::Assign { target, value } if local(value) == Some(*i)
                && matches!(&target.value, Expr::Index { base, index, .. }
                    if local(base) == Some(*array) && local(index) == Some(*i))
                && items.iter().all(|item| integer(item) == Some(0)) => Some(u32::try_from(items.len())?),
            _ if items.is_empty() && push(step).is_some_and(|(id, v)| id == *array && local(v) == Some(*i)) => None,
            _ => return Ok(false),
        };
        let a = &self.a;
        let mut scope = Scope::default();
        scope.vars.insert(*i, SCRATCH);
        if let Some(n) = fixed {
            if n > (u32::MAX - 64) / 32 { return Ok(false); }
            self.stack(&scope, range.limit, 32, 0)?;
            a.push_word(n + 1);
            a.op(LT);
            a.require_top();
            a.push_word(n);
            self.stack(&scope, range.limit, 32, 32)?;
            a.op(SUB);
            a.push_word(32);
            a.op(MUL);
            a.store(LINK);
        }
        a.push_word(32);
        if let Some(n) = fixed { a.push_word(n); } else { self.stack(&scope, range.limit, 32, 0)?; }
        let (head, end) = range.begin(self, &scope)?;
        range.advance(a, &scope, true);
        a.jump(head);
        a.mark(end);
        if let Some(n) = fixed {
            a.op(ADDRESS);
            a.push(&u32::MAX.to_be_bytes());
            a.dup(LINK, 4);
            a.op(EXTCODECOPY);
            a.pair(a.peak(), 64 + n * 32, SHA3);
        } else {
            a.dup(SCRATCH, 32);
            a.push_word(32);
            a.op(MUL);
            a.push_word(64);
            a.op(ADD);
            a.pair(SCRATCH, 32, SWAP);
            a.dup(HP, 4);
            a.dup(SCRATCH, 4);
            a.op(SHA3);
        }
        a.pair(SCRATCH, 32, SWAP);
        a.pair(SCRATCH, 32, RETURN);
        Ok(true)
    }

    pub(super) fn range_builder(&self, scope: &mut Scope, body: &[Stmt]) -> Result<bool> {
        let [Stmt::Decl {binding:dst,value:empty},Stmt::Decl {binding:id,value:zero},Stmt::While(inner),..]=body
            else {return Ok(false)};
        if !matches!(&empty.value,Expr::Array(items) if items.is_empty())
            && !matches!(&empty.value,Expr::Constant(data) if data.is_empty()) {return Ok(false);}
        let Some(loop_)=Counted::parse(inner) else {return Ok(false)};
        if loop_.id!=*id || integer(zero)!=Some(0) ||
            !matches!(loop_.limit.value,Expr::Constant(_) | Expr::Call {target:Target::Builtin(Builtin::CallValue),..}) {
            return Ok(false);
        }
        let [step]=loop_.steps else {return Ok(false)};
        let Some(append)=Append::parse(step,&[]) else {return Ok(false)};
        if append.dst!=*dst {return Ok(false);}
        let Item::Scalar(item,32)=append.item else {return Ok(false)};
        let transform=match &item.value {
            Expr::Local(k) if k==id => None,
            Expr::Binary {op,left,right,..} if local(left)==Some(*id) && integer(right).is_some() => {
                let opcode=match op {
                    Token::Plus => ADD,
                    Token::Minus => SUB,
                    Token::Star => MUL,
                    _ => return Ok(false),
                };
                Some((opcode,right.as_ref()))
            }
            _ => return Ok(false),
        };
        let a=&self.a;
        let index=a.zeroed_reg();
        scope.vars.insert(*id,index);
        self.stack(scope,loop_.limit,32,0)?;
        if append.bytes {a.push_word(32);a.op(MUL);}
        let (head,end)=loop_.begin(self,scope)?;
        loop_.advance(a,scope,true);
        if let Some((opcode,rhs))=transform {
            self.stack(scope,rhs,32,32)?;
            a.op(opcode);
        }
        a.jump(head);
        a.mark(end);
        a.dup(HP,32);
        a.dup(index,32);
        a.push_word(32);
        a.op(MUL);
        a.op(ADD);
        a.push_word(32);
        a.op(ADD);
        a.pair(HP, 32, SWAP);
        scope.vars.insert(*dst,a.take());
        Ok(true)
    }

    pub(super) fn mutation_loop(&self, scope: &Scope, prefix: &[Stmt], body: &Block) -> Result<bool> {
        let rotated=normalized(body);
        let Some(loop_)=Counted::parse(rotated.as_ref().unwrap_or(body)) else {return Ok(false)};
        let steps=loop_.steps;
        match steps {
            [stmt] if let Some(append)=Append::parse(stmt,prefix) => {
                self.stream(scope,prefix,&loop_,&append,None,None)?;
            }
            [Stmt::Assign {target,value}] if let Expr::Index {base,index,..}=&target.value
                && local(index)==Some(loop_.id) && local(value)==Some(loop_.id)
                && let Some(dst)=local(base) && loop_.zero_based(prefix) => {
                self.fill_prefix(scope,prefix,&loop_,dst)?;
            }
            [Stmt::Decl {binding,value},Stmt::While(inner)] if integer(value)==Some(0)
                && let Some(inner)=Counted::parse(inner) && inner.id==*binding
                && let [item]=inner.steps && let Some(append)=Append::parse(item,prefix) => {
                self.stream(scope,prefix,&loop_,&append,None,Some(&inner))?;
            }
            [Stmt::If {condition,then_body,else_branch}] if scalar(condition)
                && let [item]=then_body.as_slice() && let Some(append)=Append::parse(item,prefix) => {
                if let Some(other)=else_branch {
                    let Stmt::Block(other)=other.as_ref() else {return Ok(false)};
                    let [stmt]=other.as_slice() else {return Ok(false)};
                    let Some(second)=Append::parse(stmt,prefix) else {return Ok(false)};
                    if !loop_.zero_based(prefix) || append.dst==second.dst || second.bytes || append.bytes {
                        return Ok(false);
                    }
                    self.stream(scope,prefix,&loop_,&append,Some((condition,false)),None)?;
                    self.a.push_word(0);
                    self.a.store(scope.vars[&loop_.id]);
                    self.stream(scope,&[],&loop_,&second,Some((condition,true)),None)?;
                } else {
                    self.stream(scope,prefix,&loop_,&append,Some((condition,rotated.is_some())),None)?;
                }
            }
            [Stmt::Decl {binding,value},stmt] if scalar(value)
                && let Some((dst,item))=push(stmt) && local(item)==Some(*binding) => {
                let append=Append {dst,item:Item::Scalar(value,32),bytes:false};
                self.stream(scope,prefix,&loop_,&append,None,None)?;
            }
            _ => return self.update_loop(scope,prefix,&loop_),
        }
        Ok(true)
    }
}

fn record_field(target: &Value) -> Option<(Local, &Value, bool, usize)> {
    let Expr::Field { base, index: field } = &target.value else { return None };
    let Expr::Index { base, index, check_bounds } = &base.value else { return None };
    Some((local(base)?, index, *check_bounds, *field))
}

fn last_field(target: &Value, id: Local) -> Option<usize> {
    let (array, index, _, field) = record_field(target)?;
    let Expr::Binary { op: Token::Minus, left, right, .. } = &index.value else { return None };
    let Expr::Call { target: Target::Builtin(Builtin::Len), args, .. } = &left.value else { return None };
    (array == id && local(&args[0]) == Some(id) && integer(right) == Some(1)).then_some(field)
}

pub(super) fn updated_item(id: Local, stream: Local, item: &Value, edit: &Stmt) -> Option<Value> {
    let Stmt::Assign { target, value } = edit else { return None };
    let field = last_field(target, id)?;
    let mut update = value.clone();
    let Expr::Binary { op: Token::Plus | Token::Minus | Token::Star, left, right, .. } = &mut update.value
        else { return None };
    if last_field(left, id)? != field || !expressions::stackable(right)
        || analysis::references(right, id) || analysis::references(right, stream)
        || !(scalar(right) || matches!(&right.value, Expr::Call { target: Target::Builtin(Builtin::Len), .. }))
    { return None; }
    let mut row = item.clone();
    let Expr::Call { target: Target::Constructor, args, .. } = &mut row.value else { return None };
    if !args.iter().all(|arg| expressions::stackable(arg) || local(arg).is_some()) { return None; }
    **left = args.get(field)?.clone();
    args[field] = update;
    Some(row)
}

struct PromotedField<'a> {
    table: Local,
    index: &'a Value,
    field: usize,
    destination: &'a Value,
    cached: Value,
}

impl PromotedField<'_> {
    fn substitute(&self, value: &mut Value) {
        if let Some((table, index, _, field)) = record_field(value)
            && table == self.table && field == self.field && dce::same_scalar(index, self.index)
        {
            *value = self.cached.clone();
        } else {
            analysis::children(value, |child| self.substitute(child));
        }
    }

    fn commit(&self) -> Stmt {
        Stmt::Assign { target: self.destination.clone(), value: self.cached.clone() }
    }

    fn rewrite(&self, steps: &[Stmt]) -> Option<Block> {
        let mut block = Vec::with_capacity(steps.len());
        for step in steps {
            match step {
                Stmt::Assign { target, value } if local(value) == Some(self.table) => {
                    if local(target)? == self.table { return None; }
                    block.push(self.commit());
                    block.push(step.clone());
                }
                Stmt::Assign { .. } => {
                    let mut assignment = step.clone();
                    analysis::values_mut(&mut assignment, &mut |value| self.substitute(value));
                    let Stmt::Assign { target, value } = &assignment else { unreachable!() };
                    if local(target).is_none() || !scalar(value) { return None; }
                    block.push(assignment);
                }
                Stmt::If { condition, then_body, else_branch: None } => {
                    let mut condition = condition.clone();
                    self.substitute(&mut condition);
                    if !scalar(&condition) { return None; }
                    block.push(Stmt::If { condition, then_body: self.rewrite(then_body)?, else_branch: None });
                }
                _ => return None,
            }
        }
        Some(block)
    }
}

fn indexed_increment<'a>(actions: &'a [Stmt], id: Local, fields: &[Ty]) -> Option<(u32, &'a Value)> {
    let [init @ Stmt::Decl { .. }, Stmt::While(body)] = actions else { return None };
    let counted = Counted::parse(body)?;
    if !counted.zero_based(std::slice::from_ref(init)) { return None; }
    let (table, column, heap::WordFold::AddIndex) = heap::WordFold::parse(counted.steps, counted.id)?
        else { return None };
    if table != id || fields.get(column)? != &Ty::Uint { return None; }
    let offset = fields[..column].iter().try_fold(0, |n, ty| Some(n + values::width(ty)?))?;
    Some((offset, counted.limit))
}

fn trims_records(body: &[Stmt], id: Local) -> bool {
    body.iter().all(|stmt| match stmt {
        Stmt::While(inner) => trims_records(inner, id),
        Stmt::Expr(Value { value: Expr::Call { target: Target::Builtin(Builtin::Pop), args, .. }, .. })
            if local(&args[0]) == Some(id) => true,
        _ => abi::record_access(std::slice::from_ref(stmt), id, None),
    })
}

impl Generator<'_> {
    pub(super) fn constant_record_tail(
        &self, raw: &[u8], fields: &[crate::abi::Slot], binding: Local, rest: &[Stmt],
    ) -> Result<bool> {
        let Some(bytes) = raw.get(60..64) else { return Ok(false) };
        let count = u32::from_be_bytes(bytes.try_into()?);
        let length = u32::try_from(raw.len())?;
        let Some(end) = length.checked_add(4) else { return Ok(false) };
        self.record_snapshot(&Scope::default(), &binding, fields, rest, |a| {
            a.push(raw);
            let mut operands = [0; 56];
            operands[19] = 4;
            operands[52..].copy_from_slice(&length.to_be_bytes());
            a.push(&operands);
            a.op(CALL);
            a.require_top();
            a.dup(HP, 32);
            a.push_word(32);
            a.op(ADD);
            a.push_word(count);
            a.push_word(length);
            a.dup(HP, 32);
            a.push_word(end);
            a.op(ADD);
            a.pair(HP, 32, SWAP);
            let original = a.store_words(4);
            (original, original + 32, original + 64)
        })
    }

    pub(super) fn native_record_snapshot(&self, scope: &Scope, body: &[Stmt]) -> Result<bool> {
        if self.literal_snapshot(scope, body) { return Ok(true); }
        let [Stmt::Decl { binding, value }, rest @ ..] = body else { return Ok(false) };
        let Expr::Call { target: Target::Decode { slots, selector: None }, args, .. } = &value.value
            else { return Ok(false) };
        let [crate::abi::Slot::Array(elem, None)] = slots.as_slice() else { return Ok(false) };
        let Some(fields) = abi::record_fields(elem) else { return Ok(false) };
        let Some(raw) = local(&args[0]) else { return Ok(false) };
        self.record_snapshot(scope, binding, fields, rest, |a| {
            let input = scope.vars[&raw];
            let (_, count, len) = a.validate_records(input, fields, false);
            (a.add(input, 64), count, len)
        })
    }

    fn record_snapshot(
        &self, scope: &Scope, binding: &Local, fields: &[crate::abi::Slot], rest: &[Stmt],
        prepare: impl FnOnce(&Asm) -> (Reg, Reg, Reg),
    ) -> Result<bool> {
        let [Stmt::Decl { binding: saved, value: source }, steps @ .., Stmt::Halt(Some(exit))] = rest
            else { return Ok(false) };
        if local(source) != Some(*binding) || analysis::escapes(steps, &[*saved]) { return Ok(false); }
        let Ty::Array(row, None) = &source.ty else { return Ok(false) };
        if !self.fields.contains_key(row.as_ref()) || fields.iter().filter(|t| t.dynamic()).count() != 1 {
            return Ok(false);
        }
        let Expr::Call { target, args, .. } = &exit.value else { return Ok(false) };
        if args.len() != 2 || local(&args[0]) != Some(*saved) || local(&args[1]) != Some(*binding) {
            return Ok(false);
        }
        let (actions, trim, append) = match target {
            Target::Builtin(Builtin::Concat) if abi::record_access(steps, *binding, Some(fields)) =>
                (steps, None, None),
            Target::Constructor => {
                let Some((last, actions)) = steps.split_last() else { return Ok(false) };
                let Some((dst, item)) = push(last) else { return Ok(false) };
                if dst != *binding || analysis::references(item, *binding) { return Ok(false); }
                let (actions, trim) = match actions {
                    [rest @ .., Stmt::Assign { target, value: Value { value: Expr::Call {
                        target: Target::Builtin(Builtin::Slice), args, .. }, .. } }]
                        if local(target) == Some(*binding) && local(&args[0]) == Some(*binding)
                            && integer(&args[1]) == Some(0) && expressions::stackable(&args[2]) =>
                        (rest, Some(&args[2])),
                    _ => (actions, None),
                };
                if !trims_records(actions, *binding) { return Ok(false); }
                (actions, trim, Some(item))
            }
            _ => return Ok(false),
        };
        let a = &self.a;
        a.isolated(|| {
            let (original, count, len) = prepare(a);
            let mut inner = scope.clone();
            let width = fields.len() as u32 * 32;
            inner.record_views.insert(*binding, width);
            use values::SnapshotExit;
            if append.is_none()
                && let Some((offset, limit)) = indexed_increment(actions, *binding, &self.fields[row.as_ref()])
            {
                let stop = self.read_operand(scope, limit)?;
                let exit = SnapshotExit::AddIndex { offset, stop, length: len };
                return self.exit_record_snapshot(original, count, row, exit);
            }
            if let Some(item) = append
                && let Some(kept) = self.reduce_record_tail(&mut inner, *binding, original, count, actions, trim)?
            {
                let last = self.replacement_value(&inner, item)?;
                return self.exit_record_snapshot(original, count, row, SnapshotExit::Append { last, kept });
            }
            let current = a.copy(HP);
            a.append_mem(original, a.bin(len, SUB, a.num(32)));
            inner.vars.insert(*binding, current);
            for stmt in actions { self.statement(&mut inner, stmt)?; }
            if let Some(n) = trim {
                let size = self.read_operand(&inner, n)?;
                a.dup(size, 32);
                a.load_word(current);
                a.push_word(1);
                a.op(ADD);
                a.op(LT);
                a.require_top();
                a.write(current, size, 32);
            }
            let exit = if let Some(item) = append {
                let last = self.replacement_value(&inner, item)?;
                SnapshotExit::Append { last, kept: a.length(current) }
            } else { SnapshotExit::Concat { current } };
            self.exit_record_snapshot(original, count, row, exit)
        })?;
        Ok(true)
    }

    fn promote_record_field(&self, scope: &Scope, body: &Block) -> Result<bool> {
        let [guard @ Stmt::If { condition, then_body, else_branch: None }, steps @ ..] = body.as_slice()
            else { return Ok(false) };
        let Some(Stmt::Assign { target, .. }) = steps.first() else { return Ok(false) };
        let Some((table, index, _, field)) = record_field(target) else { return Ok(false) };
        if !matches!(then_body.as_slice(), [Stmt::Break]) || !scalar(condition)
            || values::width(&target.ty).is_none() || !scalar(index)
            || !scope.vars.contains_key(&table) || scope.record_views.contains_key(&table)
            || scope.owned_records.contains_key(&table)
            || analysis::writes(body).iter().any(|&id| analysis::references(index, id))
        { return Ok(false); }
        let Some(id) = scope.vars.keys().max().and_then(|key| key.checked_add(1)) else { return Ok(false) };
        let mut cached = target.clone();
        cached.value = Expr::Local(id);
        let field = PromotedField { table, index, field, destination: target, cached };
        let Some(mut block) = field.rewrite(steps) else { return Ok(false) };
        block.insert(0, guard.clone());
        let mark = self.a.checkpoint();
        let done = self.a.label();
        self.stack(scope, condition, 1, 0)?;
        self.a.branch_top(done);
        let mut inner = scope.clone();
        inner.vars.insert(id, self.expr(scope, target)?);
        self.emit_loop(&inner, &block)?;
        self.statement(&mut inner, &field.commit())?;
        self.a.mark(done);
        self.a.release(mark, &[]);
        Ok(true)
    }

    pub(super) fn record_loop(&self, scope: &Scope, body: &Block) -> Result<bool> {
        if self.promote_record_field(scope, body)? { return Ok(true); }
        for stmt in body {
            let Stmt::Assign { target, .. } = stmt else { continue };
            let Some((id, _, _, _)) = record_field(target) else { continue };
            if !scope.vars.contains_key(&id) || scope.record_views.contains_key(&id)
                || scope.owned_records.contains_key(&id) || !abi::record_access(body, id, Some(&[]))
            {
                continue;
            }
            if body.iter().any(|stmt| matches!(stmt, Stmt::If { .. } | Stmt::While(_) | Stmt::Block(_))
                && analysis::any_value(std::slice::from_ref(stmt), &|v, write| write && analysis::root(v) == Some(id)))
            {
                continue;
            }
            let mut inner = scope.clone();
            let mark = self.a.checkpoint();
            inner.owned_records.insert(id, (self.a.copy(HP), self.a.num(0)));
            self.emit_loop(&inner, body)?;
            self.a.release(mark, &[]);
            return Ok(true);
        }
        Ok(false)
    }

    pub(super) fn write_record_field(&self, scope: &Scope, address: Reg, target: &Value, value: &Value) -> Result<()> {
        let a = &self.a;
        if let Expr::Binary { op: op @ (Token::Plus | Token::Minus | Token::Star), left, right, .. } = &value.value
            && let Some((dst, i, _, field)) = record_field(target)
            && let Some((src, j, _, other)) = record_field(left)
            && dst == src && field == other && local(i).is_some() && local(i) == local(j)
            && expressions::stackable(right)
        {
            a.load_word(address);
            self.stack(scope, right, 32, 32)?;
            a.op(opcode::binary(op, &left.ty)?);
            a.store_at(address);
        } else {
            let rhs = self.expr(scope, value)?;
            a.write(address, rhs, 32);
        }
        Ok(())
    }

    pub(super) fn record_address(&self, scope: &Scope, node: &Value, write: bool) -> Result<Option<Reg>> {
        let Some((id, index, checked, field)) = record_field(node) else { return Ok(None) };
        let wire = scope.record_views.get(&id);
        let owner = scope.owned_records.get(&id);
        if wire.is_none() && owner.is_none() { return Ok(None); }
        let a = &self.a;
        let ptr = scope.vars[&id];
        if expressions::stackable(index) {
            self.stack(scope, index, 32, 0)?;
        } else {
            a.dup(self.expr(scope, index)?, 32);
        }
        let mut offset = field as u32 * 32;
        if let Some(&(limit, latest)) = owner.filter(|_| write) {
            let i = a.take();
            if checked {
                a.dup(i, 32);
                a.load_word(ptr);
                a.op(LT);
                a.require_top();
            }
            a.ensure_private(ptr, limit);
            a.dup(i, 32);
            a.word_address(ptr);
            let slot = a.take();
            let row = a.length(slot);
            let ready = a.label();
            a.dup(row, 32);
            a.dup(limit, 32);
            a.op(LT);
            let copy = a.label();
            a.branch_top(copy);
            a.jump(ready);
            a.mark(copy);
            let Expr::Field { base, .. } = &node.value else { unreachable!() };
            let size = 32 * (self.fields[&base.ty].len() as u32 + 1);
            a.set(latest, HP);
            a.dup(row, 4);
            a.push(&size.to_be_bytes());
            a.op(DUP);
            a.bump(size);
            a.set(row, latest);
            a.write(slot, row, 32);
            a.mark(ready);
            a.dup(row, 32);
        } else {
            a.stack_element(ptr, checked, 0);
            if let Some(&width) = wire {
                a.dup(ptr, 32);
                a.op(ADD);
                if node.ty == Ty::Bytes { offset = width; }
            }
        }
        a.push_word(32 + offset);
        a.op(ADD);
        Ok(Some(a.take()))
    }

    pub(super) fn replacement_value(&self, scope: &Scope, value: &Value) -> Result<Reg> {
        let Expr::Call { target: Target::Constructor, args, .. } = &value.value
            else { return self.expr(scope, value) };
        if let Some((tail, fields)) = args.split_last()
            && args.len() <= 16 && fields.iter().all(scalar)
            && tail.ty == Ty::Bytes
            && matches!(tail.value, Expr::Call { target: Target::Builtin(Builtin::Slice), .. })
        {
            let a = &self.a;
            let (payload, len) = self.hash_range(scope, tail)?;
            let row = a.copy(HP);
            let header = a.add(row, (args.len() as u32 + 1) * 32);
            a.push_word(args.len() as u32);
            for (i, field) in fields.iter().enumerate() {
                self.stack(scope, field, 32, (i as u32 + 1) * 32)?;
            }
            a.dup(header, 32);
            a.dup(len, 32);
            a.dup(payload, 4);
            a.dup(len, 4);
            a.op(DUP);
            a.dup(header, 32);
            a.push_word(32);
            a.op(ADD);
            a.dup(len, 32);
            a.op(ADD);
            a.store(HP);
            return Ok(row);
        }
        if args.len() > 16 || !args.iter().all(|v| expressions::stackable(v) || local(v).is_some() || (v.ty == Ty::Bytes
            && matches!(&v.value, Expr::Cast { value, .. } if scalar(value)))) {
            return self.expr(scope, value);
        }
        let a = &self.a;
        let row = a.copy(HP);
        let mut size = (args.len() as u32 + 1)*32;
        a.push_word(args.len() as u32);
        for (i, arg) in args.iter().enumerate() {
            if arg.ty == Ty::Bytes && let Expr::Cast { value, .. } = &arg.value {
                a.dup(row, 32);
                a.push_word(size);
                a.op(ADD);
                size += 32 + values::width(&value.ty).context("missing scalar width")?;
            } else if let Some(id) = local(arg) {
                a.dup(scope.vars[&id], 32);
            } else {
                self.stack(scope, arg, 32, (i as u32+1)*32)?;
            }
        }
        let mut depth = (args.len() as u32 + 1)*32;
        for arg in args {
            if arg.ty == Ty::Bytes && let Expr::Cast { value, .. } = &arg.value {
                let width = values::width(&value.ty).context("missing scalar width")?;
                a.push_word(width);
                self.stack(scope, value, width, depth+32)?;
                depth += 32+width;
            }
        }
        a.bump(size);
        Ok(row)
    }

    fn append_record_field(&self, dst: Reg, ty: &Ty, field: usize, suffix: &[u8]) -> Result<()> {
        let a = &self.a;
        let words = self.fields[ty].len() as u32 + 1;
        a.isolated(|| {
            let first = a.read_words(dst, words);
            let bytes = first + (field as u32 + 1) * 32;
            let len = a.length(bytes);
            let payload = a.add(bytes, 32);
            a.dup(HP, 32);
            a.push_word(words * 32);
            a.op(ADD);
            a.store(bytes);
            a.set(dst, HP);
            a.pair(first, words * 32, DUP);
            a.dup(len, 32);
            a.push_word(suffix.len() as u32);
            a.op(ADD);
            a.dup(payload, 4);
            a.dup(len, 4);
            a.op(DUP);
            a.push(suffix);
            a.dup(bytes, 32);
            a.dup(len, 32);
            a.op(ADD);
            a.push_word(32 + suffix.len() as u32);
            a.op(ADD);
            a.store(HP);
            Ok(())
        })
    }

    pub(super) fn replace_child(&self, scope: &Scope, prefix: &[Stmt], target: &Value, value: &Value,
        private: Option<Local>) -> Result<bool> {
        let base = match &target.value {
            Expr::Index { base, .. } | Expr::Field { base, .. } => base,
            _ => return Ok(false),
        };
        let Some(id) = local(base) else { return Ok(false) };
        if scope.record_views.contains_key(&id) || scope.reserved.contains(&id)
            || scope.owned_records.contains_key(&id) {
            return Ok(false);
        }
        if scope.jumps.is_some() && value.ty == Ty::Bytes
            && let Expr::Field { index, .. } = &target.value
            && let Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } = &value.value
            && let Expr::Field { base: source, index: field } = &args[0].value
            && index == field && local(source) == Some(id)
            && let Expr::Constant(suffix) = &args[1].value
            && !suffix.is_empty() && suffix.len() <= 256 && self.fields[&base.ty].len() <= 16
        {
            self.append_record_field(scope.vars[&id], &base.ty, *index, suffix)?;
            return Ok(true);
        }
        let fresh = private == Some(id) || prefix.iter().rev().find_map(|stmt| match stmt {
            Stmt::Decl { binding, value } if *binding == id =>
                Some(matches!(value.value, Expr::Array(_) | Expr::Call { target: Target::Constructor, .. })),
            _ if analysis::escapes(std::slice::from_ref(stmt), &[id]) => Some(false),
            _ => None,
        }).unwrap_or(false);
        let a = &self.a;
        let mark = a.checkpoint();
        let ptr = scope.vars[&id];
        let index = if let Expr::Index { index, check_bounds, .. } = &target.value {
            let i = self.expr(scope, index)?;
            if *check_bounds {
                a.dup(i, 32);
                a.load_word(ptr);
                a.op(LT);
                a.require_top();
            }
            Some(i)
        } else {
            None
        };
        let rhs = if private == Some(id) || scope.jumps.is_some() { self.replacement_value(scope, value)? }
            else { self.expr(scope, value)? };
        let address = if let Some(i) = index {
            if !fresh { a.detach(ptr, false); }
            a.dup(i, 32);
            a.word_address(ptr);
            a.take()
        } else {
            let Expr::Field { index, .. } = &target.value else { unreachable!() };
            if !fresh {
                let size = 32 * (self.fields[&base.ty].len() as u32 + 1);
                let copy = a.copy(HP);
                a.dup(ptr, 4);
                a.push(&size.to_be_bytes());
                a.op(DUP);
                a.bump(size);
                a.set(ptr, copy);
            }
            a.add(ptr, 32 * (*index as u32 + 1))
        };
        a.write(address, rhs, 32);
        a.release(mark, &[]);
        Ok(true)
    }

    pub(super) fn edit_inserted(&self, scope: &Scope, prefix: &[Stmt], stmt: &Stmt) -> Result<bool> {
        let Stmt::Assign { target, value } = stmt else { return Ok(false) };
        if scope.jumps.is_some() && matches!(value.ty, Ty::Struct { .. })
            && let Some(dst) = local(target) && !scope.reserved.contains(&dst)
            && let Expr::Index { base, index, check_bounds } = &value.value
            && let Some(src) = local(base) && !scope.record_views.contains_key(&src)
            && expressions::stackable(index)
        {
            self.stack(scope, index, 32, 0)?;
            self.a.stack_element(scope.vars[&src], *check_bounds, 0);
            self.a.store(scope.vars[&dst]);
            return Ok(true);
        }
        if values::width(&target.ty).is_none() && self.replace_child(scope, prefix, target, value, None)? {
            return Ok(true);
        }
        let Some((id, index, _, field)) = record_field(target) else { return Ok(false) };
        let Expr::Binary { op: Token::Minus, left, right, .. } = &index.value else { return Ok(false) };
        if integer(right) != Some(1) || values::width(&target.ty).is_none()
            || !matches!(&left.value, Expr::Call { target: Target::Builtin(Builtin::Len), args, .. }
                if local(&args[0]) == Some(id)) { return Ok(false); }
        let Some(previous) = prefix.iter().rev().find(|s| analysis::escapes(std::slice::from_ref(*s), &[id]))
            else { return Ok(false) };
        if !matches!(push(previous), Some((dst, item)) if dst == id && matches!(item.value, Expr::Call { target: Target::Constructor, .. })) {
            return Ok(false);
        }
        let a = &self.a;
        let mark = a.checkpoint();
        let ptr = scope.vars[&id];
        a.load_word(ptr);
        a.push_word(32);
        a.op(MUL);
        a.dup(ptr, 32);
        a.op(ADD);
        a.store(SCRATCH);
        a.load_word(SCRATCH);
        a.push_word(32 * (field as u32 + 1));
        a.op(ADD);
        let addr = a.take();
        let rhs = self.expr(scope, value)?;
        a.write(addr, rhs, 32);
        a.release(mark, &[]);
        Ok(true)
    }
}

impl Asm {
    fn ensure_private(&self, ptr: Reg, limit: Reg) {
        let ready = self.label();
        self.dup(ptr, 32);
        self.dup(limit, 32);
        self.op(LT);
        let copy = self.label();
        self.branch_top(copy);
        self.jump(ready);
        self.mark(copy);
        self.detach(ptr, false);
        self.mark(ready);
    }
}
