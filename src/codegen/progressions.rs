use super::*;
use analysis::{Live, local};
use Token::{Minus, Plus, Star};

fn number(n: u8) -> Value {
    let mut bytes = vec![0; 32];
    bytes[31] = n;
    Value { ty: Ty::Uint, origin: None, value: Expr::Constant(bytes) }
}

fn is(v: &Value, n: u8) -> bool {
    matches!(&v.value, Expr::Constant(data) if data.len() == 32 && data[..31] == [0; 31] && data[31] == n)
}

fn binary(op: Token, left: Value, right: Value) -> Value {
    match op {
        Plus if is(&left, 0) => return right,
        Plus | Minus if is(&right, 0) => return left,
        Minus if dce::same_scalar(&left, &right) => return number(0),
        Star if is(&left, 0) || is(&right, 0) => return number(0),
        Star if is(&left, 1) => return right,
        Star if is(&right, 1) => return left,
        _ => (),
    }
    Value {
        origin: left.origin.clone().or_else(|| right.origin.clone()),
        ty: Ty::Uint,
        value: Expr::Binary { op, left: Box::new(left), right: Box::new(right), check_divisor: false },
    }
}

fn product(a: Value, b: Value) -> Value {
    binary(Star, a, b)
}

fn invariant(v: &Value, varying: &Live) -> bool {
    let mut fixed = true;
    analysis::visit(v, &mut |expr| {
        if let Expr::Local(id) = expr { fixed &= !varying.contains(id); }
    });
    fixed
}

fn pure(v: &Value) -> bool {
    v.ty == Ty::Uint && expressions::stackable(v) && analysis::repeatable(v)
        && analysis::discardable(v, &Default::default())
}

fn size(v: &Value) -> usize {
    let mut nodes = 0;
    analysis::visit(v, &mut |_| nodes += 1);
    nodes
}

#[derive(Clone)]
struct Polynomial([Value; 3]);

impl Polynomial {
    fn constant(v: Value) -> Self {
        Self([v, number(0), number(0)])
    }

    fn degree(&self) -> usize {
        self.0.iter().rposition(|c| !is(c, 0)).unwrap_or(0)
    }

    fn combine(self, op: &Token, other: Self) -> Option<Self> {
        let mut terms = Self::constant(number(0));
        match op {
            Plus | Minus => {
                for (i, (a, b)) in self.0.into_iter().zip(other.0).enumerate() {
                    terms.0[i] = binary(op.clone(), a, b);
                }
            }
            Star if self.degree() + other.degree() <= 2 => {
                for (i, a) in self.0.iter().enumerate().take(self.degree() + 1) {
                    for (j, b) in other.0.iter().enumerate().take(other.degree() + 1) {
                        let term = product(a.clone(), b.clone());
                        terms.0[i + j] = binary(Plus, terms.0[i + j].clone(), term);
                    }
                }
            }
            _ => return None,
        }
        (terms.0.iter().map(size).sum::<usize>() <= 128).then_some(terms)
    }

    fn derive(v: &Value, varying: &Live, values: &HashMap<Local, Self>) -> Option<Self> {
        if v.ty != Ty::Uint { return None; }
        if let Some(id) = local(v) && varying.contains(&id) {
            return values.get(&id).cloned();
        }
        if invariant(v, varying) { return Some(Self::constant(v.clone())); }
        let Expr::Binary { op, left, right, .. } = &v.value else { return None };
        Self::derive(left, varying, values)?.combine(op, Self::derive(right, varying, values)?)
    }

    fn sum(self, count: &Value) -> Value {
        let [constant, linear, square] = self.0;
        let mut total = product(constant, count.clone());
        let pairs = product(count.clone(), binary(Minus, count.clone(), number(1)));
        if !is(&linear, 0) {
            let triangle = binary(Token::Slash, pairs.clone(), number(2));
            total = binary(Plus, total, product(linear, triangle));
        }
        if !is(&square, 0) {
            let odd = binary(Minus, product(number(2), count.clone()), number(1));
            let squares = binary(Token::Slash, product(pairs, odd), number(6));
            total = binary(Plus, total, product(square, squares));
        }
        total
    }
}

