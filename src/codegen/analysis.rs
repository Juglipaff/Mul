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
    visit(value, &mut |expr| safe &= discardable_op(expr, |id| pure.contains(&id)));
    safe
}

pub(super) fn discardable_op(expr: &Expr, pure: impl FnOnce(FunctionId) -> bool) -> bool {
    match expr {
        Expr::Call { target,checks,.. } => match target {
            Target::Constructor => true,
            Target::Function(id) => pure(*id),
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
    }
}

pub(super) fn unsigned_constant(value: &Value, n: u8) -> bool {
    value.ty == Ty::Uint && matches!(&value.value, Expr::Constant(bytes)
        if bytes.len() == 32 && bytes[..31].iter().all(|b| *b == 0) && bytes[31] == n)
}

fn bounded_loop(previous: Option<&Stmt>, body: &[Stmt], pure: &HashSet<FunctionId>) -> bool {
    let [Stmt::If { condition, then_body, else_branch: None }, steps @ ..,
        Stmt::Assign { target, value }] = body else { return false };
    if !matches!(then_body.as_slice(), [Stmt::Break]) { return false; }
    let Expr::Binary { op, left, right, .. } = &condition.value else { return false };
    let Some(index) = local(left) else { return false };
    if left.ty != Ty::Uint || right.ty != Ty::Uint || !stable(right) || references(right, index) {
        return false;
    }
    match op {
        Token::Ge => (),
        Token::EqEq if matches!(previous, Some(Stmt::Decl { binding, value })
            if *binding == index && unsigned_constant(value, 0)) => (),
        _ => return false,
    }
    let Expr::Binary { op: Token::Plus, left: current, right: increment, .. } = &value.value
        else { return false };
    if local(target) != Some(index) || local(current) != Some(index) || !unsigned_constant(increment, 1) {
        return false;
    }
    steps.iter().all(|stmt| harmless(stmt, pure)) &&
        !any_value(steps, &|v, write| write && root(v).is_some_and(|id|
            id == index || references(right, id)))
}

fn harmless_block(body: &[Stmt], pure: &HashSet<FunctionId>) -> bool {
    body.iter().enumerate().all(|(i, stmt)| match stmt {
        Stmt::While(steps) => bounded_loop(body[..i].last(), steps, pure),
        _ => harmless(stmt, pure),
    })
}

fn harmless(stmt: &Stmt, pure: &HashSet<FunctionId>) -> bool {
    match stmt {
        Stmt::Reserve(_) => true,
        Stmt::Decl { value,.. } | Stmt::TupleDecl { value,.. } | Stmt::Expr(value) =>
            discardable(value,pure),
        Stmt::Assign { target,value } => discardable(target,pure) && discardable(value,pure),
        Stmt::Return(values) => values.iter().all(|v| discardable(v,pure)),
        Stmt::Block(body) => harmless_block(body, pure),
        Stmt::If { condition,then_body,else_branch } =>
            discardable(condition,pure) && harmless_block(then_body, pure)
            && else_branch.as_deref().is_none_or(|s| harmless(s,pure)),
        Stmt::While(_) | Stmt::Halt(_) | Stmt::Revert(_) | Stmt::Break | Stmt::Continue => false,
    }
}

pub(super) fn pure_functions(program: &Program) -> HashSet<FunctionId> {
    let mut pure = HashSet::new();
    loop {
        let before = pure.len();
        for f in &program.functions {
            if !pure.contains(&f.id) && harmless_block(&f.body, &pure) {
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

pub(super) fn storage_root(mut v: &Value) -> Option<(Local, &Ty)> {
    while let Expr::Index { base, .. } | Expr::Field { base, .. } = &v.value {
        v = base;
    }
    local(v).map(|id| (id, &v.ty))
}

pub(super) fn root(v: &Value) -> Option<Local> {
    storage_root(v).map(|(id, _)| id)
}

pub(super) fn byte_array(ty: &Ty) -> bool {
    matches!(ty, Ty::Array(elem, _) if elem.as_ref() == &Ty::Bytes)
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
    any_value(body, &|v, _| roots.iter().any(|&id| references(v, id)))
}

pub(super) fn writes(body: &[Stmt]) -> Live {
    let graph = flow::Graph::new(body);
    let reached = graph.reachable();
    graph.nodes.iter().zip(reached).filter_map(|(node, reachable)| {
        if !reachable { return None; }
        match node.stmt {
            Stmt::Assign { target, .. } => root(target),
            Stmt::Expr(Value { value: Expr::Call {
                target: Target::Builtin(Builtin::Push | Builtin::Pop), args, ..
            }, .. }) => root(&args[0]),
            _ => None,
        }
    }).collect()
}

pub(super) fn repeatable(value: &Value) -> bool {
    let mut stable = true;
    visit(value, &mut |expr| {
        if let Expr::Call { target, .. } = expr {
            stable &= !matches!(target, Target::Function(_) | Target::Builtin(
                Builtin::Gas | Builtin::Balance | Builtin::ExtCodeSize | Builtin::ExtCodeCopy |
                Builtin::ExtCodeHash | Builtin::Create | Builtin::Create2 | Builtin::Call |
                Builtin::Push | Builtin::Pop
            ));
        }
    });
    stable
}

pub(super) fn any_value(body: &[Stmt], check: &impl Fn(&Value, bool) -> bool) -> bool {
    let used = |v: &Value| check(v, false);
    body.iter().any(|stmt| match stmt {
        Stmt::Decl { value, .. } | Stmt::TupleDecl { value, .. } | Stmt::Expr(value)
        | Stmt::Halt(Some(value)) | Stmt::Revert(Some(value)) => used(value),
        Stmt::Assign { target, value } => check(target, true) || used(value),
        Stmt::Block(inner) | Stmt::While(inner) => any_value(inner, check),
        Stmt::If { condition, then_body, else_branch } => used(condition)
            || any_value(then_body, check)
            || else_branch.as_deref().is_some_and(|s| any_value(std::slice::from_ref(s), check)),
        Stmt::Return(values) => values.iter().any(used),
        Stmt::Reserve(_) | Stmt::Break | Stmt::Continue | Stmt::Halt(None) | Stmt::Revert(None) => false,
    })
}
