use super::*;
use crate::{abi::Slot, ir::Builtin};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Projection {
    Length,
    Word,
    Boolean,
}

#[derive(Clone, Copy)]
pub(super) struct Plan {
    pub guard: bool,
    pub status: bool,
    pub projection: Option<Projection>,
    pub accumulate: Option<(Local,u8)>,
}

fn projection(v: &Value) -> Option<(Local,Projection)> {
    let (input,kind) = match &v.value {
        Expr::Call { target: Target::Builtin(Builtin::Len), args, .. } =>
            (&args[0],Projection::Length),
        Expr::Cast { value, .. } if values::width(&v.ty)==Some(32) =>
            (value.as_ref(),Projection::Word),
        Expr::Call { target: Target::Decode { slots, selector: None }, args, .. } => {
            let kind = match slots.as_slice() {
                [Slot::Uint(256)] | [Slot::Int(256)] => Projection::Word,
                [Slot::Bool] => Projection::Boolean,
                _ => return None,
            };
            (&args[0],kind)
        }
        _ => return None,
    };
    let Expr::Local(id) = input.value else { return None };
    (input.ty==Ty::Bytes).then_some((id,kind))
}

fn eager(v: &Value) -> Option<(Local,Projection)> {
    if let Some(p) = projection(v) { return Some(p); }
    match &v.value {
        Expr::Unary { operand, .. } | Expr::Cast { value:operand, .. } => eager(operand),
        Expr::Binary { left, right, op, .. } => {
            if !matches!(op,Token::And | Token::Or)
                && analysis::discardable(left,&Default::default())
            {
                eager(right)
            } else {
                eager(left)
            }
        }
        _ => None,
    }
}

fn first(stmt: &Stmt) -> Option<(Local,Projection)> {
    match stmt {
        Stmt::Decl { value, .. } | Stmt::Halt(Some(value)) | Stmt::Revert(Some(value))
        | Stmt::If { condition:value, .. } => eager(value),
        Stmt::Assign { target, value } if matches!(target.value,Expr::Local(_)) => eager(value),
        Stmt::Return(values) => values.first().and_then(eager),
        _ => None,
    }
}

struct Uses {
    status: Local,
    data: Local,
    aliases: std::collections::HashSet<Local>,
    plan: Plan,
    escapes: bool,
}

impl Uses {
    fn matches(&self, id: Local) -> bool {
        id==self.data || self.aliases.contains(&id)
    }

    fn inspect(&mut self, v: &mut Value) {
        if let Some((id,kind)) = projection(v) && self.matches(id) {
            if kind==Projection::Length {
                self.plan.projection.get_or_insert(kind);
            } else if self.plan.projection!=Some(kind)
                && !(kind==Projection::Word && self.plan.projection==Some(Projection::Boolean))
            {
                self.escapes = true;
            }
            return;
        }
        if let Expr::Local(id) = v.value {
            self.plan.status |= id==self.status;
            self.escapes |= self.matches(id);
        }
        analysis::children(v,|child| self.inspect(child));
    }

    fn lower(&self, v: &mut Value) {
        if let Some((id,kind)) = projection(v) && self.matches(id) {
            v.value = if kind==Projection::Length && self.plan.projection!=Some(kind) {
                let mut word = vec![0;32];
                word[31] = 32;
                Expr::Constant(word)
            } else {
                Expr::Local(self.data)
            };
        } else {
            analysis::children(v,|child| self.lower(child));
        }
    }
}

fn forward_lengths(uses: &Uses, tail: &mut [Stmt]) -> Vec<Local> {
    let mut removed = Vec::new();
    for i in 0..tail.len() {
        let (head,rest) = tail.split_at_mut(i+1);
        let Stmt::Decl {binding,value} = &mut head[i] else { continue };
        let Some((id,Projection::Length)) = projection(value) else { continue };
        if !uses.matches(id) { continue; }
        let mut count = 0;
        let assigned = analysis::any_value(rest,&|v,target| target && analysis::local(v)==Some(*binding));
        if assigned { continue; }
        for stmt in rest.iter_mut() {
            analysis::values_mut(stmt,&mut |v| count += analysis::uses(v,*binding));
            if count>1 { break; }
        }
        if count!=1 { continue; }
        uses.lower(value);
        for stmt in rest {
            analysis::values_mut(stmt,&mut |v| inline::substitute(v,&[*binding],std::slice::from_ref(value)));
        }
        removed.push(*binding);
    }
    removed
}

