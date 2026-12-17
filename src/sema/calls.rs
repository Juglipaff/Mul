use super::*;
use sha3::{Digest, Keccak256};

use ir::{Builtin, Builtin::*, Target};

fn lookup(name: &str) -> Option<Builtin> {
    Some(match name {
        "len" => Len,
        "concat" => Concat,
        "slice" => Slice,
        "push" => Push,
        "pop" => Pop,
        "keccak" => Keccak,
        "call" => Call,
        "create" => Create,
        "create2" => Create2,
        "blockhash" => BlockHash,
        "coinbase" => Coinbase,
        "basefee" => BaseFee,
        "prevrandao" => PrevRandao,
        "chainid" => ChainId,
        "gaslimit" => GasLimit,
        "number" => Number,
        "timestamp" => Timestamp,
        "gas" => Gas,
        "self" => SelfAddress,
        "caller" => Caller,
        "callvalue" => CallValue,
        "gasprice" => GasPrice,
        "origin" => Origin,
        "balance" => Balance,
        "extcodesize" => ExtCodeSize,
        "extcodecopy" => ExtCodeCopy,
        "extcodehash" => ExtCodeHash,
        _ => return None,
    })
}

pub(super) fn builtin(name: &str) -> bool {
    lookup(name).is_some()
}

pub(crate) fn signature(name: Builtin) -> Option<(Vec<Ty>, Ty)> {
    use Ty::*;
    Some(match name {
        SelfAddress | Caller | Origin | Coinbase => (vec![], Address),
        CallValue | GasPrice | ChainId | Number | Timestamp | BaseFee
        | PrevRandao | GasLimit | Gas => (vec![], Uint),
        Balance | ExtCodeSize => (vec![Address], Uint),
        ExtCodeHash => (vec![Address], Bytes),
        ExtCodeCopy => (vec![Address, Uint, Uint], Bytes),
        BlockHash => (vec![Uint], Bytes),
        Call => (vec![Address, Uint, Bytes], Tuple(vec![Bool, Bytes])),
        Create => (vec![Uint, Bytes], Tuple(vec![Bool, Address])),
        Create2 => (vec![Bytes, Uint, Bytes], Tuple(vec![Bool, Address])),
        Keccak => (vec![Bytes], Bytes),
        Len | Concat | Slice | Push | Pop => return None,
    })
}

