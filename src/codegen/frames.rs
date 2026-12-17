use super::*;
use crate::ir::{Function, FunctionId};

#[derive(Default)]
pub(super) struct Plans {
    pub(super) inline: HashMap<FunctionId,Function>,
    pub(super) loops: HashMap<FunctionId,ScalarLoop>,
}

pub(super) struct ScalarLoop {
    condition: Value,
    seed: Value,
    next: Vec<Value>,
    reduction: Option<u8>,
}

impl ScalarLoop {
    fn analyze(f: &Function) -> Option<Self> {
        let [Stmt::If { condition,then_body,else_branch:None },Stmt::Return(step)] = f.body.as_slice()
            else { return None };
        let [Stmt::Return(base)] = then_body.as_slice() else { return None };
        let ([seed],[step]) = (base.as_slice(),step.as_slice()) else { return None };
        if !expressions::stackable(condition) || !expressions::stackable(seed) { return None; }
        let (call,reduction) = match &step.value {
            Expr::Binary { op,left,right,.. } if matches!(seed.value,Expr::Constant(_))
                && matches!(step.ty,Ty::Uint | Ty::Sint) => {
                let [param] = f.params.as_slice() else { return None };
                let call = if matches!(left.value,Expr::Local(id) if id==*param) {
                    right.as_ref()
                } else if matches!(right.value,Expr::Local(id) if id==*param) {
                    left.as_ref()
                } else { return None };
                let opcode = match op {
                    Token::Plus => ADD,
                    Token::Star => MUL,
                    Token::BitAnd => AND,
                    Token::BitOr => 0x2f,
                    Token::BitXor => 0x30,
                    _ => return None,
                };
                (call,Some(opcode))
            }
            _ => (step,None),
        };
        let Expr::Call { target:Target::Function(id),args,.. } = &call.value else { return None };
        if *id!=f.id || !args.iter().all(expressions::stackable) { return None; }
        Some(Self { condition:condition.clone(),seed:seed.clone(),next:args.clone(),reduction })
    }
}

fn inline_cost(body: &Block, known: &HashMap<FunctionId,usize>) -> Option<usize> {
    let mut cost = 0;
    for stmt in body {
        let value = match stmt {
            Stmt::Decl { value,.. } => value,
            Stmt::Assign { target,value } if matches!(target.value,Expr::Local(_)) => value,
            Stmt::Return(v) if v.len()==1 && expressions::stackable(&v[0]) => &v[0],
            Stmt::If { condition,then_body,else_branch:None } if expressions::stackable(condition) => {
                cost += inline_cost(then_body,known)?;
                condition
            }
            _ => return None,
        };
        if !expressions::stackable(value) {
            let Expr::Call { target:Target::Function(id),args,.. } = &value.value else { return None };
            if !args.iter().all(expressions::stackable) { return None; }
            cost += *known.get(id)?;
        }
        cost += 1;
        analysis::visit(value,&mut |_| cost+=1);
        if cost>48 { return None; }
    }
    Some(cost)
}

impl Plans {
    pub(super) fn new(program: &mut Program) -> Self {
        let mut plans = Self::default();
        let mut sites = HashMap::new();
        for body in std::iter::once(&mut program.body).chain(program.functions.iter_mut().map(|f| &mut f.body)) {
            for stmt in body {
                analysis::values_mut(stmt,&mut |value| analysis::visit(value,&mut |expr| {
                    if let Expr::Call { target:Target::Function(id),.. } = expr {
                        *sites.entry(*id).or_insert(0usize)+=1;
                    }
                }));
            }
        }
        let mut costs = HashMap::new();
        for f in &program.functions {
            if let Some(plan) = ScalarLoop::analyze(f) {
                plans.loops.insert(f.id,plan);
            }
        }
        loop {
            let count = costs.len();
            for f in &program.functions {
                if f.results!=1 || costs.contains_key(&f.id) || sites.get(&f.id)!=Some(&1) { continue; }
                if let Some(cost) = inline_cost(&f.body,&costs) {
                    costs.insert(f.id,cost);
                    plans.inline.insert(f.id,f.clone());
                }
            }
            if count==costs.len() { return plans; }
        }
    }
}

pub(super) fn local_results(body: &Block) -> bool {
    body.iter().any(|s| match s {
        Stmt::TupleDecl { value,.. } | Stmt::Decl { value,.. } =>
            values::width(&value.ty).is_none() && matches!(value.value,Expr::Call { target:Target::Function(_),.. }),
        _ => false,
    })
}

fn replacement(stmt: &Stmt, binding: Local) -> Option<(Option<&Value>,&Stmt)> {
    let (guard,write) = match stmt {
        Stmt::If { condition,then_body,else_branch:None }
            if then_body.len()==1 && expressions::stackable(condition) => (Some(condition),&then_body[0]),
        _ => (None,stmt),
    };
    let Stmt::Assign { target,value } = write else { return None };
    if !matches!(target.value,Expr::Local(id) if id==binding)
        || !matches!(value.value,Expr::Call { target:Target::Function(_),.. })
    { return None; }
    (!analysis::references(value, binding)).then_some((guard,write))
}

