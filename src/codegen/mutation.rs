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

fn expand_builder(stmt: &Stmt, functions: &[crate::ir::Function]) -> Option<Stmt> {
    let Stmt::Assign {target,value}=stmt else {return None};
    let Expr::Call {target:Target::Function(id),args,..}=&value.value else {return None};
    let f=functions.iter().find(|f|f.id==*id)?;
    let [action,Stmt::Return(ret)]=f.body.as_slice() else {return None};
    let first=*f.params.first()?;
    if ret.len()!=1 || local(&ret[0])!=Some(first) || local(args.first()?)?!=local(target)? {return None;}
    if !args[1..].iter().all(|v|matches!(v.value,Expr::Local(_) | Expr::Constant(_)) && scalar(v)) {return None;}
    let action_body=match action {
        Stmt::If {condition,then_body,else_branch:None} if scalar(condition) && then_body.len()==1 => &then_body[0],
        _ => action,
    };
    let (dst,item)=push(action_body)?;
    if dst!=first || !scalar(item) {return None;}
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
