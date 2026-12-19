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