impl Checker<'_> {
    pub(super) fn arity(&self, actual: usize, expected: usize, span: &Span) -> Result<()> {
        if actual != expected {
            return Err(self.error(ArityMismatch, span, format!("expected {expected}, got {actual}")));
        }
        Ok(())
    }

    pub(super) fn arguments(&mut self, args: &[Value], types: &[Ty], span: &Span) -> Result<()> {
        self.arity(args.len(), types.len(), span)?;
        for (arg, ty) in args.iter().zip(types) {
            self.check(arg, ty)?;
        }
        Ok(())
    }

    fn check_candidate<'a>(&mut self, args: &[Value], params: &'a [Ty], active: &mut [Option<&'a Ty>]) -> Result<()> {
        for ((arg, ty), current) in args.iter().zip(params).zip(active) {
            if *current == Some(ty) {
                continue;
            }
            *current = None;
            self.check(arg, ty)?;
            *current = Some(ty);
        }
        Ok(())
    }

    pub(super) fn call(&mut self, callee: &Value, args: &[Value], hint: Option<&Ty>, span: &Span) -> Result<Fact> {
        if matches!(self.targets.get(span), Some(Target::Function(_)))
            && let Some(resolved) = self.analysis.facts.get(span)
        {
            return Ok(resolved.clone());
        }
        let (file, name) = match &callee.value {
            Expr::Ident(name) => {
                if let Some(op) = lookup(name) {
                    self.targets.insert(span.clone(), Target::Builtin(op));
                    let Some((params, result)) = signature(op) else {
                        return self.sequence(name, args, span);
                    };
                    self.arguments(args, &params, span)?;
                    if op == Keccak
                        && let Some(data) = self.analysis.constant_bytes(args[0].span.clone())
                    {
                        return Ok(Fact::known(Ty::Bytes, Keccak256::digest(data).to_vec()));
                    }
                    return Ok(Fact::runtime(result));
                }
                if self.variable(name).is_some() {
                    return Err(self.error(NotCallable, &callee.span, name));
                }
                (self.file.to_owned(), name)
            }
            Expr::Field { base, name } => {
                if matches!(base.value, Expr::Signature { .. }) {
                    return self.abi_method(base, name, Some(args), hint, span);
                }
                let Expr::Ident(ns) = &base.value else {
                    return Err(self.error(NotCallable, &callee.span, name));
                };
                if self.variable(ns).is_some() {
                    return Err(self.error(NotCallable, &callee.span, name));
                }
                (self.namespace(ns, &base.span)?.to_owned(), name)
            }
            _ => return Err(self.error(NotCallable, &callee.span, "expected function or constructor")),
        };
        let module = self.world.modules.get(&file)
            .ok_or_else(|| self.error(NotCallable, span, "ABI item requires a method"))?;
        if let Some(exported) = module.structs.get(name) {
            if !exported && file != self.file {
                return Err(self.error(PrivateItem, span, name));
            }
            let ty = Ty::Struct { module: file, name: name.clone() };
            let fields: Vec<_> = self.world.fields[&ty].iter().map(|(_, t)| t.clone()).collect();
            self.arguments(args, &fields, span)?;
            self.targets.insert(span.clone(), Target::Constructor);
            return Ok(Fact::runtime(ty));
        }
        let functions = module.functions.get(name)
            .ok_or_else(|| self.error(UnknownName, &callee.span, name))?;
        let candidates: Vec<_> = functions.iter().filter(|f| file == self.file || f.exported).cloned().collect();
        if candidates.is_empty() {
            return Err(self.error(PrivateItem, &callee.span, name));
        }
        let selected = if candidates.len() == 1 {
            self.arguments(args, &candidates[0].params, span)?;
            &candidates[0]
        } else {
            let mut active = vec![None; args.len()];
            let mut found = None;
            for f in &candidates {
                if f.params.len() != args.len() {
                    continue;
                }
                match self.check_candidate(args, &f.params, &mut active) {
                    Ok(()) if found.is_some() => return Err(self.error(AmbiguousOverload, span, name)),
                    Ok(()) => found = Some(f),
                    Err(e) if matches!(e.kind, TypeMismatch | LiteralOutOfRange | ArityMismatch) => (),
                    Err(e) => return Err(e),
                }
            }
            let winner = found.ok_or_else(|| self.error(NoMatchingOverload, span, name))?;
            self.check_candidate(args, &winner.params, &mut active)?;
            winner
        };
        self.targets.insert(span.clone(), Target::Function(selected.id));
        Ok(Fact::runtime(selected.result.clone()))
    }

    fn sequence(&mut self, name: &str, args: &[Value], span: &Span) -> Result<Fact> {
        let count = match name {
            "slice" => 3,
            "concat" | "push" => 2,
            _ => 1,
        };
        self.arity(args.len(), count, span)?;
        let seq = self.single(&args[0], None)?;
        let bad = || format!("invalid {name} operand {:?}", seq.ty);
        match (name, &seq.ty) {
            ("len", Ty::Bytes | Ty::Array(..)) => {
                let length = match (&args[0].value, &seq.ty) {
                    (Expr::Array(items), _) if items.iter().all(|item|
                        self.analysis.constant_bytes(item.span.clone()).is_some()
                    ) => Some(items.len()),
                    (Expr::EmptyArray(_), _) => Some(0),
                    (Expr::Ident(_), Ty::Array(_, size)) => *size,
                    _ => seq.constant.as_ref().map(Vec::len),
                };
                Ok(Fact { ty: Ty::Uint, constant: length.map(constants::word) })
            }
            ("concat", Ty::Bytes | Ty::Array(_, None)) => {
                let right = self.check(&args[1], &seq.ty)?;
                let constant = seq.constant.zip(right.constant).map(|(mut a,b)| {
                    a.extend(b);
                    a
                });
                Ok(Fact { ty: seq.ty, constant })
            }
            ("slice", Ty::Bytes | Ty::Array(..)) => {
                self.check(&args[1], &Ty::Uint)?;
                self.check(&args[2], &Ty::Uint)?;
                Ok(Fact::runtime(match seq.ty {
                    Ty::Array(element, _) => Ty::Array(element, None),
                    _ => Ty::Bytes,
                }))
            }
            ("push" | "pop", Ty::Array(element, None)) => {
                let mut root = &args[0];
                while let Expr::Field { base, .. } | Expr::Index { base, .. } = &root.value {
                    root = base;
                }
                if !matches!(&root.value, Expr::Ident(id) if self.variable(id).is_some()) {
                    return Err(self.error(TypeMismatch, span, "expected writable array"));
                }
                if name == "push" {
                    self.check(&args[1], element)?;
                }
                Ok(Fact::runtime(Ty::Void))
            }
            _ => Err(self.error(TypeMismatch, span, bad())),
        }
    }
}
