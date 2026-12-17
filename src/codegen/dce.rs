use super::*;
use crate::ir::{Builtin, FunctionId};
use std::collections::HashSet;

use analysis::{Live, discardable, pure_functions};

#[derive(Clone, Copy)]
struct Flow {
    falls_through: bool,
    breaks: bool,
}

fn trim(body: &mut Block) -> Flow {
    let mut flow = Flow { falls_through: true, breaks: false };
    for (index,stmt) in body.iter_mut().enumerate() {
        let next = trim_stmt(stmt);
        flow.breaks |= next.breaks;
        if !next.falls_through {
            flow.falls_through = false;
            body.truncate(index+1);
            break;
        }
    }
    flow
}

fn trim_stmt(stmt: &mut Stmt) -> Flow {
    if let Stmt::If { condition,then_body,else_branch } = stmt
        && let Expr::Constant(data) = &condition.value
    {
        *stmt = if data == &[1] {
            Stmt::Block(std::mem::take(then_body))
        } else {
            else_branch.take().map(|s| *s).unwrap_or_else(|| Stmt::Block(Vec::new()))
        };
        return trim_stmt(stmt);
    }
    let next = Flow { falls_through: true, breaks: false };
    match stmt {
        Stmt::Block(body) => trim(body),
        Stmt::If { then_body,else_branch,.. } => {
            let yes = trim(then_body);
            let no = else_branch.as_deref_mut().map(trim_stmt).unwrap_or(next);
            Flow { falls_through: yes.falls_through || no.falls_through, breaks: yes.breaks || no.breaks }
        }
        Stmt::While(body) => Flow { falls_through: trim(body).breaks, breaks: false },
        Stmt::Break | Stmt::Continue | Stmt::Return(_) | Stmt::Halt(_) | Stmt::Revert(_) =>
            Flow { falls_through: false, breaks: matches!(stmt,Stmt::Break) },
        _ => next,
    }
}

struct Loop {
    exit: Live,
    header: Live,
}

struct Sweep<'a> {
    pure: &'a HashSet<FunctionId>,
    calls: HashSet<FunctionId>,
    stores: Live,
    headers: Vec<Live>,
    cursor: usize,
    changed: bool,
    rewrite: bool,
}

