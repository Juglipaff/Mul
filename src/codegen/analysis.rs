use super::*;
use crate::ir::{Builtin, FunctionId};
use std::collections::HashSet;

pub(super) type Live = HashSet<Local>;

pub(super) fn visit(value: &Value, f: &mut impl FnMut(&Expr)) {
    f(&value.value);
    match &value.value {
        Expr::Constant(_) | Expr::Local(_) => (),
        Expr::Unary { operand,.. } | Expr::Cast { value:operand,.. } |
        Expr::Field { base:operand,.. } => visit(operand,f),
        Expr::Binary { left,right,.. } | Expr::Index { base:left,index:right,.. } => {
            visit(left,f);
            visit(right,f);
        }
        Expr::Array(items) | Expr::Call { args:items,.. } => {
            for item in items { visit(item,f); }
        }
    }
}

pub(super) fn discardable(value: &Value, pure: &HashSet<FunctionId>) -> bool {
    let mut safe = true;
    visit(value,&mut |expr| {
        safe &= match expr {
            Expr::Call { target,checks,.. } => match target {
                Target::Constructor => true,
                Target::Function(id) => pure.contains(id),
                Target::Builtin(Builtin::Slice) => matches!(checks,Checks::Proven),
                Target::Builtin(op) => matches!(op,
                    Builtin::Len | Builtin::Concat | Builtin::Keccak | Builtin::BlockHash |
                    Builtin::Coinbase | Builtin::BaseFee | Builtin::PrevRandao | Builtin::ChainId |
                    Builtin::GasLimit | Builtin::Number | Builtin::Timestamp | Builtin::Gas |
                    Builtin::SelfAddress | Builtin::Caller | Builtin::CallValue | Builtin::GasPrice |
                    Builtin::Origin | Builtin::Balance | Builtin::ExtCodeSize | Builtin::ExtCodeHash),
                Target::Decode { .. } => false,
                Target::Encode { .. } => matches!(checks,Checks::Encoding(proven) if proven.iter().all(|v| *v)),
            },
            Expr::Index { check_bounds,.. } => !check_bounds,
            Expr::Binary { check_divisor,.. } => !check_divisor,
            Expr::Cast { check_width,.. } => !check_width,
            Expr::Constant(_) | Expr::Local(_) | Expr::Unary { .. } |
            Expr::Field { .. } | Expr::Array(_) => true,
        };
    });
    safe
}

fn harmless(stmt: &Stmt, pure: &HashSet<FunctionId>) -> bool {
    match stmt {
        Stmt::Reserve(_) => true,
        Stmt::Decl { value,.. } | Stmt::TupleDecl { value,.. } | Stmt::Expr(value) =>
            discardable(value,pure),
        Stmt::Assign { target,value } => discardable(target,pure) && discardable(value,pure),
        Stmt::Return(values) => values.iter().all(|v| discardable(v,pure)),
        Stmt::Block(body) => body.iter().all(|s| harmless(s,pure)),
        Stmt::If { condition,then_body,else_branch } =>
            discardable(condition,pure) && then_body.iter().all(|s| harmless(s,pure))
            && else_branch.as_deref().is_none_or(|s| harmless(s,pure)),
        Stmt::While(_) | Stmt::Halt(_) | Stmt::Revert(_) | Stmt::Break | Stmt::Continue => false,
    }
}

pub(super) fn pure_functions(program: &Program) -> HashSet<FunctionId> {
    let mut pure = HashSet::new();
    loop {
        let before = pure.len();
        for f in &program.functions {
            if !pure.contains(&f.id) && f.body.iter().all(|s| harmless(s,&pure)) {
                pure.insert(f.id);
            }
        }
        if pure.len() == before { return pure; }
    }
}

