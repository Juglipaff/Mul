use super::*;
use crate::ir::{Builtin, FunctionId};
use std::collections::HashSet;

use analysis::{Live, discardable, pure_functions};

#[path = "affine.rs"]
pub(super) mod affine;
#[path = "cse.rs"]
mod cse;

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
    let fold_first = body.windows(2).any(|pair| {
        increment(&pair[0]).is_some_and(|(_, delta)| !mutation::scalar(delta))
            && same_increment(&pair[0], &pair[1])
    });
    if fold_first { fold_increments(body); }
    affine::simplify_exit(body);
    if !fold_first { fold_increments(body); }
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
    if let Stmt::If { condition, then_body, else_branch: Some(other) } = stmt
        && let Stmt::Block(no) = other.as_ref()
        && let ([Stmt::Assign { target: a, value: x }], [Stmt::Assign { target: b, value: y }])
            = (then_body.as_slice(), no.as_slice())
        && analysis::local(a).is_some() && analysis::local(a) == analysis::local(b)
        && same_scalar(x,y) && discardable(condition, &HashSet::new())
    {
        *stmt = then_body.pop().unwrap();
    }
    let next = Flow { falls_through: true, breaks: false };
    match stmt {
        Stmt::Block(body) => trim(body),
        Stmt::If { then_body,else_branch,.. } => {
            let yes = trim(then_body);
            let no = else_branch.as_deref_mut().map(trim_stmt).unwrap_or(next);
            Flow { falls_through: yes.falls_through || no.falls_through, breaks: yes.breaks || no.breaks }
        }
        Stmt::While(body) => {
            let flow = trim(body);
            if matches!(body.last(), Some(Stmt::Break))
                && body[..body.len()-1].iter().all(|s| matches!(s,
                    Stmt::Decl { .. } | Stmt::TupleDecl { .. } | Stmt::Assign { .. } | Stmt::Expr(_)))
            {
                body.pop();
                *stmt = Stmt::Block(std::mem::take(body));
            }
            Flow { falls_through: flow.breaks, breaks: false }
        }
        Stmt::Break | Stmt::Continue | Stmt::Return(_) | Stmt::Halt(_) | Stmt::Revert(_) =>
            Flow { falls_through: false, breaks: matches!(stmt,Stmt::Break) },
        _ => next,
    }
}

pub(super) fn same_scalar(a: &Value, b: &Value) -> bool {
    scalar_match(a, b, false)
}

fn scalar_match(a: &Value, b: &Value, keep_first: bool) -> bool {
    if a.ty != b.ty { return false; }
    match (&a.value, &b.value) {
        (Expr::Local(x), Expr::Local(y)) => x == y,
        (Expr::Constant(x), Expr::Constant(y)) => x == y,
        (Expr::Call { target: Target::Builtin(Builtin::CallValue), .. },
         Expr::Call { target: Target::Builtin(Builtin::CallValue), .. }) => true,
        (Expr::Binary { op, left, right, check_divisor },
         Expr::Binary { op: other, left: x, right: y, check_divisor: check }) =>
            op == other && (check_divisor == check || (keep_first && *check_divisor))
                && scalar_match(left, x, keep_first) && scalar_match(right, y, keep_first),
        _ => false,
    }
}

fn increment(stmt: &Stmt) -> Option<(Local, &Value)> {
    let Stmt::Assign { target, value } = stmt else { return None };
    let id = analysis::local(target)?;
    let Expr::Binary { op: Token::Plus, left, right, .. } = &value.value else { return None };
    (value.ty == Ty::Uint && analysis::local(left) == Some(id)
        && !analysis::references(right, id)).then_some((id, right))
}

fn same_increment(first: &Stmt, next: &Stmt) -> bool {
    match (increment(first), increment(next)) {
        (Some((x, a)), Some((y, b))) => x == y && scalar_match(a, b, true),
        _ => false,
    }
}

fn repeatable(first: &Stmt, next: &Stmt) -> bool {
    if let Some((_, delta)) = increment(first) {
        return matches!(delta.value, Expr::Binary { .. } | Expr::Constant(_)) && same_increment(first, next);
    }
    fn branch(stmt: &Stmt) -> Option<(&Value, &Stmt, &Stmt)> {
        let Stmt::If { condition, then_body, else_branch: Some(other) } = stmt else { return None };
        let Stmt::Block(no) = other.as_ref() else { return None };
        let ([a], [b]) = (then_body.as_slice(), no.as_slice()) else { return None };
        let (id, _) = increment(a)?;
        (increment(b)?.0 == id && !analysis::references(condition, id)).then_some((condition, a, b))
    }
    match (branch(first), branch(next)) {
        (Some((a, yes, no)), Some((b, y, n))) =>
            same_scalar(a, b) && same_increment(yes, y) && same_increment(no, n),
        _ => false,
    }
}