impl Sweep<'_> {
    fn block(&mut self, body: &mut Block, live: &mut Live, jumps: Option<&Loop>) -> bool {
        if !self.rewrite {
            let mut any = false;
            for stmt in body.iter_mut().rev() {
                any |= self.statement(stmt,live,jumps);
            }
            return any;
        }
        let mut pending = std::mem::take(body).into_iter().rev().peekable();
        while let Some(mut stmt) = pending.next() {
            if let Some(Stmt::Decl {binding,value}) = pending.peek()
                && !live.contains(binding) && !self.stores.contains(binding)
                && let Stmt::TupleDecl {value:call,..} | Stmt::Expr(call) = &mut stmt
                && let Expr::Call {target:Target::Builtin(Builtin::Call),args,..} = &mut call.value
                && matches!(args[2].value,Expr::Local(id) if id==*binding)
                && !args[..2].iter().any(|arg| analysis::references(arg, *binding))
                && (matches!(value.value,Expr::Constant(_)) ||
                    (abi_fold::layout(value).is_some() && args[..2].iter().all(|arg|
                        matches!(arg.value,Expr::Constant(_) | Expr::Local(_)))))
            {
                args[2] = value.clone();
                pending.next();
            }
            if self.statement(&mut stmt,live,jumps) {
                body.push(stmt);
            }
        }
        body.reverse();
        !body.is_empty()
    }

    fn statement(&mut self, stmt: &mut Stmt, live: &mut Live, jumps: Option<&Loop>) -> bool {
        match stmt {
            Stmt::Reserve(id) => return self.stores.contains(id),
            Stmt::Decl { binding,value } => {
                if !live.remove(binding) && discardable(value,self.pure) {
                    if !self.stores.contains(binding) { return false; }
                    if self.rewrite { *stmt = Stmt::Reserve(*binding); }
                    return true;
                }
                analysis::reads(value,live,&mut self.calls);
            }
            Stmt::TupleDecl { bindings,value } => {
                let mut used = false;
                for b in bindings {
                    used |= live.remove(b) || self.stores.contains(b);
                }
                if !used && discardable(value,self.pure) { return false; }
                analysis::reads(value,live,&mut self.calls);
                if self.rewrite && !used && matches!(value.value,Expr::Call {target:Target::Builtin(Builtin::Call),..}) {
                    *stmt=Stmt::Expr(value.clone());
                }
            }
            Stmt::Assign { target,value } => {
                if let Expr::Local(id) = &target.value {
                    if !live.remove(id) && discardable(value,self.pure) { return false; }
                    self.stores.insert(*id);
                } else {
                    analysis::reads(target,live,&mut self.calls);
                }
                analysis::reads(value,live,&mut self.calls);
            }
            Stmt::Expr(value) => {
                if discardable(value,self.pure) { return false; }
                analysis::reads(value,live,&mut self.calls);
            }
            Stmt::Block(body) => {
                let any = self.block(body,live,jumps);
                if self.rewrite && matches!(body.as_slice(),[Stmt::Halt(_) | Stmt::Revert(_)]) {
                    *stmt = body.pop().unwrap();
                }
                return any;
            }
            Stmt::If { condition,then_body,else_branch } => {
                let mut other = live.clone();
                let yes = self.block(then_body,live,jumps);
                let no = else_branch.as_deref_mut().is_some_and(|s| self.statement(s,&mut other,jumps));
                if self.rewrite && !no { *else_branch = None; }
                live.extend(other);
                if !yes && !no && discardable(condition,self.pure) { return false; }
                analysis::reads(condition,live,&mut self.calls);
            }
            Stmt::While(body) => {
                let index = self.cursor;
                self.cursor += 1;
                if index == self.headers.len() { self.headers.push(Live::new()); }
                let header = self.headers[index].clone();
                let exit = std::mem::replace(live,header.clone());
                self.block(body,live,Some(&Loop { exit,header }));
                if self.headers[index] != *live {
                    self.headers[index].clone_from(live);
                    self.changed = true;
                }
            }
            Stmt::Break => live.clone_from(&jumps.unwrap().exit),
            Stmt::Continue => live.clone_from(&jumps.unwrap().header),
            Stmt::Return(values) => {
                live.clear();
                for v in values { analysis::reads(v,live,&mut self.calls); }
            }
            Stmt::Halt(value) | Stmt::Revert(value) => {
                live.clear();
                if let Some(v) = value { analysis::reads(v,live,&mut self.calls); }
            }
        }
        true
    }
}

fn sweep(body: &mut Block, pure: &HashSet<FunctionId>) -> HashSet<FunctionId> {
    let mut pass = Sweep {
        pure, calls: HashSet::new(), stores: Live::new(), headers: Vec::new(),
        cursor: 0, changed: false, rewrite: false,
    };
    loop {
        pass.cursor = 0;
        pass.changed = false;
        pass.calls.clear();
        pass.stores.clear();
        pass.block(body,&mut Live::new(),None);
        if pass.rewrite { return pass.calls; }
        pass.rewrite = !pass.changed;
    }
}

pub(super) fn eliminate(program: &mut Program) {
    trim(&mut program.body);
    for function in &mut program.functions { trim(&mut function.body); }
    let pure = pure_functions(program);
    let mut pending: Vec<_> = sweep(&mut program.body,&pure).into_iter().collect();
    let mut reachable = HashSet::new();
    let mut functions: HashMap<_,_> = program.functions.iter_mut().map(|f| (f.id,f)).collect();
    while let Some(id) = pending.pop() {
        if reachable.insert(id) {
            pending.extend(sweep(&mut functions.get_mut(&id).unwrap().body,&pure));
        }
    }
    program.functions.retain(|f| reachable.contains(&f.id));
}