pub(super) fn children(v: &mut Value, mut visit: impl FnMut(&mut Value)) {
    match &mut v.value {
        Expr::Constant(_) | Expr::Local(_) => (),
        Expr::Unary {operand,..} | Expr::Cast {value:operand,..} |
        Expr::Field {base:operand,..} => visit(operand),
        Expr::Binary {left,right,..} | Expr::Index {base:left,index:right,..} => {
            visit(left);
            visit(right);
        }
        Expr::Call {args,..} | Expr::Array(args) => args.iter_mut().for_each(visit),
    }
}

pub(super) fn values_mut(stmt: &mut Stmt, f: &mut impl FnMut(&mut Value)) {
    match stmt {
        Stmt::Decl { value, .. } | Stmt::TupleDecl { value, .. } | Stmt::Expr(value)
        | Stmt::Halt(Some(value)) | Stmt::Revert(Some(value)) => f(value),
        Stmt::Assign { target, value } => { f(target); f(value); }
        Stmt::Block(body) | Stmt::While(body) => {
            for item in body { values_mut(item,f); }
        }
        Stmt::If { condition, then_body, else_branch } => {
            f(condition);
            for item in then_body { values_mut(item,f); }
            if let Some(other) = else_branch { values_mut(other,f); }
        }
        Stmt::Return(values) => values.iter_mut().for_each(f),
        _ => (),
    }
}

pub(super) fn local(v: &Value) -> Option<Local> {
    match v.value { Expr::Local(id) => Some(id), _ => None }
}

pub(super) fn root(v: &Value) -> Option<Local> {
    match &v.value {
        Expr::Index { base,.. } | Expr::Field { base,.. } => root(base),
        _ => local(v),
    }
}

pub(super) fn stable(v: &Value) -> bool {
    match &v.value {
        Expr::Local(_) => true,
        Expr::Constant(data) => data.len()<=32,
        Expr::Call {target:Target::Builtin(Builtin::CallValue | Builtin::Caller |
            Builtin::SelfAddress | Builtin::Origin | Builtin::ChainId | Builtin::GasPrice |
            Builtin::Number | Builtin::Timestamp | Builtin::BaseFee | Builtin::GasLimit |
            Builtin::Coinbase | Builtin::PrevRandao),..} => true,
        _ => false,
    }
}


pub(super) fn uses(value: &Value, id: Local) -> usize {
    let mut count = 0;
    visit(value, &mut |e| {
        if matches!(e, Expr::Local(key) if *key == id) { count += 1; }
    });
    count
}

pub(super) fn references(value: &Value, id: Local) -> bool {
    uses(value, id) != 0
}

pub(super) fn reads(value: &Value, live: &mut Live, calls: &mut HashSet<FunctionId>) {
    visit(value, &mut |expr| match expr {
        Expr::Local(id) => { live.insert(*id); }
        Expr::Call { target: Target::Function(id), .. } => { calls.insert(*id); }
        _ => (),
    });
}

pub(super) fn alias(stmt: Option<&Stmt>, source: Local) -> Option<Local> {
    match stmt {
        Some(Stmt::Decl { binding, value }) if local(value) == Some(source) => Some(*binding),
        _ => None,
    }
}

pub(super) fn escapes(body: &[Stmt], roots: &[Local]) -> bool {
    let used = |v: &Value| roots.iter().any(|&id| references(v, id));
    body.iter().any(|stmt| match stmt {
        Stmt::Decl { value, .. } | Stmt::TupleDecl { value, .. } | Stmt::Expr(value)
        | Stmt::Halt(Some(value)) | Stmt::Revert(Some(value)) => used(value),
        Stmt::Assign { target, value } => used(target) || used(value),
        Stmt::Block(inner) | Stmt::While(inner) => escapes(inner, roots),
        Stmt::If { condition, then_body, else_branch } => used(condition)
            || escapes(then_body, roots)
            || else_branch.as_deref().is_some_and(|s| escapes(std::slice::from_ref(s), roots)),
        Stmt::Return(values) => values.iter().any(used),
        Stmt::Reserve(_) | Stmt::Break | Stmt::Continue | Stmt::Halt(None) | Stmt::Revert(None) => false,
    })
}
