use super::*;
use analysis::Live;

fn depends_on(value: &Value, bindings: &Live) -> bool {
    let mut found = false;
    analysis::visit(value, &mut |expr| {
        if let Expr::Local(id) = expr {
            found |= bindings.contains(id);
        }
    });
    found
}

fn total_scalar(value: &Value) -> bool {
    expressions::stackable(value) && analysis::discardable(value, &Default::default())
}

#[derive(Default)]
struct Invariants {
    declarations: Live,
    temporaries: Live,
    results: Live,
}

impl Invariants {
    fn collect(body: &[Stmt]) -> Option<Self> {
        if !body.iter().any(|stmt| matches!(stmt, Stmt::Decl { .. }))
            || analysis::any_value(body, &|value, _| !analysis::repeatable(value))
        {
            return None;
        }
        let mut varying = analysis::writes(body);
        let mut plan = Self::default();
        for stmt in body {
            match stmt {
                Stmt::Decl { binding, value }
                    if !varying.contains(binding) && !depends_on(value, &varying) =>
                {
                    plan.declarations.insert(*binding);
                    if values::width(&value.ty).is_none() {
                        plan.temporaries.insert(*binding);
                    } else if !analysis::stable(value) {
                        plan.results.insert(*binding);
                    }
                }
                Stmt::Decl { binding, value } if total_scalar(value) => {
                    varying.insert(*binding);
                }
                Stmt::Assign { target, value }
                    if analysis::local(target).is_some() && total_scalar(value) => (),
                _ => break,
            }
        }
        if plan.results.is_empty() { return None; }
        let mut used = false;
        for stmt in body.iter().filter(|stmt| !plan.lifts(stmt)) {
            let remaining = std::slice::from_ref(stmt);
            if analysis::any_value(remaining, &|v, _| depends_on(v, &plan.temporaries)) {
                return None;
            }
            used |= analysis::any_value(remaining, &|v, _| depends_on(v, &plan.results));
        }
        used.then_some(plan)
    }

    fn lifts(&self, stmt: &Stmt) -> bool {
        matches!(stmt, Stmt::Decl { binding, .. } if self.declarations.contains(binding))
    }
}

fn extract(body: &mut Block) -> Option<Stmt> {
    let (guard, steps) = match body.as_slice() {
        [Stmt::If { condition, then_body, else_branch: None }, rest @ ..]
            if matches!(then_body.as_slice(), [Stmt::Break]) =>
        {
            if !analysis::repeatable(condition) || !total_scalar(condition) { return None; }
            (Some(condition), rest)
        }
        steps => (None, steps),
    };
    let plan = Invariants::collect(steps)?;
    let enter = guard.map(|condition| Value {
        ty: Ty::Bool,
        origin: condition.origin.clone(),
        value: Expr::Unary { op: Token::Not, operand: Box::new(condition.clone()) },
    });
    let (mut once, repeated): (Block, Block) = std::mem::take(body)
        .into_iter().partition(|stmt| plan.lifts(stmt));
    once.push(Stmt::While(repeated));
    let scoped = Stmt::Block(once);
    Some(match enter {
        Some(condition) => Stmt::If {
            condition, then_body: vec![scoped], else_branch: None,
        },
        None => scoped,
    })
}

fn simplify_statement(stmt: &mut Stmt) {
    match stmt {
        Stmt::While(body) => {
            body.iter_mut().for_each(simplify_statement);
            if let Some(replacement) = extract(body) {
                *stmt = replacement;
            }
        }
        Stmt::Block(body) => body.iter_mut().for_each(simplify_statement),
        Stmt::If { then_body, else_branch, .. } => {
            then_body.iter_mut().for_each(simplify_statement);
            if let Some(other) = else_branch { simplify_statement(other); }
        }
        _ => (),
    }
}

pub(super) fn guarded_scalars(body: &[Stmt], scope: &Scope) -> Vec<Local> {
    let Some(skip) = body.iter().position(|stmt| matches!(stmt,
        Stmt::If { then_body, .. } if matches!(then_body.as_slice(), [Stmt::Continue])
    )) else { return Vec::new() };
    if analysis::any_value(body, &|value, _| !analysis::repeatable(value)) {
        return Vec::new();
    }
    let writes = analysis::writes(body);
    body[skip + 1..].iter().filter_map(|stmt| {
        let Stmt::Decl { binding, value } = stmt else { return None };
        if values::width(&value.ty).is_none() || writes.contains(binding) || total_scalar(value) {
            return None;
        }
        let mut independent = true;
        analysis::visit(value, &mut |expr| {
            if let Expr::Local(id) = expr {
                independent &= scope.vars.contains_key(id) && !writes.contains(id);
            }
        });
        independent.then_some(*binding)
    }).collect()
}

pub(super) fn simplify(program: &mut Program) {
    program.body.iter_mut().for_each(simplify_statement);
    for function in &mut program.functions {
        function.body.iter_mut().for_each(simplify_statement);
    }
}
