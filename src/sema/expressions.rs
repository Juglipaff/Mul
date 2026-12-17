use super::*;
use Token::*;

impl Ty {
    pub(crate) fn numeric(&self) -> bool {
        matches!(self, Self::Uint | Self::Sint)
    }

    pub(crate) fn scalar(&self) -> bool {
        self.numeric() || matches!(self, Self::Bool | Self::Address | Self::Bytes)
    }
}

impl Checker<'_> {
    pub(super) fn variable(&self, name: &str) -> Option<&(ir::Local, Ty)> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    pub(super) fn check(&mut self, value: &Value, ty: &Ty) -> Result<Fact> {
        let fact = self.infer(value, Some(ty))?;
        if fact.ty != *ty {
            let kind = if matches!(fact.ty, Ty::Tuple(_)) || matches!(ty, Ty::Tuple(_)) {
                let arity = |t: &Ty| match t {
                    Ty::Tuple(xs) => Some(xs.len()),
                    _ => None,
                };
                if arity(&fact.ty) != arity(ty) { ArityMismatch } else { TypeMismatch }
            } else {
                TypeMismatch
            };
            return Err(self.error(kind, &value.span, format!("expected {ty:?}, got {:?}", fact.ty)));
        }
        Ok(fact)
    }

    pub(super) fn single(&mut self, value: &Value, hint: Option<&Ty>) -> Result<Fact> {
        let fact = self.infer(value, hint)?;
        match fact.ty {
            Ty::Tuple(_) => Err(self.error(ArityMismatch, &value.span, "expected one value")),
            Ty::Void => Err(self.error(TypeMismatch, &value.span, "void expression")),
            _ => Ok(fact),
        }
    }

    pub(super) fn infer(&mut self, node: &Value, hint: Option<&Ty>) -> Result<Fact> {
        let span = &node.span;
        let fact = match &node.value {
            Expr::Ident(name) => {
                if self.module().imports.contains_key(name) {
                    return Err(self.error(TypeMismatch, span, "namespace is not a value"));
                }
                let (id, ty) = self.variable(name).cloned().ok_or_else(|| self.error(UnknownName, span, name))?;
                self.locals.insert(span.clone(), id);
                Fact::runtime(ty)
            }
            Expr::Literal(UintLit(text)) => {
                let ty = if hint == Some(&Ty::Sint) { Ty::Sint } else { Ty::Uint };
                constants::literal(text, ty, false)
                    .ok_or_else(|| self.error(LiteralOutOfRange, span, text))?
            }
            Expr::Literal(True | False) => {
                Fact::known(Ty::Bool, vec![matches!(node.value, Expr::Literal(True)) as u8])
            }
            Expr::Literal(HexLit(data)) => {
                let ty = if data.len() == 20 && hint != Some(&Ty::Bytes) { Ty::Address } else { Ty::Bytes };
                Fact::known(ty, data.clone())
            }
            Expr::Literal(TextLit(text)) => Fact::known(Ty::Bytes, text.as_bytes().to_vec()),
            Expr::Literal(_) => return Err(self.error(TypeMismatch, span, "invalid literal")),
            Expr::Unary { op: Minus, operand } if matches!(operand.value, Expr::Literal(UintLit(_))) => {
                let Expr::Literal(UintLit(text)) = &operand.value else { unreachable!() };
                constants::literal(text, Ty::Sint, true)
                    .ok_or_else(|| self.error(LiteralOutOfRange, span, text))?
            }
            Expr::Unary { op, operand } => {
                let input = self.single(operand, hint)?;
                let allowed = match op {
                    Minus => input.ty == Ty::Sint,
                    Not => input.ty == Ty::Bool,
                    BitNot => input.ty.numeric() || input.ty == Ty::Bool,
                    _ => false,
                };
                if !allowed {
                    return Err(self.error(TypeMismatch, span, format!("{op:?} on {:?}", input.ty)));
                }
                Fact { constant: constants::unary(op, &input), ty: input.ty }
            }
            Expr::Binary { op, left, right } => {
                let operand_hint = match op {
                    EqEq | NotEq | Lt | Le | Gt | Ge => None,
                    _ => hint,
                };
                let mut lhs = self.single(left, operand_hint)?;
                let contextual = matches!(left.value, Expr::Literal(UintLit(_)))
                    || matches!(&left.value, Expr::Literal(HexLit(data)) if data.len() == 20);
                let rhs = self.single(right, if contextual { operand_hint } else { Some(&lhs.ty) })?;
                if contextual && lhs.ty != rhs.ty {
                    lhs = self.single(left, Some(&rhs.ty))?;
                }
                let ty = &lhs.ty;
                let result = match op {
                    EqEq | NotEq => Some(Ty::Bool),
                    Lt | Le | Gt | Ge if ty.numeric() || *ty == Ty::Address => Some(Ty::Bool),
                    And | Or if *ty == Ty::Bool => Some(Ty::Bool),
                    BitAnd | BitOr | BitXor if ty.numeric() || *ty == Ty::Bool => Some(ty.clone()),
                    Plus | Minus | Star | Slash | Percent | Power | Shl | Shr if ty.numeric() => Some(ty.clone()),
                    _ => None,
                };
                let ty = result.filter(|_| lhs.ty == rhs.ty).ok_or_else(|| {
                    self.error(TypeMismatch, span, format!("{:?} {op:?} {:?}", lhs.ty, rhs.ty))
                })?;
                Fact { ty, constant: constants::binary(op, &lhs, &rhs) }
            }
            Expr::Cast { ty, value } => {
                let target = self.resolve(ty)?;
                let input = self.single(value, None)?;
                if !input.ty.scalar() || !target.scalar()
                    || target == Ty::Address && !matches!(input.ty, Ty::Bytes | Ty::Address)
                {
                    return Err(self.error(InvalidCast, span, format!("{:?} to {target:?}", input.ty)));
                }
                Fact { constant: constants::cast(&input, &target), ty: target }
            }
            Expr::Array(values) => {
                let (element, size) = match hint {
                    Some(Ty::Array(element, size)) => (element.as_ref().clone(), *size),
                    _ => (self.single(&values[0], None)?.ty, None),
                };
                if size.is_some_and(|n| n != values.len()) {
                    return Err(self.error(TypeMismatch, span, "array length mismatch"));
                }
                for value in values {
                    self.check(value, &element)?;
                }
                Fact::runtime(Ty::Array(Box::new(element), size))
            }
            Expr::EmptyArray(ty) => Fact::runtime(self.resolve(ty)?),
            Expr::Index { base, index } => {
                let Ty::Array(element, _) = self.single(base, None)?.ty else {
                    return Err(self.error(TypeMismatch, &base.span, "expected array"));
                };
                self.check(index, &Ty::Uint)?;
                Fact::runtime(*element)
            }
            Expr::Field { base, name } => {
                if matches!(base.value, Expr::Signature { .. }) {
                    self.abi_method(base, name, None, hint, span)?
                } else {
                    if let Expr::Ident(ns) = &base.value && self.module().imports.contains_key(ns) {
                        return Err(self.error(UnknownName, span, format!("{ns}.{name}")));
                    }
                    let ty = self.single(base, None)?.ty;
                    let (index, (_, field)) = self.world.fields.get(&ty)
                        .and_then(|fields| fields.iter().enumerate().find(|(_, (n,_))| n == name))
                        .ok_or_else(|| self.error(UnknownField, span, name))?;
                    self.fields.insert(span.clone(), index);
                    Fact::runtime(field.clone())
                }
            }
            Expr::Call { callee, args } => self.call(callee, args, hint, span)?,
            Expr::Signature { .. } => return Err(self.error(InvalidAbiItem, span, "expected ABI method")),
        };
        self.analysis.facts.insert(span.clone(), fact.clone());
        Ok(fact)
    }
}