fn scale_increment(stmt: &mut Stmt, count: usize) {
    match stmt {
        Stmt::If { then_body, else_branch: Some(other), .. } => {
            scale_increment(&mut then_body[0], count);
            if let Stmt::Block(no) = other.as_mut() { scale_increment(&mut no[0], count); }
        }
        Stmt::Assign { value, .. } => {
            let Expr::Binary { right, .. } = &mut value.value else { unreachable!() };
            if let Expr::Constant(bytes) = &mut right.value {
                let mut carry = 0u128;
                for byte in bytes.iter_mut().rev() {
                    carry += *byte as u128 * count as u128;
                    *byte = carry as u8;
                    carry >>= 8;
                }
                return;
            }
            let mut bytes = vec![0; 32];
            bytes[24..].copy_from_slice(&(count as u64).to_be_bytes());
            let factor = Value { ty: Ty::Uint, value: Expr::Constant(bytes), origin: None };
            right.value = Expr::Binary {
                op: Token::Star, left: right.clone(), right: Box::new(factor), check_divisor: false,
            };
        }
        _ => unreachable!(),
    }
}

fn fold_increments(body: &mut Block) {
    let mut i = 0;
    let mut kept = 0;
    while i < body.len() {
        let mut end = i + 1;
        while end < body.len() && repeatable(&body[i], &body[end]) { end += 1; }
        if end > i + 1 { scale_increment(&mut body[i], end - i); }
        if kept != i { body.swap(kept, i); }
        kept += 1;
        i = end;
    }
    body.truncate(kept);
}

fn fold_append_input(item: &mut Value, id: Local, value: &Value) -> bool {
    if !analysis::repeatable(value) || analysis::uses(item, id) != 1 { return false; }
    if analysis::local(item) == Some(id) && matches!(value.value, Expr::Call { target: Target::Constructor, .. }) {
        *item = value.clone();
        return true;
    }
    if !matches!(value.value, Expr::Call { target: Target::Builtin(Builtin::Slice), .. }) {
        return false;
    }
    let Expr::Call { target: Target::Constructor, args, .. } = &mut item.value else { return false };
    for field in args {
        if analysis::local(field) == Some(id) {
            *field = value.clone();
            return true;
        }
        if !analysis::repeatable(field) || !discardable(field, &HashSet::new()) { return false; }
    }
    false
}

pub(super) fn forwarded_append(body: &[Stmt]) -> Option<Block> {
    let at = body.iter().position(|stmt| matches!(stmt,
        Stmt::Expr(Value { value: Expr::Call { target: Target::Builtin(Builtin::Push), .. }, .. })))?;
    let (before, tail) = body.split_at(at);
    let (push, after) = tail.split_first()?;
    if !matches!(before.last(), Some(Stmt::Decl { .. })) { return None; }
    let mut append = push.clone();
    let Stmt::Expr(Value { value: Expr::Call { args, .. }, .. }) = &mut append else { return None };
    let target = analysis::local(&args[0])?;
    let mut keep = before.len();
    while let Some(Stmt::Decl { binding, value }) = before[..keep].last() {
        if *binding == target || analysis::escapes(after, &[*binding])
            || !fold_append_input(&mut args[1], *binding, value) { break; }
        keep -= 1;
    }
    if keep == before.len() { return None; }
    let mut steps = before[..keep].to_vec();
    steps.push(append);
    steps.extend_from_slice(after);
    Some(steps)
}

fn forward_slice_width(push: &mut Value, id: Local, value: &Value) -> bool {
    if value.ty != Ty::Uint || !expressions::stackable(value) || analysis::uses(push, id) != 1 {
        return false;
    }
    let Expr::Call { target: Target::Builtin(Builtin::Push), args, .. } = &mut push.value else { return false };
    if analysis::local(&args[0]).is_none() { return false; }
    let Expr::Call { target: Target::Constructor, args: fields, .. } = &mut args[1].value else { return false };
    let mut nodes = 0;
    let mut movable = true;
    for item in fields.iter().chain(std::iter::once(value)) {
        analysis::visit(item, &mut |expr| {
            nodes += 1;
            if matches!(expr, Expr::Call { target: Target::Builtin(Builtin::Gas), .. }
                | Expr::Binary { op: Token::And | Token::Or, .. }) {
                movable = false;
            }
        });
    }
    if !movable || nodes > 64 { return false; }
    for field in fields {
        if expressions::stackable(field) { continue; }
        let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &mut field.value else { return false };
        if analysis::local(&args[0]).is_none() || !expressions::stackable(&args[1])
            || !expressions::stackable(&args[2]) || !analysis::references(&args[2], id) {
            return false;
        }
        inline::substitute(&mut args[2], &[id], std::slice::from_ref(value));
        return true;
    }
    false
}