fn accumulation(tail: &mut [Stmt], data: Local) -> Option<(Local,u8,usize)> {
    let (input,offset) = match tail.first()? {
        Stmt::Decl {binding,value} if matches!(value.value,Expr::Local(id) if id==data) => (*binding,1),
        _ => (data,0),
    };
    let Stmt::Assign {target,value} = tail.get(offset)? else { return None };
    let Expr::Local(dst) = target.value else { return None };
    let Expr::Binary {op,left,right,..} = &value.value else { return None };
    if !matches!(left.value,Expr::Local(id) if id==dst)
        || !matches!(right.value,Expr::Local(id) if id==input) { return None; }
    let opcode = match op {
        Token::Plus => ADD, Token::Minus => SUB, Token::Star => MUL,
        Token::BitAnd => AND, Token::BitOr => OR, Token::BitXor => XOR,
        _ => return None,
    };
    (!analysis::escapes(&tail[offset+1..], &[data,input])).then_some((dst,opcode,offset+1))
}

fn simple_call(stmt: &Stmt) -> Option<(Local, Local, &[Value])> {
    let Stmt::TupleDecl { bindings, value } = stmt else { return None };
    let [ok, reply] = bindings.as_slice() else { return None };
    let Expr::Call { target: Target::Builtin(Builtin::Call), args, .. } = &value.value else { return None };
    if !args[..2].iter().all(|v| matches!(v.value, Expr::Constant(_))) { return None; }
    match &args[2].value {
        Expr::Constant(_) => (),
        Expr::Cast { value, .. } if mutation::scalar(value) => {
            let mut independent = true;
            analysis::visit(value, &mut |e| independent &= !matches!(e, Expr::Local(_)));
            if !independent { return None; }
        }
        _ => return None,
    }
    Some((*ok, *reply, args))
}

fn require_success(v: &Value, success: bool, pending: &mut analysis::Live) -> bool {
    match &v.value {
        Expr::Unary { op: Token::Not, operand } => require_success(operand, !success, pending),
        Expr::Binary { op, left, right, .. }
            if matches!((op, success), (Token::And, true) | (Token::Or, false)) =>
            require_success(left, success, pending) && require_success(right, success, pending),
        Expr::Local(id) if success => pending.remove(id),
        _ => false,
    }
}

struct CheckedCalls<'a> {
    calls: Vec<&'a [Value]>,
    data: Local,
    failure: Option<&'a [u8]>,
    projection: Projection,
    lowered: Block,
}

impl<'a> CheckedCalls<'a> {
    fn plan(body: &'a [Stmt]) -> Option<Self> {
        let (first, mut rest) = body.split_first()?;
        let (status, data, args) = simple_call(first)?;
        let mut calls = vec![args];
        let mut pending = analysis::Live::from([status]);
        let mut unused = vec![status];
        let mut lowered = vec![first.clone()];
        let mut aliases = analysis::Live::from([data]);
        while let Some((stmt, tail)) = rest.split_first() {
            if let Some((ok, ignored, args)) = simple_call(stmt) {
                calls.push(args);
                pending.insert(ok);
                unused.extend([ok, ignored]);
            } else if let Stmt::Decl { binding, value } = stmt
                && analysis::local(value).is_some_and(|id| aliases.contains(&id))
            {
                aliases.insert(*binding);
                lowered.push(stmt.clone());
            } else {
                break;
            }
            rest = tail;
        }
        if calls.len() < 2 { return None; }
        let mut failure = None;
        while !pending.is_empty() {
            let (stmt, tail) = rest.split_first()?;
            let Stmt::If { condition, then_body, else_branch: None } = stmt else { return None };
            if !require_success(condition, false, &mut pending) { return None; }
            let payload = match then_body.as_slice() {
                [Stmt::Revert(None)] => None,
                [Stmt::Revert(Some(Value { ty: Ty::Bytes, value: Expr::Constant(error), .. }))] =>
                    Some(error.as_slice()),
                _ => return None,
            };
            if *failure.get_or_insert(payload) != payload { return None; }
            rest = tail;
        }
        if analysis::escapes(rest, &unused) { return None; }
        lowered.extend_from_slice(rest);
        let plans = analyze(&mut lowered);
        let projection = plans.get(&data)?.projection?;
        if projection == Projection::Length { return None; }
        Some(Self { calls, data, failure: failure?, projection, lowered })
    }
}