impl Generator<'_> {
    pub(super) fn replacements(&self, scope: &mut Scope, body: &[Stmt]) -> Result<Option<usize>> {
        let [decl,rest @ ..] = body else { return Ok(None) };
        let binding = match decl {
            Stmt::Decl { binding,value } if values::width(&value.ty).is_none() => *binding,
            Stmt::Reserve(binding) => *binding,
            _ => return Ok(None),
        };
        let writes = rest.iter().map_while(|s| replacement(s,binding)).collect::<Vec<_>>();
        if writes.len()<2 { return Ok(None); }
        self.statement(scope,decl)?;
        let a = &self.a;
        let mark = a.checkpoint();
        let base = a.copy(HP);
        for (guard,write) in &writes {
            let end = a.label();
            if let Some(condition) = guard {
                let yes = a.label();
                self.stack(scope,condition,1,0)?;
                a.branch_top(yes);
                a.jump(end);
                a.mark(yes);
            }
            a.rewind(base);
            self.statement(scope,write)?;
            a.mark(end);
        }
        a.release(mark,&[]);
        Ok(Some(1+writes.len()))
    }

    fn arguments(&self, scope: &Scope, args: &[Value]) -> Result<()> {
        if args.is_empty() { return Ok(()); }
        let a = &self.a;
        if args.iter().all(|v| expressions::stackable(v) || matches!(v.value,Expr::Local(_))) {
            for (i,v) in args.iter().enumerate() {
                if let Expr::Local(id) = v.value {
                    a.dup(scope.vars[&id],32);
                } else {
                    self.stack(scope,v,32,i as u32*32)?;
                }
            }
            let size = args.len() as u32*32;
            a.pair(ARGS,size,9);
            a.pop_top(size);
        } else {
            for (i,r) in self.args(scope,args)?.into_iter().enumerate() {
                a.set(ARGS+i as u32*32,r);
            }
        }
        Ok(())
    }

    pub(super) fn scalar_loop(&self, f: &Function, plan: &ScalarLoop) -> Result<()> {
        let a = &self.a;
        let mut scope = Scope::default();
        for (i,param) in f.params.iter().enumerate() {
            scope.vars.insert(*param,ARGS+i as u32*32);
        }
        let head = a.label();
        let done = a.label();
        let depth = if plan.reduction.is_some() {
            self.stack(&scope,&plan.seed,32,0)?;
            32
        } else { 0 };
        a.mark(head);
        self.stack(&scope,&plan.condition,1,depth)?;
        a.branch_top(done);
        if let Some(op) = plan.reduction {
            self.stack(&scope,&plan.next[0],32,depth)?;
            a.pair(ARGS,32,9);
            a.op(op);
        } else {
            self.arguments(&scope,&plan.next)?;
        }
        a.jump(head);
        a.mark(done);
        if plan.reduction.is_none() { self.stack(&scope,&plan.seed,32,0)?; }
        a.store(ARGS);
        a.push(&[1]);
        a.dup(LINK,4);
        a.op(1);
        Ok(())
    }

    pub(super) fn tail_call(&self, scope: &Scope, values: &[Value]) -> Result<bool> {
        let [Value { value:Expr::Call { target:Target::Function(id),args,.. },.. }] = values
            else { return Ok(false) };
        if self.plans.inline.contains_key(id) { return Ok(false); }
        let frame = scope.frame.context("tail call outside function")?;
        self.arguments(scope,args)?;
        self.a.set(LINK,frame);
        self.a.set(FRAME,frame+32);
        self.a.jump(self.functions[id]);
        Ok(true)
    }

    pub(super) fn function(&self, scope: &Scope, id: FunctionId, args: &[Value], ty: &Ty) -> Result<Vec<Reg>> {
        let a = &self.a;
        if let Some(f) = self.plans.inline.get(&id) {
            let output = a.reg();
            let end = a.label();
            let mut inner = Scope { inline_exit:Some((output,end)),..Scope::default() };
            for (param,r) in f.params.iter().zip(self.args(scope,args)?) {
                inner.vars.insert(*param,r);
            }
            self.block(&inner,&f.body)?;
            a.mark(end);
            return Ok(vec![output]);
        }
        let resume = a.label();
        let fast = self.plans.loops.contains_key(&id);
        let base = args.iter().any(|v| !expressions::stackable(v) && !matches!(v.value,Expr::Local(_)))
            .then(|| a.copy(HP));
        let top = a.top();
        self.arguments(scope,args)?;
        let saved = scope.frame.filter(|_| !fast).map(|start| (start,top-start));
        if !fast { a.set(FRAME,HP); }
        if let Some((start,size)) = saved {
            a.pair(start,size,8);
            a.bump(size);
        }
        a.link(resume);
        a.jump(self.functions[&id]);
        a.mark(resume);
        if let Some((start,size)) = saved {
            a.dup(FRAME,4);
            a.push(&size.to_be_bytes());
            a.op(8);
            a.pair(start,size,9);
            a.pop_top(size);
        }
        if !fast || base.is_some() { a.reclaim_call(base.unwrap_or(FRAME),ty); }
        let n = match ty { Ty::Void => 0, Ty::Tuple(ts) => ts.len(), _ => 1 };
        Ok((0..n).map(|i| a.copy(ARGS+i as u32*32)).collect())
    }
}