fn forward_value(stmt: &mut Stmt, id: Local, value: &mut Value) -> bool {
    let consumer = match stmt {
        Stmt::Expr(push) => return forward_slice_width(push, id, value),
        Stmt::Decl { value, .. } | Stmt::Halt(Some(value)) | Stmt::Revert(Some(value)) => value,
        Stmt::Return(values) if values.len() == 1 => &mut values[0],
        _ => return false,
    };
    if analysis::local(consumer) == Some(id) && consumer.ty == value.ty {
        std::mem::swap(consumer, value);
        return true;
    }
    if value.ty == Ty::Bytes && analysis::local(value).is_some()
        && let Expr::Call { target: Target::Decode { .. }, args, .. } = &mut consumer.value
        && analysis::local(&args[0]) == Some(id)
    {
        args[0] = value.clone();
        return true;
    }
    if value.ty == Ty::Bytes
        && let Expr::Cast { value: operand, .. } = &value.value
        && let Expr::Cast { value: input, .. } = &consumer.value
        && analysis::local(input) == Some(id) && operand.ty == consumer.ty
        && values::width(&operand.ty).is_some()
    {
        *consumer = operand.as_ref().clone();
        return true;
    }
    substitute_first(consumer, id, value)
}

pub(super) fn forward_returns(body: &mut Block) {
    let Some(Stmt::Return(_)) = body.last() else { return };
    fold_increments(body);
    let mut exit = body.pop().unwrap();
    while let Some(Stmt::Assign { target, value }) = body.last_mut()
        && let Some(id) = analysis::local(target)
        && forward_value(&mut exit, id, value)
    {
        body.pop();
    }
    body.push(exit);
}

fn substitute_first(consumer: &mut Value, id: Local, value: &Value) -> bool {
    if let Expr::Call { target: Target::Encode { .. }, args, .. } = &mut consumer.value {
        if args.iter().skip(1).any(|arg| analysis::references(arg, id)) ||
            !analysis::repeatable(value) {
            return false;
        }
        return args.first_mut().is_some_and(|first| substitute_first(first, id, value));
    }
    if !expressions::stackable(value) || !expressions::stackable(consumer)
        || analysis::uses(consumer, id) != 1 { return false; }
    let mut first = &*consumer;
    loop {
        first = match &first.value {
            Expr::Unary { operand, .. } | Expr::Cast { value: operand, .. } => operand,
            Expr::Binary { left, .. } => left,
            Expr::Local(binding) if *binding == id => break,
            _ => return false,
        };
    }
    let mut size = 0;
    for item in [value, &*consumer] {
        analysis::visit(item, &mut |_| size += 1);
    }
    if size > 64 { return false; }
    inline::substitute(consumer, &[id], std::slice::from_ref(value));
    true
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
        let mut compact = Vec::with_capacity(body.len());
        for mut stmt in std::mem::take(body) {
            if let Stmt::Assign { target, value } = &mut stmt
                && let Some(Stmt::Decl { binding, value: init }) = compact.last_mut()
                && analysis::local(target) == Some(*binding)
                && substitute_first(value, *binding, init)
            {
                std::mem::swap(init, value);
                continue;
            }
            compact.push(stmt);
        }
        let mut pending = compact.into_iter().rev().peekable();
        while let Some(mut stmt) = pending.next() {
            while let Some(Stmt::Decl { binding, value }) = pending.peek_mut()
                && !live.contains(binding) && !self.stores.contains(binding)
                && forward_value(&mut stmt, *binding, value)
            {
                pending.next();
            }
            if let Some(Stmt::Decl {binding,value}) = pending.peek()
                && !live.contains(binding) && !self.stores.contains(binding)
                && let Stmt::TupleDecl {value:call,..} | Stmt::Expr(call) = &mut stmt
                && let Expr::Call {target:Target::Builtin(Builtin::Call),args,..} = &mut call.value
                && matches!(args[2].value,Expr::Local(id) if id==*binding)
                && !args[..2].iter().any(|arg| analysis::references(arg, *binding))
                && (matches!(value.value,Expr::Constant(_)) ||
                    ((abi_fold::layout(value).is_some() ||
                        matches!(value.value, Expr::Call { target: Target::Builtin(Builtin::Slice), .. }))
                        && args[..2].iter().all(|arg|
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
    sweep_once(body, pure);
    sweep_once(body, pure)
}

fn sweep_once(body: &mut Block, pure: &HashSet<FunctionId>) -> HashSet<FunctionId> {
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
    cse::simplify(program);
}
