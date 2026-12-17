use super::*;
use crate::abi::Slot;
use crate::ir::{Builtin, Function, FunctionId};
use std::collections::HashSet;

type Initialized = HashSet<Local>;

#[derive(Default)]
struct Bindings {
    types: HashMap<Local, Option<Ty>>,
    initialized: Initialized,
    declared: Vec<Local>,
}

impl Bindings {
    fn bind(&mut self, id: Local, ty: Option<Ty>, ready: bool) -> Result<()> {
        ensure!(!self.types.contains_key(&id), "duplicate binding {id}");
        self.types.insert(id, ty);
        self.declared.push(id);
        if ready { self.initialized.insert(id); }
        Ok(())
    }

    fn access(&mut self, id: Local, ty: &Ty, write: bool) -> Result<()> {
        let slot = self.types.get_mut(&id).with_context(|| format!("local {id} out of scope"))?;
        ensure!(slot.get_or_insert_with(|| ty.clone()) == ty, "type mismatch for local {id}");
        if write {
            self.initialized.insert(id);
        } else {
            ensure!(self.initialized.contains(&id), "uninitialized local {id}");
        }
        Ok(())
    }
}

struct Validator<'a> {
    fields: &'a HashMap<Ty, Vec<Ty>>,
    functions: HashMap<FunctionId, &'a Function>,
    signatures: HashMap<(FunctionId, bool, usize), Ty>,
    current: Option<&'a Function>,
    locals: Bindings,
    loops: Vec<Option<Initialized>>,
}

pub(super) fn validate(program: &Program) -> Result<()> {
    let mut validator = Validator {
        fields: &program.fields, functions: HashMap::new(), signatures: HashMap::new(),
        current: None, locals: Bindings::default(), loops: Vec::new(),
    };
    for f in &program.functions {
        ensure!(validator.functions.insert(f.id, f).is_none(), "duplicate function {}", f.id);
    }
    validator.block(&program.body).context("entry")?;
    for f in &program.functions {
        validator.current = Some(f);
        validator.locals = Bindings::default();
        for &id in &f.params { validator.locals.bind(id, None, true)?; }
        let falls = validator.block(&f.body).with_context(|| format!("function {}", f.id))?;
        ensure!(!falls || f.results == 0, "missing return in function {}", f.id);
        for (i, id) in f.params.iter().enumerate() {
            if let Some(Some(ty)) = validator.locals.types.get(id).cloned() {
                validator.constrain(f.id, false, i, &ty)?;
            }
        }
    }
    Ok(())
}

fn results(ty: &Ty) -> &[Ty] {
    match ty {
        Ty::Void => &[],
        Ty::Tuple(items) => items,
        _ => std::slice::from_ref(ty),
    }
}

fn single(ty: &Ty) -> Result<()> {
    ensure!(!matches!(ty, Ty::Void | Ty::Tuple(_)), "expected single value, got type {ty:?}");
    Ok(())
}

fn arguments(args: &[Value], types: &[Ty]) -> Result<()> {
    ensure!(args.len() == types.len(), "argument arity: expected {}, got {}", types.len(), args.len());
    for (i, (arg, ty)) in args.iter().zip(types).enumerate() {
        ensure!(&arg.ty == ty, "argument {i} type mismatch: expected {ty:?}, got {:?}", arg.ty);
    }
    Ok(())
}

fn builtin(op: Builtin, args: &[Value], result: &Ty) -> Result<()> {
    use Builtin::*;
    if let Some((params, ty)) = crate::sema::builtin_signature(op) {
        arguments(args, &params)?;
        ensure!(result == &ty, "wrong result type for {op:?}");
        return Ok(());
    }
    let expected = match op { Slice => 3, Concat | Push => 2, _ => 1 };
    ensure!(args.len() == expected, "argument arity for {op:?}");
    let seq = &args[0].ty;
    let valid = match (op, seq) {
        (Len, Ty::Bytes | Ty::Array(..)) => *result == Ty::Uint,
        (Concat, Ty::Bytes | Ty::Array(_, None)) => args[1].ty == *seq && result == seq,
        (Slice, Ty::Bytes | Ty::Array(..)) => {
            let output = match seq {
                Ty::Array(elem, _) => Ty::Array(elem.clone(), None),
                _ => Ty::Bytes,
            };
            args[1].ty == Ty::Uint && args[2].ty == Ty::Uint && *result == output
        }
        (Push | Pop, Ty::Array(elem, None)) => analysis::root(&args[0]).is_some()
            && *result == Ty::Void && (op == Pop || args[1].ty == **elem),
        _ => false,
    };
    ensure!(valid, "invalid operand or result type for {op:?}");
    Ok(())
}

