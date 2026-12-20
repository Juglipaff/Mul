use super::*;
use Token::*;

impl Generator<'_> {
    pub(super) fn read_operand(&self, scope: &Scope, node: &Value) -> Result<Reg> {
        match node.value {
            Expr::Local(id) => Ok(scope.vars[&id]),
            _ => self.expr(scope, node),
        }
    }

    pub(super) fn args(&self, scope: &Scope, args: &[Value]) -> Result<Vec<Reg>> {
        args.iter().map(|arg| self.expr(scope,arg)).collect()
    }

    pub(super) fn expr(&self, scope: &Scope, node: &Value) -> Result<Reg> {
        at_expression(node, self.expr_inner(scope, node))
    }

    fn expr_inner(&self, scope: &Scope, node: &Value) -> Result<Reg> {
        let a = &self.a;
        let ty = &node.ty;
        if stackable(node) {
            self.stack(scope,node,32,0)?;
            return Ok(a.take());
        }
        if let Some(reg) = self.scalar_byte_prefix(scope, node)? { return Ok(reg); }
        let mark = a.checkpoint();
        let result = match &node.value {
            Expr::Constant(data) => if *ty == Ty::Bytes {
                a.seed_blob(data).unwrap_or_else(|| a.blob(data))
            } else { a.raw(data) },
            Expr::Local(id) => a.copy(*scope.vars.get(id).context("missing local")?),
            Expr::Array(items) if items.iter().all(stackable) => {
                let ptr = a.copy(HP);
                let n = u32::try_from(items.len())?;
                let size = n.checked_add(1).and_then(|n| n.checked_mul(32)).context("array too large")?;
                a.push_word(n);
                for (i,item) in items.iter().enumerate() {
                    self.stack(scope,item,32,32*(1+i as u32))?;
                }
                a.bump(size);
                ptr
            }
            Expr::Array(items) => a.sequence(&self.args(scope,items)?),
            Expr::Field { base, .. } if let Some(address) = self.record_address(scope, node, false)? => {
                let wire = analysis::root(base).is_some_and(|id| scope.record_views.contains_key(&id));
                if wire && *ty == Ty::Bytes { address } else { a.length(address) }
            }
            Expr::Field { base,.. } | Expr::Index { base,.. } => {
                let ptr = self.read_operand(scope,base)?;
                let i = self.index(scope,node,ptr)?;
                a.read(a.element(ptr,i),32)
            }
            Expr::Cast { value, .. } if values::width(ty) == Some(32)
                && let Expr::Call { target: Target::Builtin(crate::ir::Builtin::Keccak), args, .. } = &value.value =>
                self.hash_bytes(scope, &args[0])?,
            Expr::Cast { value,check_width } => {
                let from = &value.ty;
                let r = if from != ty && (*from == Ty::Bytes || *ty == Ty::Bytes) {
                    self.read_operand(scope, value)?
                } else {
                    self.expr(scope, value)?
                };
                if from == ty {
                    r
                } else if *ty==Ty::Bytes {
                    a.wrap(r,values::width(from).context("cast width")?)
                } else {
                    let raw = if *from==Ty::Bytes {
                        let n = values::width(ty).context("target width")?;
                        if *check_width {
                            a.load_word(r);
                            a.push_word(n);
                            a.op(EQ);
                            a.require_top();
                        }
                        a.read(a.add(r,32),n)
                    } else { r };
                    if *ty==Ty::Bool { a.zero(a.zero(raw)) } else { raw }
                }
            }
            Expr::Unary { op,operand } => {
                let x = self.expr(scope,operand)?;
                match op {
                    Minus => a.bin(a.num(0),SUB,x),
                    BitNot if *ty!=Ty::Bool => {
                        a.dup(x,32);
                        a.op(NOT);
                        a.take()
                    }
                    _ => a.zero(x),
                }
            }
            Expr::Binary { op,left,right,check_divisor } => {
                let x = self.expr(scope,left)?;
                if matches!(op,And|Or) {
                    let end = a.label();
                    a.branch(if *op==And { a.zero(x) } else { x },end);
                    a.set(x,self.expr(scope,right)?);
                    a.mark(end);
                    x
                } else {
                    let y = self.expr(scope,right)?;
                    let input = &left.ty;
                    if *check_divisor { a.require(a.zero(a.zero(y))); }
                    let opcode = opcode::binary(op,input)?;
                    let result = if opcode==EQ && values::width(input).is_none() {
                        a.bin(self.digest(x,input)?,EQ,self.digest(y,input)?)
                    } else if matches!(op,Shl|Shr) {
                        a.bin(x,opcode,a.bin(y,AND,a.num(255)))
                    } else {
                        a.bin(x,opcode,y)
                    };
                    if matches!(op,Le|Ge|NotEq) { a.zero(result) } else { result }
                }
            }
            Expr::Call { .. } => self.invoke(scope,node)?.into_iter().next().context("missing call result")?,
        };
        a.release(mark,&[result]);
        Ok(result)
    }
}

pub(super) fn stackable(node: &Value) -> bool {
    if values::width(&node.ty).is_none() { return false; }
    match &node.value {
        Expr::Constant(_) | Expr::Local(_) => true,
        Expr::Unary { operand,.. } => stackable(operand),
        Expr::Cast { value,check_width } => !check_width && stackable(value),
        Expr::Binary { left,right,.. } => stackable(left) && stackable(right),
        Expr::Call {target:Target::Builtin(crate::ir::Builtin::Len),args,..} =>
            matches!(args[0].value,Expr::Local(_)),
        Expr::Index {base,index,..} => values::width(&node.ty)==Some(32)
            && matches!(base.value,Expr::Local(_)) && stackable(index),
        Expr::Call { target: Target::Builtin(name),args,.. } =>
            opcode::builtin(*name).is_some() && args.iter().all(stackable),
        _ => false,
    }
}