struct Change<'a> {
    target: &'a Value,
    op: Token,
    amount: &'a Value,
}

impl<'a> Change<'a> {
    fn parse(target: &'a Value, value: &'a Value) -> Option<(Local, Self)> {
        let id = local(target)?;
        let Expr::Binary { op, left, right, .. } = &value.value else { return None };
        let amount = match op {
            Plus | Minus if local(left) == Some(id) => right.as_ref(),
            Plus if local(right) == Some(id) => left.as_ref(),
            _ => return None,
        };
        if !pure(amount) || analysis::references(amount, id) { return None; }
        Some((id, Self { target, op: op.clone(), amount }))
    }

    fn apply(&self, delta: Value) -> Stmt {
        Stmt::Assign {
            target: self.target.clone(),
            value: binary(self.op.clone(), self.target.clone(), delta),
        }
    }
}

#[derive(Clone, Default)]
struct Bounds {
    upper: HashMap<Local, u32>,
    positive: Live,
}

impl Bounds {
    fn upper(&self, value: &Value) -> Option<u32> {
        local(value).and_then(|id| self.upper.get(&id).copied())
            .or_else(|| facts::unsigned_bound(value))
    }

    fn enter(&mut self, condition: &Value) {
        if let Expr::Binary { op: Token::Gt | Token::NotEq, left, right, .. } = &condition.value
            && left.ty == Ty::Uint && is(right, 0) && let Some(id) = local(left)
        {
            self.positive.insert(id);
        }
    }

    fn forget(&mut self, id: Local) {
        self.upper.remove(&id);
        self.positive.remove(&id);
    }
}

struct Range<'a> {
    index: Local,
    count: &'a Value,
    descending: bool,
}

impl<'a> Range<'a> {
    fn parse(
        condition: &'a Value, post: bool, bounds: &Bounds, changes: &BTreeMap<Local, Change<'a>>,
        varying: &Live,
    ) -> Option<Self> {
        let (condition, invert) = match &condition.value {
            Expr::Unary { op: Token::Not, operand } => (operand.as_ref(), true),
            _ => (condition, false),
        };
        let Expr::Binary { op, left, right, .. } = &condition.value else { return None };
        let descending = match (op, invert) {
            (Token::Le, false) | (Token::Gt, true) => Some(true),
            (Token::Ge, false) | (Token::Lt, true) => Some(false),
            (Token::EqEq, false) | (Token::NotEq, true) => None,
            _ => return None,
        };
        let (cursor, limit, descending) = if local(left).is_some_and(|id| changes.contains_key(&id)) {
            (left.as_ref(), right.as_ref(), descending)
        } else {
            (right.as_ref(), left.as_ref(), descending.map(|d| !d))
        };
        let index = local(cursor)?;
        let step = changes.get(&index)?;
        let down = step.op == Minus;
        if !is(step.amount, 1) || descending.is_some_and(|d| d != down)
            || !pure(limit) || !invariant(limit, varying) { return None; }
        let (start, count) = if down { (limit, cursor) } else { (cursor, limit) };
        if bounds.upper(start)? != 0 || bounds.upper(count)? < 4 { return None; }
        if post && !bounds.positive.contains(&local(count)?) { return None; }
        Some(Self { index, count, descending: down })
    }
}

