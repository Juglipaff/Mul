use super::*;
use crate::ir::Builtin;

#[derive(Default)]
struct Bindings {
    aliases: HashMap<Local, Value>,
    lengths: HashMap<Local, u32>,
}

pub(super) fn identity_operand(expr: &Expr) -> Option<&Value> {
    let Expr::Binary { op, left, right, check_divisor: false } = expr else { return None };
    let neutral = match op {
        Token::Plus | Token::Minus => 0,
        Token::Star => 1,
        _ => return None,
    };
    if analysis::unsigned_constant(right, neutral) && left.ty == Ty::Uint {
        return Some(left);
    }
    if *op != Token::Minus && analysis::unsigned_constant(left, neutral) && right.ty == Ty::Uint {
        return Some(right);
    }
    None
}

impl Bindings {
    fn length(&self, value: &Value) -> Option<u32> {
        match &value.value {
            Expr::Array(items) => u32::try_from(items.len()).ok(),
            Expr::Local(id) => self.lengths.get(id).copied(),
            _ => None,
        }
    }

    fn resolve(&self, value: &mut Value) -> bool {
        if let Expr::Local(id) = &value.value {
            let Some(source) = self.aliases.get(id) else { return false };
            *value = source.clone();
            return true;
        }
        if let Expr::Call { target: Target::Builtin(Builtin::Len), args, .. } = &value.value
            && let Some(id) = analysis::local(&args[0])
            && let Some(n) = self.lengths.get(&id)
        {
            let mut bytes = vec![0; 32];
            bytes[28..].copy_from_slice(&n.to_be_bytes());
            value.value = Expr::Constant(bytes);
            return true;
        }
        let mut changed = false;
        analysis::children(value, |child| changed |= self.resolve(child));
        if let Some(input) = identity_operand(&value.value) {
            *value = input.clone();
            return true;
        }
        if changed && matches!(value.value, Expr::Binary { .. })
            && let Some(simpler) = dce::affine::compact(value)
        {
            *value = simpler;
        }
        changed
    }

    fn rewrite(&mut self, body: &mut Block, writes: &analysis::Live) -> bool {
        let mut changed = false;
        body.retain_mut(|stmt| {
            if !matches!(stmt, Stmt::Decl { .. } | Stmt::TupleDecl { .. }) {
                self.lengths.clear();
            }
            analysis::values_mut(stmt, &mut |value| changed |= self.resolve(value));
            let Stmt::Decl { binding, value } = stmt else { return true };
            if let Some(n) = self.length(value) {
                self.lengths.insert(*binding, n);
            }
            if writes.contains(binding) || values::width(&value.ty).is_none() {
                return true;
            }
            let copy = match &value.value {
                Expr::Local(other) => !writes.contains(other),
                Expr::Call { .. } => analysis::stable(value),
                _ => false,
            };
            if copy {
                self.aliases.insert(*binding, value.clone());
                changed = true;
            }
            !copy
        });
        changed
    }
}

pub(super) fn resolved(program: &Program) -> Option<Program> {
    let has_bindings = program.body.iter().any(|stmt| matches!(stmt, Stmt::Decl { value, .. }
        if matches!(value.value, Expr::Array(_))
            || (analysis::stable(value) && !matches!(value.value, Expr::Constant(_)))));
    if !has_bindings && !analysis::any_value(&program.body, &|value, _| {
        let mut found = false;
        analysis::visit(value, &mut |expr| found |= identity_operand(expr).is_some());
        found
    }) {
        return None;
    }
    let writes = analysis::writes(&program.body);
    let mut view = program.clone();
    Bindings::default().rewrite(&mut view.body, &writes).then_some(view)
}
