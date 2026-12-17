use super::*;
use Token::*;

impl Generator<'_> {
    pub(super) fn args(&self, scope: &Scope, args: &[Value]) -> Result<Vec<Reg>> {
        args.iter().map(|arg| self.expr(scope,arg)).collect()
    }

    pub(super) fn expr(&self, scope: &Scope, node: &Value) -> Result<Reg> {
        let a = &self.a;
        let ty = &node.ty;
        if stackable(node) {
            self.stack(scope,node,32,0)?;
            return Ok(a.take());
        }
        let mark = a.checkpoint();
        let result = match &node.value {
            Expr::Constant(data) => if *ty==Ty::Bytes { a.blob(data) } else { a.raw(data) },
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
            Expr::Field { base,.. } | Expr::Index { base,.. } => {
                let ptr = self.expr(scope,base)?;
                let i = self.index(scope,node,ptr)?;
                a.read(a.element(ptr,i),32)
            }
            Expr::Cast { value,check_width } => {
                let r = self.expr(scope,value)?;
                let from = &value.ty;
                if from == ty {
                    r
                } else if *ty==Ty::Bytes {
                    a.wrap(r,values::width(from).context("cast width")?)
                } else {
                    let raw = if *from==Ty::Bytes {
                        let n = values::width(ty).context("target width")?;
                        if *check_width { a.require(a.bin(a.length(r),EQ,a.num(n))); }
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
                        a.op(0x2d);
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
                    let opcode = binary_opcode(op,input)?;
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

fn binary_opcode(op: &Token, input: &Ty) -> Result<u8> {
    let signed = *input == Ty::Sint;
    Ok(match op {
        Plus => ADD, Minus => SUB, Star => MUL, Power => 0x25,
        Slash => 0x21 + signed as u8, Percent => 0x23 + signed as u8,
        EqEq | NotEq => EQ,
        Gt | Le => 0x29 + signed as u8,
        Lt | Ge => LT + signed as u8,
        BitAnd => AND, BitOr => 0x2f, BitXor => 0x30,
        Shl => SHL, Shr if signed => SAR, Shr => SHR,
        _ => bail!("unsupported operator {op:?}"),
    })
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
            calls::builtin_opcode(*name).is_some() && args.iter().all(stackable),
        _ => false,
    }
}

impl Generator<'_> {
    pub(super) fn stack(&self, scope: &Scope, node: &Value, width: u32, depth: u32) -> Result<()> {
        let a = &self.a;
        let native = values::width(&node.ty).context("expected scalar")?;
        if let Expr::Local(id) = &node.value {
            a.dup(*scope.vars.get(id).context("missing local")?,width);
            return Ok(());
        }
        let padding = width.checked_sub(native).context("narrow scalar result")?;
        if padding != 0 { a.push(&[0;32][..padding as usize]); }
        let depth = depth + padding;
        match &node.value {
            Expr::Constant(data) => a.push(data),
            Expr::Call {target:Target::Builtin(crate::ir::Builtin::Len),args,..} => {
                let Expr::Local(id) = args[0].value else { unreachable!() };
                a.load_word(scope.vars[&id]);
            }
            Expr::Index {base,index,check_bounds} => {
                let Expr::Local(id) = base.value else { unreachable!() };
                let ptr = scope.vars[&id];
                self.stack(scope,index,32,depth)?;
                if *check_bounds {
                    a.pair(SCRATCH,32,9);
                    a.dup(SCRATCH,32);
                    a.load_word(ptr);
                    a.op(LT);
                    a.require_top();
                    a.pair(SCRATCH,32,9);
                }
                a.word_address(ptr);
                if depth==0 {
                    a.store(SCRATCH);
                    a.load_word(SCRATCH);
                } else {
                    a.pair(SCRATCH,32,9);
                    a.push_word(0);
                    a.op(AND);
                    a.load_word(SCRATCH);
                    a.op(0x2f);
                }
            }
            Expr::Call { target: Target::Builtin(name),args,.. } => {
                for arg in args {
                    self.stack(scope,arg,values::width(&arg.ty).context("builtin input")?,depth)?;
                }
                a.op(calls::builtin_opcode(*name).context("expected scalar builtin")?);
            }
            Expr::Cast { value,.. } if node.ty == Ty::Bool && value.ty != Ty::Bool => {
                a.push(&[0;32]);
                self.stack(scope,value,32,depth+32)?;
                a.op(LT);
            }
            Expr::Cast { value,.. } => self.stack(scope,value,native,depth)?,
            Expr::Unary { op,operand } => {
                if *op == Minus {
                    a.push(&[0;32]);
                    self.stack(scope,operand,32,depth+32)?;
                    a.op(SUB);
                } else {
                    self.stack(scope,operand,32,depth)?;
                    if node.ty == Ty::Bool {
                        a.push(&[0;32]);
                        a.op(EQ);
                    } else {
                        a.op(0x2d);
                    }
                }
            }
            Expr::Binary { op: op @ (And | Or),left,right,.. } => {
                let yes = a.label();
                let end = a.label();
                self.stack(scope,left,1,depth)?;
                a.branch_top(yes);
                if *op == Or { self.stack(scope,right,1,depth)?; } else { a.push(&[0]); }
                a.jump(end);
                a.mark(yes);
                if *op == And { self.stack(scope,right,1,depth)?; } else { a.push(&[1]); }
                a.mark(end);
            }
            Expr::Binary { op,left,right,check_divisor } => {
                let invert = matches!(op,Le|Ge|NotEq);
                let boolean_bits = node.ty == Ty::Bool && matches!(op,BitAnd|BitOr|BitXor);
                let prefix = if invert { 31 } else if boolean_bits { 32 } else { 0 };
                if prefix != 0 { a.push(&[0;32][..prefix]); }
                let base = depth + prefix as u32;
                self.stack(scope,left,32,base)?;
                self.stack(scope,right,32,base+32)?;
                if *check_divisor { self.guard_divisor(base+32); }
                if matches!(op,Shl|Shr) {
                    let mut mask = [0;32];
                    mask[31] = 255;
                    a.push(&mask);
                    a.op(AND);
                }
                a.op(binary_opcode(op,&left.ty)?);
                if invert {
                    a.push(&[0;32]);
                    a.op(EQ);
                } else if boolean_bits {
                    a.op(LT);
                }
            }
            _ => bail!("expected stack expression"),
        }
        Ok(())
    }

    fn guard_divisor(&self, offset: u32) {
        let a = &self.a;
        let framed = a.top() != 0;
        if framed { a.pair(SCRATCH,32,9); }
        a.push(&[0;32]);
        a.dup(if framed { SCRATCH } else { offset },32);
        a.op(LT);
        let valid = a.label();
        a.branch_top(valid);
        a.pair(0,0,3);
        a.mark(valid);
        if framed { a.pair(SCRATCH,32,9); }
    }
}