impl Generator<'_> {
    pub(super) fn checked_calls(&self, body: &[Stmt]) -> Result<bool> {
        let Some(plan) = CheckedCalls::plan(body) else { return Ok(false) };
        let [_, aliases @ .., exit] = plan.lowered.as_slice() else { return Ok(false) };
        let (result, op) = match exit {
            Stmt::Halt(Some(v)) => (v, RETURN),
            Stmt::Revert(Some(v)) => (v, REVERT),
            _ => return Ok(false),
        };
        if !expressions::stackable(result) { return Ok(false); }
        let a = &self.a;
        let saved = u32::try_from(plan.calls.len() - 1)?;
        let flags = SCRATCH + 4;
        let start = a.peak().max(flags.checked_add(saved).context("too many calls")?);
        let size = match plan.failure {
            Some(error) => u32::try_from(error.len())?.checked_add(4).context("error too large")?,
            None => 0,
        };
        let raw = start.checked_add(size).context("error too large")?;
        let mut scope = Scope::default();
        scope.vars.insert(plan.data, raw);
        for stmt in aliases {
            let Stmt::Decl { binding, value } = stmt else { return Ok(false) };
            let Some(id) = analysis::local(value) else { return Ok(false) };
            if !scope.vars.contains_key(&id) { return Ok(false); }
            scope.vars.insert(*binding, raw);
        }
        let width = values::width(&result.ty).context("expected scalar result")?;
        a.reserve_prefix(start);
        if let Some(error) = plan.failure { a.push_parts(&(size-4).to_le_bytes(), error); }
        for (i, args) in plan.calls.iter().enumerate() {
            self.send_raw(&scope, args, 0, None)?;
            if i == 0 {
                a.pair(SCRATCH, 5, SWAP);
            } else if i < saved as usize {
                a.pair(flags + i as u32, 1, SWAP);
            }
        }
        let fail = a.label();
        let check = a.label();
        a.branch_top(check);
        a.mark(fail);
        a.pair(start, size, REVERT);
        a.mark(check);
        for index in 0..saved {
            let success = a.label();
            a.pair(flags + index, 1, DUP);
            a.branch_top(success);
            a.jump(fail);
            a.mark(success);
        }
        a.require_reply_word();
        if plan.projection == Projection::Boolean {
            a.dup(raw, 32);
            a.push_word(2);
            a.op(LT);
            a.require_top();
        }
        self.stack(&scope, result, width, 0)?;
        a.pair(0, width, SWAP);
        a.pair(0, width, op);
        Ok(true)
    }
}

fn analyze_block(body: &mut Block, plans: &mut HashMap<Local,Plan>) {
    let mut i = 0;
    while i < body.len() {
        let (head,rest) = body.split_at_mut(i+1);
        i += 1;
        let (status,data) = match &mut head[i-1] {
            Stmt::TupleDecl {bindings,value:Value {value:Expr::Call {
                target:Target::Builtin(Builtin::Call),..
            },..}} => (bindings[0],bindings[1]),
            Stmt::Block(b) | Stmt::While(b) => {
                analyze_block(b,plans);
                continue;
            }
            Stmt::If {then_body,else_branch,..} => {
                analyze_block(then_body,plans);
                if let Some(Stmt::Block(b)) = else_branch.as_deref_mut() { analyze_block(b,plans); }
                continue;
            }
            _ => continue,
        };
        let guard = rest.first().is_some_and(|s| external::failure_guard(s,status));
        let tail = &mut rest[usize::from(guard)..];
        if let [stmt] = tail && external::direct(stmt,status,data) { continue; }
        let mut uses = Uses {status,data,aliases:Default::default(),escapes:false,
            plan:Plan {guard,status:false,projection:None,accumulate:None}};
        let mut eager_path = true;
        for stmt in tail.iter_mut() {
            if let Some(binding) = analysis::alias(Some(stmt),data).or_else(|| match stmt {
                Stmt::Decl {binding,value} if analysis::local(value).is_some_and(|id| uses.aliases.contains(&id)) => Some(*binding),
                _ => None,
            }) {
                uses.aliases.insert(binding);
                continue;
            }
            if eager_path && let Some((id,kind)) = first(stmt) && uses.matches(id)
                && kind!=Projection::Length
            {
                uses.plan.projection = Some(kind);
                eager_path = false;
            }
            eager_path = eager_path && matches!(stmt, Stmt::Decl {value,..}
                if analysis::discardable(value,&Default::default()));
            analysis::values_mut(stmt,&mut |v| uses.inspect(v));
            if uses.escapes { break; }
        }
        if uses.escapes { continue; }
        let lengths = if matches!(uses.plan.projection,Some(Projection::Word | Projection::Boolean)) {
            forward_lengths(&uses,tail)
        } else { Vec::new() };
        if !uses.aliases.is_empty() || !lengths.is_empty() {
            body.retain(|stmt| !matches!(stmt,Stmt::Decl {binding,..}
                if uses.aliases.contains(binding) || lengths.contains(binding)));
        }
        let mut removed = usize::from(guard);
        let tail = &mut body[i+removed..];
        for stmt in tail.iter_mut() { analysis::values_mut(stmt,&mut |v| uses.lower(v)); }
        if guard && !uses.plan.status && uses.plan.projection==Some(Projection::Word)
            && let Some((dst,op,n)) = accumulation(tail,data)
        {
            uses.plan.accumulate = Some((dst,op));
            removed += n;
        }
        plans.insert(data,uses.plan);
        body.drain(i..i+removed);
    }
}

pub(super) fn analyze(body: &mut Block) -> Rc<HashMap<Local,Plan>> {
    let mut plans = HashMap::new();
    analyze_block(body,&mut plans);
    Rc::new(plans)
}