fn summarize(body: &[Stmt], bounds: &Bounds) -> Option<Block> {
    let (guard, steps, post) = match body {
        [guard @ Stmt::If { .. }, steps @ ..] => (guard, steps, false),
        [steps @ .., guard @ Stmt::If { .. }] => (guard, steps, true),
        _ => return None,
    };
    let Stmt::If { condition, then_body, else_branch: None } = guard else { return None };
    if !matches!(then_body.as_slice(), [Stmt::Break]) { return None; }
    let mut changes = BTreeMap::new();
    let mut varying = Live::new();
    for stmt in steps {
        let id = match stmt {
            Stmt::Decl { binding, value } if pure(value) => *binding,
            Stmt::Assign { target, value } => {
                let (id, change) = Change::parse(target, value)?;
                changes.insert(id, change);
                id
            }
            _ => return None,
        };
        if !varying.insert(id) { return None; }
    }
    if changes.len() < 2 { return None; }
    let range = Range::parse(condition, post, bounds, &changes, &varying)?;
    let reverse = range.descending && steps.iter().any(|stmt| match stmt {
        Stmt::Assign { target, value } if local(target) != Some(range.index) =>
            analysis::references(value, range.index),
        Stmt::Decl { value, .. } => analysis::references(value, range.index),
        _ => false,
    });
    let mut values = HashMap::new();
    let mut induction = Vec::new();
    for (&id, change) in &changes {
        if !invariant(change.amount, &varying) { continue; }
        let (initial, stride) = if id == range.index && reverse {
            (number(1), number(1))
        } else if id == range.index && !range.descending {
            (number(0), number(1))
        } else {
            let step = binary(change.op.clone(), number(0), change.amount.clone());
            if reverse {
                let last = binary(Minus, range.count.clone(), number(1));
                let first = binary(Plus, change.target.clone(), product(last, step.clone()));
                (first, binary(Minus, number(0), step))
            } else {
                (change.target.clone(), step)
            }
        };
        values.insert(id, Polynomial([initial, stride, number(0)]));
        if id != range.index {
            induction.push(change.apply(product(change.amount.clone(), range.count.clone())));
        }
    }
    let mut result = Vec::new();
    for stmt in steps {
        match stmt {
            Stmt::Decl { binding, value } => {
                let polynomial = Polynomial::derive(value, &varying, &values)?;
                values.insert(*binding, polynomial);
            }
            Stmt::Assign { target, .. } => {
                let id = local(target)?;
                let change = &changes[&id];
                if let Some(poly) = values.get_mut(&id) {
                    poly.0[0] = binary(change.op.clone(), poly.0[0].clone(), change.amount.clone());
                } else {
                    let delta = Polynomial::derive(change.amount, &varying, &values)?;
                    result.push(change.apply(delta.sum(range.count)));
                }
            }
            _ => return None,
        }
    }
    result.extend(induction);
    result.push(Stmt::Assign {
        target: changes[&range.index].target.clone(),
        value: if range.descending { number(0) } else { range.count.clone() },
    });
    let mut cost = 0;
    for stmt in &result {
        if let Stmt::Assign { value, .. } = stmt { cost += size(value); }
    }
    (cost <= 1024).then_some(result)
}

fn rewrite(body: &mut [Stmt], mut bounds: Bounds) {
    for stmt in body {
        match stmt {
            Stmt::Decl { binding, value } => {
                if let Some(high) = bounds.upper(value) { bounds.upper.insert(*binding, high); }
            }
            Stmt::Assign { target, .. } => {
                if let Some(id) = local(target) { bounds.forget(id); }
            }
            Stmt::While(steps) => {
                let replacement = summarize(steps, &bounds);
                for id in analysis::writes(steps) { bounds.forget(id); }
                if let Some(updates) = replacement {
                    *stmt = Stmt::Block(updates);
                } else {
                    rewrite(steps, bounds.clone());
                }
            }
            Stmt::If { .. } | Stmt::Block(_) => {
                let writes = analysis::writes(std::slice::from_ref(stmt));
                match stmt {
                    Stmt::If { condition, then_body, else_branch } => {
                        let mut yes = bounds.clone();
                        yes.enter(condition);
                        rewrite(then_body, yes);
                        if let Some(other) = else_branch {
                            rewrite(std::slice::from_mut(other.as_mut()), bounds.clone());
                        }
                    }
                    Stmt::Block(inner) => rewrite(inner, bounds.clone()),
                    _ => unreachable!(),
                }
                for id in writes { bounds.forget(id); }
            }
            _ => (),
        }
    }
}

pub(super) fn simplify(program: &mut Program) {
    rewrite(&mut program.body, Bounds::default());
    for function in &mut program.functions {
        rewrite(&mut function.body, Bounds::default());
    }
}
