use super::*;
use analysis::{children, stable};
use crate::ir::{Builtin, Function, FunctionId};

const MAX_COST: usize = 32;
const SINGLE_SITE_COST: usize = 64;

pub(super) fn substitute(v: &mut Value, params: &[Local], args: &[Value]) {
    if let Expr::Local(id) = v.value {
        if let Some(i) = params.iter().position(|p| *p==id) {
            *v=args[i].clone();
        }
    } else {
        children(v,|child| substitute(child,params,args));
    }
}

fn contains_gas(value: &Value) -> bool {
    let mut found = false;
    analysis::visit(value, &mut |expr| {
        found |= matches!(expr, Expr::Call { target: Target::Builtin(Builtin::Gas), .. });
    });
    found
}

fn first_operand(v: &Value) -> Option<Local> {
    match &v.value {
        Expr::Local(id) => Some(*id),
        Expr::Unary {operand,..} | Expr::Cast {value:operand,..} |
        Expr::Field {base:operand,..} => first_operand(operand),
        Expr::Binary {left,..} | Expr::Index {base:left,..} => first_operand(left),
        Expr::Call {args,..} | Expr::Array(args) => first_operand(args.first()?),
        Expr::Constant(_) => None,
    }
}

fn eager_once(values: &[Value], id: Local) -> bool {
    if values.first().and_then(first_operand)!=Some(id) { return false; }
    values.iter().map(|v| analysis::uses(v, id)).sum::<usize>() == 1
}

fn scalar_outputs(body: &[Stmt]) -> Option<Vec<Value>> {
    let [prefix @ .., Stmt::Return(results)] = body else { return None };
    if prefix.len() > MAX_COST || !results.iter().all(expressions::stackable) { return None; }
    let mut values = results.clone();
    for stmt in prefix.iter().rev() {
        let (id, rhs) = match stmt {
            Stmt::Decl { binding, value } => (*binding, value),
            Stmt::Assign { target, value } => (analysis::local(target)?, value),
            _ => return None,
        };
        if !expressions::stackable(rhs) || !analysis::repeatable(rhs)
            || !analysis::discardable(rhs, &Default::default())
            || values.iter().map(|v| analysis::uses(v, id)).sum::<usize>() != 1
        {
            return None;
        }
        for result in &mut values {
            substitute(result, &[id], std::slice::from_ref(rhs));
        }
    }
    Some(values)
}

fn cost(expr: &Expr) -> usize {
    match expr {
        Expr::Constant(data) => 1+data.len().div_ceil(32),
        Expr::Call {target:Target::Encode {slots,..} | Target::Decode {slots,..},..} => 8+slots.len()*4,
        Expr::Call {target:Target::Builtin(Builtin::Call | Builtin::Create | Builtin::Create2 |
            Builtin::Push | Builtin::Pop | Builtin::ExtCodeCopy),..} => MAX_COST+1,
        Expr::Call {target:Target::Builtin(Builtin::Slice | Builtin::Concat | Builtin::Keccak),..} => 8,
        Expr::Index {..} | Expr::Field {..} => 4,
        _ => 1,
    }
}

struct Template {
    params: Vec<Local>,
    values: Vec<Value>,
    conditional: bool,
    discarded: bool,
}

impl Template {
    fn from_function(f: &Function) -> Option<Self> {
        if f.params.len()>MAX_COST { return None; }
        if f.results == 0 {
            let body = match f.body.as_slice() {
                [body @ .., Stmt::Return(values)] if values.is_empty() => body,
                body => body,
            };
            let values = body.iter().map(|stmt| match stmt {
                Stmt::Expr(value) if analysis::repeatable(value) => Some(value.clone()),
                _ => None,
            }).collect::<Option<Vec<_>>>()?;
            return Some(Self { params: f.params.clone(), values, conditional: false, discarded: true });
        }
        let mut conditional=false;
        let values = match f.body.as_slice() {
            [Stmt::Return(values),..] => values.clone(),
            [Stmt::Decl {binding,value},Stmt::Return(values),..] if eager_once(values,*binding) => {
                let mut values=values.clone();
                substitute(&mut values[0],&[*binding],std::slice::from_ref(value));
                values
            }
            [Stmt::If {condition,then_body,else_branch:None},Stmt::Return(other),..] if f.results==1 => {
                let [Stmt::Return(yes)] = then_body.as_slice() else { return None };
                conditional=true;
                vec![condition.clone(),yes[0].clone(),other[0].clone()]
            }
            body => scalar_outputs(body)?,
        };
        Some(Self {params:f.params.clone(),values,conditional,discarded:false})
    }

    fn dependencies(&self, single_site: bool) -> Option<Vec<FunctionId>> {
        let mut total=0;
        let mut simple = single_site && !self.conditional && self.values.len()==1;
        let mut calls=Vec::new();
        for value in &self.values {
            analysis::visit(value,&mut |expr| {
                total+=cost(expr);
                simple &= match expr {
                    Expr::Constant(data) => data.len()<=32,
                    Expr::Local(_) | Expr::Unary {..} | Expr::Binary {..} | Expr::Cast {..} => true,
                    Expr::Call {target:Target::Builtin(Builtin::Len),..} => true,
                    _ => false,
                };
                if let Expr::Call {target:Target::Function(id),..} = expr { calls.push(*id); }
            });
        }
        (total<=MAX_COST || (simple && total<=SINGLE_SITE_COST)).then_some(calls)
    }

