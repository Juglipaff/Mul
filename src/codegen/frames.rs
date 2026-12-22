use super::*;
use crate::ir::{Function, FunctionId};

#[derive(Default)]
pub(super) struct Plans {
    pub(super) inline: HashMap<FunctionId,Function>,
    pub(super) loops: HashMap<FunctionId,ScalarLoop>,
    leaves: std::collections::HashSet<FunctionId>,
}

pub(super) struct ScalarLoop {
    condition: Value,
    seed: Value,
    next: Vec<Value>,
    reduction: Option<Reduction>,
}

struct Reduction {
    op: u8,
    term: Value,
    initial_seed: bool,
}

fn single_return(stmt: &Stmt) -> Option<&Value> {
    match stmt {
        Stmt::Return(values) if values.len() == 1 => values.first(),
        Stmt::Block(body) if body.len() == 1 => single_return(&body[0]),
        _ => None,
    }
}

fn inverted(condition: &Value) -> Value {
    match &condition.value {
        Expr::Unary { op: Token::Not, operand } => operand.as_ref().clone(),
        Expr::Binary { op: Token::NotEq, left, right, .. } => Value {
            value: Expr::Binary {
                op: Token::EqEq, left: left.clone(), right: right.clone(), check_divisor: false,
            },
            ..condition.clone()
        },
        _ => Value {
            value: Expr::Unary { op: Token::Not, operand: Box::new(condition.clone()) },
            ..condition.clone()
        },
    }
}

fn movable(value: &Value) -> bool {
    expressions::stackable(value) && analysis::repeatable(value)
        && analysis::discardable(value, &Default::default())
}

impl ScalarLoop {
    fn analyze(f: &Function) -> Option<Self> {
        let [Stmt::If { condition, then_body, else_branch }, rest @ ..] = f.body.as_slice() else {
            return None;
        };
        let [then_stmt] = then_body.as_slice() else { return None };
        let yes = single_return(then_stmt)?;
        let no = match (else_branch.as_deref(), rest) {
            (None, [stmt]) => single_return(stmt)?,
            (Some(stmt), []) => single_return(stmt)?,
            _ => return None,
        };
        if !expressions::stackable(condition) { return None; }
        let (condition, seed, step) = if expressions::stackable(yes) {
            (condition.clone(), yes, no)
        } else if expressions::stackable(no) {
            (inverted(condition), no, yes)
        } else {
            return None;
        };
        let (call, fold) = match &step.value {
            Expr::Binary { op, left, right, .. } if matches!(step.ty, Ty::Uint | Ty::Sint) => {
                let op = match op {
                    Token::Plus => ADD,
                    Token::Star => MUL,
                    Token::BitAnd => AND,
                    Token::BitOr => OR,
                    Token::BitXor => XOR,
                    _ => return None,
                };
                let (term, call) = if movable(left) { (left, right) } else if movable(right) {
                    (right, left)
                } else { return None };
                (call.as_ref(), Some((op, term.as_ref())))
            }
            _ => (step, None),
        };
        let Expr::Call { target: Target::Function(id), args, .. } = &call.value else { return None };
        if *id != f.id || !args.iter().all(expressions::stackable) { return None; }
        let reduction = if let Some((op, term)) = fold {
            if !analysis::repeatable(&condition) || !analysis::repeatable(seed)
                || !args.iter().all(analysis::repeatable) { return None; }
            let initial_seed = movable(seed) && f.params.iter().zip(args).all(|(&param, next)| {
                analysis::local(next) == Some(param) || !analysis::references(seed, param)
            });
            Some(Reduction { op, term: term.clone(), initial_seed })
        } else { None };
        Some(Self { condition, seed: seed.clone(), next: args.clone(), reduction })
    }
}

fn expression_cost(value: &Value, known: &HashMap<FunctionId, usize>) -> Option<usize> {
    if !expressions::stackable(value) {
        match &value.value {
            Expr::Call { target: Target::Function(id), args, .. } if args.iter().all(expressions::stackable) => {
                let mut cost = *known.get(id)?;
                analysis::visit(value, &mut |_| cost += 1);
                return Some(cost);
            }
            Expr::Binary { left, right, .. } => {
                return Some(1 + expression_cost(left, known)? + expression_cost(right, known)?);
            }
            Expr::Unary { operand, .. } => return Some(1 + expression_cost(operand, known)?),
            _ => return None,
        }
    }
    let mut cost = 0;
    analysis::visit(value, &mut |_| cost += 1);
    Some(cost)
}

fn inline_cost(body: &Block, known: &HashMap<FunctionId,usize>) -> Option<usize> {
    let mut cost = 0;
    for stmt in body {
        let value = match stmt {
            Stmt::Decl { value,.. } => value,
            Stmt::Assign { target,value } if matches!(target.value,Expr::Local(_)) => value,
            Stmt::Return(v) if v.len()==1 => &v[0],
            Stmt::If { condition,then_body,else_branch:None } if expressions::stackable(condition) => {
                cost += inline_cost(then_body,known)?;
                condition
            }
            _ => return None,
        };
        cost += 1 + expression_cost(value, known)?;
        if cost > 96 { return None; }
    }
    Some(cost)
}

