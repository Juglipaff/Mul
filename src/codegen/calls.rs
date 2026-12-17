use super::*;

impl Generator<'_> {
    pub(super) fn invoke(&self, scope: &Scope, node: &Value) -> Result<Vec<Reg>> {
        use crate::ir::Builtin::*;
        let a = &self.a;
        let Expr::Call { target,args,checks } = &node.value else { bail!("expected call") };
        let ty = &node.ty;
        let required = !matches!(checks,Checks::Proven);
        if let Target::Builtin(op @ (Push | Pop)) = target {
            let place = self.place(scope,&args[0])?;
            let ptr = place.get(a);
            let value = if *op==Push {
                let item = self.expr(scope,&args[1])?;
                a.concat(ptr,a.sequence(&[item]),true)
            } else {
                let len = a.length(ptr);
                if required { a.require(a.bin(a.num(0),LT,len)); }
                a.slice(ptr,a.num(0),a.bin(len,SUB,a.num(1)),true,false)
            };
            self.replace(place,value);
            return Ok(vec![]);
        }
        if matches!(target,Target::Builtin(Call)) {
            return self.external(scope,args);
        }
        if let Target::Decode {slots,selector} = target {
            let input = match args[0].value {
                Expr::Local(id) => scope.vars[&id],
                _ => self.expr(scope,&args[0])?,
            };
            return self.decode(slots,*selector,input);
        }
        if matches!(target,Target::Builtin(Slice)) && *ty==Ty::Bytes
            && let Expr::Constant(data)=&args[0].value
            && matches!(&args[1].value,Expr::Constant(n) if n.iter().all(|&b|b==0))
        {
            let len=self.expr(scope,&args[2])?;
            if required {
                a.dup(len,32);
                a.push_word(u32::try_from(data.len())?.checked_add(1).context("slice too large")?);
                a.op(LT);
                a.require_top();
            }
            let ptr=a.copy(HP);
            a.dup(len,32);
            a.push(data);
            a.bump(u32::try_from(data.len())?.checked_add(32).context("slice too large")?);
            return Ok(vec![ptr]);
        }
        if let Some(plan)=abi_fold::layout(node) {
            let ptr=a.copy(HP);
            let len=plan.len()?;
            a.push_word(len);
            plan.emit(self,scope,32)?;
            a.bump(len.checked_add(32).context("ABI result too large")?);
            return Ok(vec![ptr]);
        }
        if let Target::Function(id) = target {
            return self.function(scope,*id,args,ty);
        }
        let regs = self.args(scope,args)?;
        let name = match target {
            Target::Function(_) => unreachable!(),
            Target::Constructor => return Ok(vec![a.sequence(&regs)]),
            Target::Encode { slots,selector } => {
                let proven = match checks {
                    Checks::Encoding(flags) => flags.as_slice(),
                    _ => &[],
                };
                return self.encode(slots,*selector,&regs,proven);
            }
            Target::Decode { .. } => unreachable!(),
            Target::Builtin(op) => *op,
        };
        let result = match name {
            Len => a.length(regs[0]),
            Concat => a.concat(regs[0],regs[1],*ty!=Ty::Bytes),
            Slice => a.slice(regs[0],regs[1],regs[2],*ty!=Ty::Bytes,required),
            Keccak => a.wrap(a.result(|| a.hash(a.add(regs[0],32),a.length(regs[0]))),32),
            Create | Create2 => return Ok(self.deploy(&regs,required)),
            ExtCodeCopy => {
                let max = a.num(u32::MAX);
                let in_range = a.label();
                a.branch(a.le(regs[1],max),in_range);
                a.set(regs[1],max);
                a.mark(in_range);
                a.require(a.le(regs[2],max));
                let ptr = a.copy(HP);
                a.append(regs[2],32);
                a.dup(regs[0],20);
                a.dup(regs[1],4);
                a.dup(regs[2],4);
                a.op(0x1b);
                a.advance(regs[2]);
                ptr
            }
            _ => {
                let op = builtin_opcode(name).context("unexpected builtin")?;
                if *ty==Ty::Address {
                    a.push(&[0;12]);
                }
                if let Some(&arg) = regs.first() {
                    a.dup(arg,if name==BlockHash {32} else {20});
                }
                a.op(op);
                let r = a.take();
                if *ty==Ty::Bytes { a.wrap(r,32) } else { r }
            }
        };
        Ok(vec![result])
    }

    fn deploy(&self, args: &[Reg], check_salt: bool) -> Vec<Reg> {
        let a = &self.a;
        let (data,value) = (args[args.len()-1],args[args.len()-2]);
        let salt = if args.len()==3 {
            if check_salt { a.require(a.bin(a.length(args[0]),EQ,a.num(32))); }
            Some(a.read(a.add(args[0],32),32))
        } else { None };
        let ptr = a.add(data,32);
        let len = a.length(data);
        a.dup(ptr,4);
        a.dup(len,4);
        a.op(8);
        a.dup(value,32);
        if let Some(salt) = salt {
            a.dup(salt,32);
        }
        a.dup(len,4);
        a.op(if salt.is_some() { 7 } else { 6 });
        a.pair(SCRATCH,21,9);
        a.pop_top(21);
        a.push(&[0;12]);
        a.pair(SCRATCH,20,8);
        let addr = a.take();
        a.push(&[0;31]);
        a.pair(SCRATCH+20,1,8);
        vec![a.take(),addr]
    }
}

pub(super) fn builtin_opcode(name: crate::ir::Builtin) -> Option<u8> {
    use crate::ir::Builtin::*;
    Some(match name {
        BlockHash => 11, Coinbase => 12, BaseFee => 13, PrevRandao => 14,
        ChainId => 15, GasLimit => 16, Number => 17, Timestamp => 18,
        Gas => 19, SelfAddress => 20, Caller => 21, CallValue => 22,
        GasPrice => 23, Origin => 24, Balance => 25, ExtCodeSize => 26,
        ExtCodeHash => 28,
        _ => return None,
    })
}
