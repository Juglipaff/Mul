use super::*;
use num_bigint::BigUint;
use num_traits::{One, Zero};

struct Form<'a> {
    terms: Vec<(&'a Value, BigUint)>,
    offset: BigUint,
    mask: BigUint,
    merged: bool,
}

fn constant(n: &BigUint) -> Value {
    let mut bytes = vec![0; 32];
    let data = n.to_bytes_be();
    bytes[32 - data.len()..].copy_from_slice(&data);
    Value { ty: Ty::Uint, value: Expr::Constant(bytes), origin: None }
}

fn binary(op: Token, left: Value, right: Value) -> Value {
    Value {
        ty: Ty::Uint,
        origin: left.origin.clone(),
        value: Expr::Binary { op, left: Box::new(left), right: Box::new(right), check_divisor: false },
    }
}

fn size(v: &Value) -> usize {
    let mut nodes = 0;
    analysis::visit(v, &mut |_| nodes += 1);
    nodes
}

impl<'a> Form<'a> {
    fn collect(value: &'a Value) -> Option<Self> {
        if value.ty != Ty::Uint || !mutation::scalar(value) { return None; }
        let mut form = Self {
            terms: Vec::new(),
            offset: BigUint::zero(),
            mask: (BigUint::one() << 256usize) - 1u32,
            merged: false,
        };
        form.add(value, BigUint::one())?;
        Some(form)
    }

    fn add(&mut self, v: &'a Value, factor: BigUint) -> Option<()> {
        if factor.is_zero() { return Some(()); }
        match &v.value {
            Expr::Constant(data) => {
                self.offset += factor * BigUint::from_bytes_be(data);
                self.offset &= &self.mask;
            }
            Expr::Binary { op: op @ (Token::Plus | Token::Minus), left, right, .. } => {
                self.add(left, factor.clone())?;
                let rhs = if *op == Token::Minus { &self.mask - factor + 1u32 } else { factor };
                self.add(right, rhs)?;
            }
            Expr::Binary { op: Token::Star, left, right, .. } => {
                for (scalar, input) in [(left, right), (right, left)] {
                    if let Expr::Constant(bytes) = &scalar.value {
                        let scale = (factor * BigUint::from_bytes_be(bytes)) & &self.mask;
                        return self.add(input, scale);
                    }
                }
                self.term(v, factor)?;
            }
            _ => self.term(v, factor)?,
        }
        Some(())
    }

    fn term(&mut self, input: &'a Value, factor: BigUint) -> Option<()> {
        if let Some(index) = self.terms.iter().position(|(v, _)| same_scalar(v, input)) {
            self.merged = true;
            let weight = &mut self.terms[index].1;
            *weight += factor;
            *weight &= &self.mask;
            if weight.is_zero() { self.terms.remove(index); }
        } else {
            if self.terms.len() == 16 { return None; }
            self.terms.push((input, factor));
        }
        Some(())
    }

    fn finish(self) -> Value {
        let mut products = self.terms.into_iter().map(|(base, factor)| {
            if factor.is_one() { base.clone() }
            else { binary(Token::Star, base.clone(), constant(&factor)) }
        });
        let Some(first) = products.next() else { return constant(&self.offset) };
        let sum = products.fold(first, |a,b| binary(Token::Plus, a, b));
        if self.offset.is_zero() { return sum; }
        if self.offset.bits() == 256 {
            binary(Token::Minus, sum, constant(&(self.mask - self.offset + 1u32)))
        } else {
            binary(Token::Plus, sum, constant(&self.offset))
        }
    }
}

pub(in crate::codegen) fn compact(value: &Value) -> Option<Value> {
    let result = Form::collect(value)?.finish();
    (size(&result) < size(value)).then_some(result)
}

fn replacement(prefix: &[Stmt], output: &Value) -> Option<(usize, Value)> {
    let mut form = Form::collect(output)?;
    form.merged = false;
    let mut writes = Live::new();
    let mut repeated = false;
    let mut original = size(output);
    let mut start = prefix.len();
    for (index, stmt) in prefix.iter().enumerate().rev() {
        let (id, value) = match stmt {
            Stmt::Decl { binding, value } => (*binding, value),
            Stmt::Assign { target, value } if let Some(id) = analysis::local(target) => (id, value),
            _ => break,
        };
        if value.ty != Ty::Uint || !mutation::scalar(value) { break; }
        if form.terms.iter().any(|(v, _)|
            analysis::local(v) != Some(id) && analysis::references(v, id)) { break; }
        if let Some(term) = form.terms.iter().position(|(v,_)| analysis::local(v) == Some(id)) {
            let (_, factor) = form.terms.remove(term);
            form.add(value, factor)?;
            if matches!(stmt, Stmt::Assign { .. }) {
                repeated |= !writes.insert(id);
            }
            original += size(value);
        }
        start = index;
    }
    if !repeated && !form.merged { return None; }
    let result = form.finish();
    (size(&result) < original).then_some((start, result))
}

fn scalar_step(stmt: &Stmt) -> Option<(Local, &Value)> {
    let (id, value) = match stmt {
        Stmt::Decl { binding, value } => (*binding, value),
        Stmt::Assign { target, value } => (analysis::local(target)?, value),
        _ => return None,
    };
    (value.ty == Ty::Uint).then_some((id, value))
}

fn has_divisor_check(value: &Value) -> bool {
    let mut checked = false;
    analysis::visit(value, &mut |expr| {
        checked |= matches!(expr, Expr::Binary { check_divisor: true, .. });
    });
    checked
}

fn remove_identities(value: &mut Value) {
    analysis::children(value, remove_identities);
    if let Some(input) = bindings::identity_operand(&value.value) {
        *value = input.clone();
    }
}

fn ordered_replacement(prefix: &[Stmt], output: &Value) -> Option<(usize, Value)> {
    if output.ty != Ty::Uint || size(output) > 64 { return None; }
    let steps = prefix.iter().rev().map_while(scalar_step);
    if !steps.clone().any(|(_, value)| has_divisor_check(value)) { return None; }
    if !expressions::stackable(output) || !analysis::repeatable(output) { return None; }
    let mut result = output.clone();
    let mut start = prefix.len();
    let mut checked = false;
    for (id, value) in steps {
        if size(value) > 64 { break; }
        if mutation::scalar(value) {
            let uses = analysis::uses(&result, id);
            if uses == 0 || uses > 2 { break; }
            let mut input = value.clone();
            remove_identities(&mut input);
            let nodes = size(&input);
            if (uses > 1 && nodes > 3) || size(&result) + nodes * uses > 64 { break; }
            inline::substitute(&mut result, &[id], &[input]);
        } else {
            if !has_divisor_check(value) || !analysis::repeatable(value)
                || !substitute_first(&mut result, id, value) { break; }
            checked = true;
        }
        start -= 1;
    }
    checked.then_some((start, result))
}

pub(super) fn simplify_exit(body: &mut Block) {
    let Some((exit, prefix)) = body.split_last_mut() else { return };
    let out = match exit {
        Stmt::Halt(Some(value)) | Stmt::Revert(Some(value)) => value,
        Stmt::Return(values) if values.len() == 1 => &mut values[0],
        _ => return,
    };
    let plan = ordered_replacement(prefix, out);
    if let Some((start, result)) = plan.or_else(|| replacement(prefix, out)) {
        *out = result;
        let last = body.len()-1;
        body.drain(start..last);
    }
}