pub(super) fn call_sites(program: &mut Program) -> HashMap<FunctionId,usize> {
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
    sites
}

fn stack_leaf(f: &Function) -> bool {
    let Some((Stmt::Return(values),body)) = f.body.split_last() else { return false };
    matches!(values.as_slice(),[result] if expressions::stackable(result))
        && body.iter().all(|stmt| matches!(stmt, Stmt::Assign {target,value}
            if matches!(target.value,Expr::Local(id) if f.params.contains(&id))
                && expressions::stackable(value)))
}

impl Plans {
    pub(super) fn new(program: &mut Program) -> Self {
        let mut plans = Self::default();
        let sites = call_sites(program);
        let mut costs = HashMap::new();
        for f in &program.functions {
            if let Some(plan) = ScalarLoop::analyze(f) {
                plans.loops.insert(f.id,plan);
            } else if stack_leaf(f) {
                plans.leaves.insert(f.id);
            }
        }
        loop {
            let count = costs.len();
            for f in &program.functions {
                if f.results != 1 || costs.contains_key(&f.id) { continue; }
                let Some(&uses) = sites.get(&f.id) else { continue };
                if let Some(cost) = inline_cost(&f.body, &costs)
                    && (uses == 1 || cost.saturating_mul(uses) <= 64)
                {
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
            a.pair(ARGS, size, SWAP);
            a.pop_top(size);
        } else {
            for (i,r) in self.args(scope,args)?.into_iter().enumerate() {
                a.set(ARGS+i as u32*32,r);
            }
        }
        Ok(())
    }

    fn argument_scope(f: &Function) -> Scope {
        let mut scope = Scope::default();
        for (i,param) in f.params.iter().enumerate() {
            scope.vars.insert(*param,ARGS+i as u32*32);
        }
        scope
    }

    fn return_scalar(&self) {
        self.a.store(ARGS);
        self.a.push(&[1]);
        self.a.dup(LINK,4);
        self.a.op(JUMPI);
    }

    fn emit_leaf(&self, f: &Function) -> Result<()> {
        let scope = Self::argument_scope(f);
        let Some((Stmt::Return(values),body)) = f.body.split_last() else { unreachable!() };
        for stmt in body {
            let Stmt::Assign {target,value} = stmt else { unreachable!() };
            let Expr::Local(id) = target.value else { unreachable!() };
            self.stack(&scope,value,32,0)?;
            self.a.store(scope.vars[&id]);
        }
        self.stack(&scope,&values[0],32,0)?;
        self.return_scalar();
        Ok(())
    }

    pub(super) fn terminal_loop(&self, program: &Program) -> Result<bool> {
        let (value, op) = match program.body.as_slice() {
            [Stmt::Halt(Some(v))] => (v, RETURN),
            [Stmt::Revert(Some(v))] => (v, REVERT),
            _ => return Ok(false),
        };
        let Expr::Call { target: Target::Function(id), args, .. } = &value.value else { return Ok(false) };
        let Some(plan) = self.plans.loops.get(id) else { return Ok(false) };
        if values::width(&value.ty) != Some(32) || !args.iter().all(expressions::stackable) {
            return Ok(false);
        }
        let f = program.functions.iter().find(|f| f.id == *id).context("missing loop function")?;
        self.arguments(&Scope::default(), args)?;
        self.scalar_loop(f, plan)?;
        self.a.pair(self.a.peak(), 32, op);
        Ok(true)
    }

    fn fold_step(&self, scope: &Scope, params: &[Local], next: &[Value], fold: &Reduction) -> Result<()> {
        let a = &self.a;
        let mut changed = params.iter().zip(next).enumerate().filter_map(|(i, (&param, arg))| {
            (analysis::local(arg) != Some(param)).then_some(i)
        });
        let Some(first) = changed.next() else {
            self.stack(scope, &fold.term, 32, 32)?;
            a.op(fold.op);
            return Ok(());
        };
        let last = changed.next_back().unwrap_or(first);
        let start = scope.vars[&params[first]];
        if first == last && analysis::local(&fold.term) == Some(params[first]) {
            self.stack(scope, &next[first], 32, 32)?;
            a.pair(start, 32, SWAP);
            a.op(fold.op);
            return Ok(());
        }
        self.stack(scope, &fold.term, 32, 32)?;
        a.op(fold.op);
        let updates = &next[first..=last];
        for (i, arg) in updates.iter().enumerate() {
            self.stack(scope, arg, 32, 32 + 32 * i as u32)?;
        }
        let bytes = 32 * updates.len() as u32;
        a.pair(start, bytes, SWAP);
        let offset_padding = 32 - std::mem::size_of::<u32>() as u32;
        a.dup(HP, 32);
        a.push_word(32);
        a.op(ADD);
        a.push(&(bytes + offset_padding).to_be_bytes());
        a.op(POP);
        Ok(())
    }

    fn scalar_loop(&self, f: &Function, plan: &ScalarLoop) -> Result<()> {
        let a = &self.a;
        let scope = Self::argument_scope(f);
        let head = a.label();
        let done = a.label();
        let depth = if let Some(fold) = &plan.reduction {
            if fold.initial_seed {
                self.stack(&scope, &plan.seed, 32, 0)?;
            } else {
                match fold.op {
                    AND => a.push(&[0xff; 32]),
                    MUL => a.push_word(1),
                    _ => a.push_word(0),
                }
            }
            32
        } else { 0 };
        a.mark(head);
        self.stack(&scope,&plan.condition,1,depth)?;
        a.branch_top(done);
        if let Some(fold) = &plan.reduction {
            self.fold_step(&scope, &f.params, &plan.next, fold)?;
        } else {
            self.arguments(&scope,&plan.next)?;
        }
        a.jump(head);
        a.mark(done);
        match &plan.reduction {
            None => self.stack(&scope, &plan.seed, 32, 0)?,
            Some(fold) if !fold.initial_seed => {
                self.stack(&scope, &plan.seed, 32, depth)?;
                a.op(fold.op);
            }
            Some(_) => (),
        }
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
            let assigned = analysis::writes(&f.body);
            for (param, arg) in f.params.iter().zip(args) {
                let reg = if !assigned.contains(param) && values::width(&arg.ty).is_some() {
                    self.read_operand(scope, arg)?
                } else {
                    self.expr(scope, arg)?
                };
                inner.vars.insert(*param, reg);
            }
            self.block(&inner,&f.body)?;
            a.mark(end);
            return Ok(vec![output]);
        }
        let resume = a.label();
        let fast = self.plans.loops.contains_key(&id) || self.plans.leaves.contains(&id);
        let base = args.iter().any(|v| !expressions::stackable(v) && !matches!(v.value,Expr::Local(_)))
            .then(|| a.copy(HP));
        let top = a.top();
        self.arguments(scope,args)?;
        let saved = scope.frame.filter(|_| !fast).map(|start| (start,top-start));
        if !fast { a.set(FRAME,HP); }
        if let Some((start,size)) = saved {
            a.pair(start, size, DUP);
            a.bump(size);
        }
        a.link(resume);
        a.jump(self.functions[&id]);
        a.mark(resume);
        if let Some((start,size)) = saved {
            a.dup(FRAME,4);
            a.push(&size.to_be_bytes());
            a.op(DUP);
            a.pair(start, size, SWAP);
            a.pop_top(size);
        }
        if !fast || base.is_some() { a.reclaim_call(base.unwrap_or(FRAME),ty); }
        let n = match ty { Ty::Void => 0, Ty::Tuple(ts) => ts.len(), _ => 1 };
        Ok((0..n).map(|i| a.copy(ARGS+i as u32*32)).collect())
    }
}

impl Generator<'_> {
    pub(super) fn emit_function(&self, function: &mut Function) -> Result<()> {
        let a = &self.a;
        let mark = a.checkpoint();
        a.mark(self.functions[&function.id]);
        if self.plans.inline.contains_key(&function.id) { return Ok(()); }
        if self.plans.leaves.contains(&function.id) {
            return self.emit_leaf(function);
        }
        if let Some(plan) = self.plans.loops.get(&function.id) {
            self.scalar_loop(function, plan)?;
            self.return_scalar();
            return Ok(());
        }
        let mut scope = Scope {
            frame: Some(a.copy(LINK)),
            responses: responses::analyze(&mut function.body),
            ..Scope::default()
        };
        a.copy(FRAME);
        for (i, param) in function.params.iter().enumerate() {
            scope.vars.insert(*param, a.copy(ARGS + i as u32 * 32));
        }
        self.block(&scope, &function.body)?;
        if !matches!(function.body.last(), Some(Stmt::Return(_))) {
            self.ret(&scope, &[])?;
        }
        a.release(mark, &[]);
        Ok(())
    }

    pub(super) fn emit_return(&self, scope: &Scope, values: &[Value]) -> Result<()> {
        if let Some((output, end)) = scope.inline_exit {
            let value = values.first().context("missing inline return value")?;
            if expressions::stackable(value) {
                self.stack(scope, value, 32, 0)?;
                self.a.store(output);
            } else {
                self.a.set(output, self.expr(scope, value)?);
            }
            self.a.jump(end);
            return Ok(());
        }
        if self.tail_call(scope, values)? { return Ok(()); }
        if let [value] = values && expressions::stackable(value) {
            self.stack(scope, value, 32, 0)?;
            self.a.store(ARGS);
            return self.ret(scope, &[]);
        }
        self.ret(scope, &self.args(scope, values)?)
    }

    pub(super) fn ret(&self, scope: &Scope, regs: &[Reg]) -> Result<()> {
        let a = &self.a;
        let frame = scope.frame.context("return outside function")?;
        for (i, r) in regs.iter().enumerate() {
            a.set(ARGS + i as u32 * 32, *r);
        }
        a.set(FRAME, frame + 32);
        a.push(&[1]);
        a.dup(frame, 4);
        a.op(JUMPI);
        Ok(())
    }
}
