use super::*;

fn number(n: usize) -> Value {
    let mut bytes = vec![0; 32];
    bytes[24..].copy_from_slice(&(n as u64).to_be_bytes());
    Value { ty: Ty::Uint, value: Expr::Constant(bytes), origin: None }
}

fn binary(ty: Ty, op: Token, left: Value, right: Value) -> Value {
    Value {
        ty, origin: left.origin.clone(),
        value: Expr::Binary { op, left: Box::new(left), right: Box::new(right), check_divisor: false },
    }
}

fn guard(counter: &Value, limit: usize, then_body: Block) -> Stmt {
    let condition = binary(Ty::Bool, Token::Gt, counter.clone(), number(limit));
    Stmt::If { condition, then_body, else_branch: None }
}

fn length(v: &Value, array: Local) -> bool {
    matches!(&v.value, Expr::Call { target: Target::Builtin(Builtin::Len), args, .. }
        if local(&args[0]) == Some(array))
}

fn last(v: &Value, array: Local) -> bool {
    let Expr::Index { base, index, .. } = &v.value else { return false };
    local(base) == Some(array) && matches!(&index.value,
        Expr::Binary { op: Token::Minus, left, right, .. }
        if length(left, array) && constant(right) == Some(1))
}

fn immutable(v: &Value, writes: &analysis::Live) -> bool {
    if let Expr::Call { target: Target::Constructor, args, .. } = &v.value {
        return args.iter().all(|arg| immutable(arg, writes));
    }
    if !mutation::scalar(v) { return false; }
    let mut captured = false;
    analysis::visit(v, &mut |e| {
        if let Expr::Local(id) = e { captured |= writes.contains(id); }
    });
    !captured
}

struct View<'a> {
    array: Local,
    count: Local,
    aliases: analysis::Live,
    length: Value,
    item: Option<&'a Value>,
    popped: bool,
}

impl View<'_> {
    fn project(&self, v: &mut Value) -> bool {
        if length(v, self.array) {
            *v = self.length.clone();
            return true;
        }
        if local(v).is_some_and(|id| self.aliases.contains(&id))
            || (!self.popped && last(v, self.array))
        {
            let Some(item) = self.item else { return false };
            *v = item.clone();
            return true;
        }
        if local(v) == Some(self.array) || local(v) == Some(self.count) { return false; }
        if matches!(&v.value, Expr::Call { target: Target::Constructor, .. }) { return false; }
        let mut valid = true;
        analysis::children(v, |child| valid &= self.project(child));
        if let Expr::Field { base, index } = &v.value
            && let Expr::Call { target: Target::Constructor, args, .. } = &base.value
        {
            *v = args[*index].clone();
        }
        valid
    }

    fn iteration(&mut self, steps: &[Stmt], remaining: usize, budget: &mut usize) -> Option<Block> {
        let mut out = Vec::new();
        for step in steps {
            match step {
                Stmt::Decl { binding, value } if !self.popped && last(value, self.array) => {
                    self.aliases.insert(*binding);
                }
                Stmt::Assign { target, value } => {
                    let id = local(target)?;
                    if id == self.count || id == self.array || self.aliases.contains(&id) { return None; }
                    let mut rhs = value.clone();
                    if !self.project(&mut rhs) || !mutation::scalar(&rhs) { return None; }
                    let mut cost = 0;
                    analysis::visit(&rhs, &mut |_| cost += 1);
                    *budget = budget.checked_sub(cost)?;
                    out.push(Stmt::Assign { target: target.clone(), value: rhs });
                }
                _ => {
                    if self.popped || local(&resize(step, Builtin::Pop)?[0]) != Some(self.array) {
                        return None;
                    }
                    self.popped = true;
                    self.length = number(remaining - 1);
                }
            }
        }
        (self.popped && !out.is_empty()).then_some(out)
    }
}

fn countdown(body: &[Stmt]) -> Option<(&Value, &[Stmt])> {
    let [Stmt::If { condition, then_body, else_branch: None }, steps @ ..,
        Stmt::Assign { target, value }] = body else { return None };
    if !matches!(then_body.as_slice(), [Stmt::Break]) { return None; }
    let Expr::Binary { op: Token::EqEq | Token::Le, left, right, .. } = &condition.value else { return None };
    let counter = local(left)?;
    if left.ty != Ty::Uint || constant(right) != Some(0) || local(target) != Some(counter) { return None; }
    let Expr::Binary { op: Token::Minus, left: current, right: step, .. } = &value.value else { return None };
    (local(current) == Some(counter) && constant(step) == Some(1)).then_some((target, steps))
}

fn expand(body: &[Stmt]) -> Option<(usize, Block)> {
    let [prefix @ .., Stmt::While(inner), exit] = body else { return None };
    let (counter, steps) = countdown(inner)?;
    let count = local(counter)?;
    let array = local(&steps.iter().find_map(|s| resize(s, Builtin::Pop))?[0])?;
    let index = prefix.iter().rposition(|stmt| matches!(stmt, Stmt::Decl { binding, .. } if *binding == array))?;
    let Stmt::Decl { value, .. } = &prefix[index] else { return None };
    let Expr::Array(items) = &value.value else { return None };
    if items.is_empty() || items.len() > 32 || analysis::escapes(&prefix[index+1..], &[array]) {
        return None;
    }
    let writes = analysis::writes(&body[index+1..]);
    if !items.iter().all(|item| immutable(item, &writes)) { return None; }
    let mut exit = exit.clone();
    let result = match &mut exit {
        Stmt::Halt(Some(v)) | Stmt::Revert(Some(v)) => v,
        Stmt::Return(values) if values.len() == 1 => &mut values[0],
        _ => return None,
    };
    let view = View {
        array, count, aliases: analysis::Live::new(), item: None, popped: true,
        length: binary(Ty::Uint, Token::Minus, number(items.len()), counter.clone()),
    };
    if !view.project(result) || !mutation::scalar(result) { return None; }
    let mut budget = 384;
    let mut chain = None;
    for (i, item) in items.iter().enumerate() {
        let mut row = View {
            array, count, aliases: analysis::Live::new(), item: Some(item), popped: false,
            length: number(i+1),
        };
        let mut updates = row.iteration(steps, i+1, &mut budget)?;
        updates.extend(chain);
        chain = Some(guard(counter, items.len()-i-1, updates));
    }
    Some((index, vec![guard(counter, items.len(), vec![Stmt::Revert(None)]), chain?, exit]))
}

pub(super) fn simplify(body: &mut Block) {
    if let Some((index, replacement)) = expand(body) {
        body.truncate(body.len()-2);
        body.remove(index);
        body.extend(replacement);
    }
}