impl Validator<'_> {
    fn constrain(&mut self, id: FunctionId, output: bool, i: usize, ty: &Ty) -> Result<()> {
        let known = self.signatures.entry((id, output, i)).or_insert_with(|| ty.clone());
        ensure!(known == ty, "function {id} {} {i} type mismatch", if output {"result"} else {"argument"});
        Ok(())
    }

    fn compatible(&self, slot: &Slot, ty: &Ty) -> bool {
        match (slot, ty) {
            (Slot::Tuple(slots), Ty::Struct { .. }) => self.fields.get(ty).is_some_and(|fields|
                slots.len() == fields.len() && slots.iter().zip(fields).all(|(s,t)| self.compatible(s,t))),
            (Slot::Array(s, len), Ty::Array(elem, size)) => len == size && self.compatible(s, elem),
            (Slot::Uint(n) | Slot::Int(n), _) if !(8..=256).contains(n) || n%8 != 0 => false,
            (Slot::FixedBytes(n), _) if !(1..=32).contains(n) => false,
            _ => slot.suggested().as_ref() == Some(ty),
        }
    }

    fn call(&mut self, target: &Target, args: &[Value], checks: &Checks, ty: &Ty) -> Result<()> {
        for arg in args { self.operand(arg)?; }
        if let Checks::Encoding(bits) = checks {
            ensure!(matches!(target, Target::Encode { .. }) && bits.len() == args.len(),
                "invalid encoding proof arity");
        }
        match target {
            Target::Function(id) => {
                let f = self.functions.get(id).with_context(|| format!("unknown function {id}"))?;
                ensure!(args.len() == f.params.len(), "argument count for function {id}");
                ensure!(results(ty).len() == f.results, "result arity for function {id}");
                for (i, arg) in args.iter().enumerate() { self.constrain(*id, false, i, &arg.ty)?; }
                for (i, result) in results(ty).iter().enumerate() { self.constrain(*id, true, i, result)?; }
            }
            Target::Constructor => arguments(args, self.fields.get(ty).context("unknown record layout")?)?,
            Target::Builtin(op) => builtin(*op, args, ty)?,
            Target::Encode { slots, .. } => {
                ensure!(ty == &Ty::Bytes && slots.len() == args.len(), "ABI encode result or arity");
                for (slot, arg) in slots.iter().zip(args) {
                    ensure!(self.compatible(slot, &arg.ty), "ABI encode slot type mismatch");
                }
            }
            Target::Decode { slots, .. } => {
                arguments(args, &[Ty::Bytes])?;
                ensure!(slots.len() == results(ty).len(), "ABI decode result arity");
                for (slot, dest) in slots.iter().zip(results(ty)) {
                    ensure!(self.compatible(slot, dest), "ABI decode slot type mismatch");
                }
            }
        }
        Ok(())
    }

    fn operand(&mut self, v: &Value) -> Result<()> {
        single(&v.ty)?;
        self.value(v)
    }

    fn value(&mut self, v: &Value) -> Result<()> {
        use Token::*;
        let ty = &v.ty;
        match &v.value {
            Expr::Local(id) => self.locals.access(*id, ty, false)?,
            Expr::Constant(data) => {
                let valid = match ty {
                    Ty::Uint | Ty::Sint => data.len() == 32,
                    Ty::Bool => matches!(data.as_slice(), [0] | [1]),
                    Ty::Address => data.len() == 20,
                    Ty::Bytes => true,
                    _ => false,
                };
                ensure!(valid, "invalid {ty:?} constant of length {}", data.len());
            }
            Expr::Unary { op, operand } => {
                self.operand(operand)?;
                let valid = match op {
                    Minus => *ty == Ty::Sint,
                    Not => *ty == Ty::Bool,
                    BitNot => ty.numeric() || *ty == Ty::Bool,
                    _ => false,
                };
                ensure!(valid && *ty == operand.ty, "unary operator type mismatch");
            }
            Expr::Binary { op, left, right, .. } => {
                self.operand(left)?;
                self.operand(right)?;
                let t = &left.ty;
                let valid = match op {
                    EqEq | NotEq => *ty == Ty::Bool,
                    Lt | Le | Gt | Ge => *ty == Ty::Bool && (t.numeric() || *t == Ty::Address),
                    And | Or => *t == Ty::Bool && ty == t,
                    BitAnd | BitOr | BitXor => (t.numeric() || *t == Ty::Bool) && ty == t,
                    Plus | Minus | Star | Slash | Percent | Power | Shl | Shr => t.numeric() && ty == t,
                    _ => false,
                };
                ensure!(valid && *t == right.ty, "binary operator type mismatch");
            }
            Expr::Cast { value, .. } => {
                self.operand(value)?;
                ensure!(ty.scalar() && value.ty.scalar() && (*ty != Ty::Address ||
                    matches!(value.ty, Ty::Bytes | Ty::Address)), "invalid cast type");
            }
            Expr::Field { base, index } => {
                self.operand(base)?;
                let field = self.fields.get(&base.ty).and_then(|fields| fields.get(*index))
                    .context("field index outside record layout")?;
                ensure!(ty == field, "field type mismatch");
            }
            Expr::Index { base, index, .. } => {
                self.operand(base)?;
                self.operand(index)?;
                ensure!(matches!(&base.ty, Ty::Array(elem, _) if elem.as_ref() == ty)
                    && index.ty == Ty::Uint, "invalid array index or element type");
            }
            Expr::Array(items) => {
                let Ty::Array(elem, len) = ty else { bail!("array type expected"); };
                ensure!(len.is_none_or(|n| n == items.len()), "array length mismatch");
                for item in items {
                    self.operand(item)?;
                    ensure!(item.ty == **elem, "array element type mismatch");
                }
            }
            Expr::Call { target, args, checks } => self.call(target, args, checks, ty)?,
        }
        Ok(())
    }

    fn block(&mut self, body: &[Stmt]) -> Result<bool> {
        let mark = self.locals.declared.len();
        let mut falls = true;
        for (index, stmt) in body.iter().enumerate() {
            falls &= self.statement(stmt).with_context(|| format!("statement {index}"))?;
        }
        for id in self.locals.declared.drain(mark..) {
            self.locals.types.remove(&id);
            self.locals.initialized.remove(&id);
        }
        Ok(falls)
    }

    fn statement(&mut self, stmt: &Stmt) -> Result<bool> {
        match stmt {
            Stmt::Reserve(id) => self.locals.bind(*id, None, false)?,
            Stmt::Decl { binding, value } => {
                self.operand(value)?;
                self.locals.bind(*binding, Some(value.ty.clone()), true)?;
            }
            Stmt::TupleDecl { bindings, value } => {
                self.value(value)?;
                let Ty::Tuple(types) = &value.ty else { bail!("expected tuple binding"); };
                ensure!(types.len() == bindings.len(), "tuple binding arity mismatch");
                for (&id, ty) in bindings.iter().zip(types) {
                    self.locals.bind(id, Some(ty.clone()), true)?;
                }
            }
            Stmt::Assign { target, value } => {
                self.operand(value)?;
                ensure!(target.ty == value.ty, "assignment type mismatch");
                ensure!(analysis::root(target).is_some(), "invalid assignment target");
                if let Expr::Local(id) = target.value {
                    self.locals.access(id, &target.ty, true)?;
                } else {
                    self.operand(target)?;
                }
            }
            Stmt::Expr(v) => self.value(v)?,
            Stmt::Block(body) => return self.block(body),
            Stmt::If { condition, then_body, else_branch } => {
                self.operand(condition)?;
                ensure!(condition.ty == Ty::Bool, "condition must be boolean");
                let initial = self.locals.initialized.clone();
                let yes = self.block(then_body)?;
                let assigned = std::mem::replace(&mut self.locals.initialized, initial);
                let no = match else_branch {
                    Some(other) => self.block(std::slice::from_ref(other.as_ref()))?,
                    None => true,
                };
                if yes && no { self.locals.initialized.retain(|id| assigned.contains(id)); }
                else if yes { self.locals.initialized = assigned; }
                return Ok(yes || no);
            }
            Stmt::While(body) => {
                self.loops.push(None);
                let initial = self.locals.initialized.clone();
                self.block(body)?;
                let exits = self.loops.pop().flatten();
                let falls = exits.is_some();
                self.locals.initialized = exits.unwrap_or(initial);
                self.locals.initialized.retain(|id| self.locals.types.contains_key(id));
                return Ok(falls);
            }
            Stmt::Break => {
                let exits = self.loops.last_mut().context("break outside loop")?;
                match exits {
                    Some(set) => set.retain(|id| self.locals.initialized.contains(id)),
                    None => *exits = Some(self.locals.initialized.clone()),
                }
                return Ok(false);
            }
            Stmt::Continue => {
                ensure!(!self.loops.is_empty(), "continue outside loop");
                return Ok(false);
            }
            Stmt::Return(values) => {
                let f = self.current.context("return outside function")?;
                ensure!(values.len() == f.results, "return arity for function {}", f.id);
                for (i, v) in values.iter().enumerate() {
                    self.operand(v)?;
                    self.constrain(f.id, true, i, &v.ty)?;
                }
                return Ok(false);
            }
            Stmt::Halt(v) | Stmt::Revert(v) => {
                if let Some(v) = v { self.operand(v)?; }
                return Ok(false);
            }
        }
        Ok(true)
    }
}