    fn instantiate(&self,args: &[Value]) -> Option<Vec<Value>> {
        let ordered = matches!((self.params.as_slice(), self.values.as_slice()),
            ([a, b], [Value { value: Expr::Binary { op, left, right, .. }, .. }])
                if !matches!(op, Token::And | Token::Or)
                    && analysis::local(left) == Some(*a) && analysis::local(right) == Some(*b));
        for (&param,arg) in self.params.iter().zip(args) {
            let local_length = matches!(&arg.value,
                Expr::Call { target: Target::Builtin(Builtin::Len), args, .. }
                    if analysis::local(&args[0]).is_some())
                && self.values.iter().map(|v| analysis::uses(v, param)).sum::<usize>() == 1;
            let constructor_arg = matches!(self.values.as_slice(), [Value { value: Expr::Call { target: Target::Constructor, .. }, .. }])
                && expressions::stackable(arg) && analysis::discardable(arg, &Default::default())
                && analysis::uses(&self.values[0], param) == 1
                && !contains_gas(arg);
            if !ordered && !stable(arg) && !local_length && !constructor_arg
                && !eager_once(&self.values,param) { return None; }
        }
        let mut values=self.values.clone();
        for value in &mut values { substitute(value,&self.params,args); }
        Some(values)
    }
}

#[derive(Default)]
struct Inliner(HashMap<FunctionId,Template>);

impl Inliner {
    fn collect(functions: &[Function], sites: &HashMap<FunctionId,usize>) -> Self {
        let mut pass=Self::default();
        let mut pending=HashMap::new();
        let mut callers: HashMap<FunctionId,Vec<FunctionId>>=HashMap::new();
        let mut ready=Vec::new();
        for f in functions {
            let Some(template)=Template::from_function(f) else { continue };
            let Some(calls)=template.dependencies(sites.get(&f.id)==Some(&1)) else { continue };
            if calls.is_empty() { ready.push(f.id); }
            pending.insert(f.id,(template,calls.len()));
            for dep in calls { callers.entry(dep).or_default().push(f.id); }
        }
        while let Some(id)=ready.pop() {
            let (mut template,_)=pending.remove(&id).unwrap();
            for v in &mut template.values { pass.value(v); }
            if !template.dependencies(sites.get(&id)==Some(&1)).is_some_and(|calls| calls.is_empty()) { continue; }
            pass.0.insert(id,template);
            for parent in callers.remove(&id).unwrap_or_default() {
                let (_,remaining)=pending.get_mut(&parent).unwrap();
                *remaining-=1;
                if *remaining==0 { ready.push(parent); }
            }
        }
        pass
    }

    fn call(&self,v: &Value,conditional: bool) -> Option<Vec<Value>> {
        let Expr::Call {target:Target::Function(id),args,..}=&v.value else { return None };
        let template=self.0.get(id)?;
        if template.discarded || template.conditional!=conditional { return None; }
        template.instantiate(args)
    }

    fn value(&self,v: &mut Value) {
        children(v,|child| self.value(child));
        if let Some(mut values)=self.call(v,false) {
            if values.len()==1 { *v=values.pop().unwrap(); }
        }
    }

    fn block(&self,body: &mut Block) {
        let mut out=Vec::with_capacity(body.len());
        for mut stmt in std::mem::take(body) {
            match &mut stmt {
                Stmt::Decl {value,..} => self.value(value),
                Stmt::TupleDecl {bindings,value} => {
                    children(value,|child| self.value(child));
                    if let Some(values)=self.call(value,false) {
                        out.extend(bindings.iter().copied().zip(values).map(|(binding,value)| Stmt::Decl {binding,value}));
                        continue;
                    }
                }
                Stmt::Expr(v) => {
                    children(v, |child| self.value(child));
                    if let Expr::Call { target: Target::Function(id), args, .. } = &v.value
                        && let Some(template) = self.0.get(id)
                        && template.discarded && args.iter().all(stable)
                        && let Some(values) = template.instantiate(args)
                    {
                        out.extend(values.into_iter().map(Stmt::Expr));
                        continue;
                    }
                }
                Stmt::Assign {target,value} => {
                    self.value(target);
                    self.value(value);
                }
                Stmt::If {condition,then_body,else_branch} => {
                    self.value(condition);
                    self.block(then_body);
                    if let Some(other)=else_branch.take() {
                        let mut branch=vec![*other];
                        self.block(&mut branch);
                        *else_branch=Some(Box::new(if branch.len()==1 {branch.pop().unwrap()} else {Stmt::Block(branch)}));
                    }
                }
                Stmt::Block(inner) | Stmt::While(inner) => self.block(inner),
                Stmt::Return(values) => values.iter_mut().for_each(|v| self.value(v)),
                Stmt::Halt(Some(v)) => {
                    self.value(v);
                    if let Some(values)=self.call(v,true) {
                        let [condition,yes,no]: [Value;3]=values.try_into().unwrap();
                        out.push(Stmt::If {condition,then_body:vec![Stmt::Halt(Some(yes))],else_branch:None});
                        *v=no;
                    }
                }
                Stmt::Revert(Some(v)) => self.value(v),
                Stmt::Reserve(_) | Stmt::Break | Stmt::Continue | Stmt::Halt(None) | Stmt::Revert(None) => (),
            }
            out.push(stmt);
        }
        *body=out;
    }
}

pub(super) fn expand(program: &mut Program) {
    if program.functions.is_empty() { return; }
    let sites=frames::call_sites(program);
    let pass=Inliner::collect(&program.functions,&sites);
    if pass.0.is_empty() { return; }
    pass.block(&mut program.body);
    flow::normalize_guards(&mut program.body);
    for f in &mut program.functions {
        pass.block(&mut f.body);
        flow::normalize_guards(&mut f.body);
    }
}
