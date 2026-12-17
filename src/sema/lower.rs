use super::*;
use crate::ir::{Expr as Op, Stmt as Instruction};

impl Checker<'_> {
    pub(super) fn lower(&mut self, program: &Program, is_entry: bool) -> Result<ir::Block> {
        let mut body = Vec::new();
        for item in &program.items {
            match &item.value {
                Item::Statement(stmt) if is_entry => body.push(self.lower_stmt(stmt)?),
                Item::Function { params, body, .. } => {
                    let signature = &self.declarations[&item.span.start];
                    let id = signature.id;
                    let results = match &signature.result {
                        Ty::Void => 0,
                        Ty::Tuple(types) => types.len(),
                        _ => 1,
                    };
                    let params = params.iter().map(|p| p.span.start).collect();
                    let body = self.lower_block(body)?;
                    self.world.functions.push(ir::Function { id, params, results, body });
                }
                _ => (),
            }
        }
        Ok(body)
    }

    fn lower_block(&mut self, body: &Block) -> Result<ir::Block> {
        body.iter().map(|stmt| self.lower_stmt(&stmt.value)).collect()
    }

    fn lower_stmt(&mut self, stmt: &Stmt) -> Result<Instruction> {
        Ok(match stmt {
            Stmt::Decl { binding, value } => Instruction::Decl {
                binding: binding.span.start, value: self.lower_value(value)?,
            },
            Stmt::TupleDecl { bindings, value } => Instruction::TupleDecl {
                bindings: bindings.iter().map(|b| b.span.start).collect(),
                value: self.lower_value(value)?,
            },
            Stmt::Assign { target, value } => Instruction::Assign {
                target: self.lower_value(target)?, value: self.lower_value(value)?,
            },
            Stmt::Expr(value) => Instruction::Expr(self.lower_value(value)?),
            Stmt::Block(body) => Instruction::Block(self.lower_block(body)?),
            Stmt::If { condition, then_body, else_branch } => Instruction::If {
                condition: self.lower_value(condition)?,
                then_body: self.lower_block(then_body)?,
                else_branch: else_branch.as_ref().map(|s| self.lower_stmt(&s.value).map(Box::new)).transpose()?,
            },
            Stmt::While(body) => Instruction::While(self.lower_block(body)?),
            Stmt::Break => Instruction::Break,
            Stmt::Continue => Instruction::Continue,
            Stmt::Return(values) => Instruction::Return(self.lower_values(values)?),
            Stmt::Halt(value) => Instruction::Halt(value.as_ref().map(|v| self.lower_value(v)).transpose()?),
            Stmt::Revert(value) => Instruction::Revert(value.as_ref().map(|v| self.lower_value(v)).transpose()?),
        })
    }

    fn lower_values(&mut self, values: &[Value]) -> Result<Vec<ir::Value>> {
        values.iter().map(|v| self.lower_value(v)).collect()
    }

    fn lower_value(&mut self, node: &Value) -> Result<ir::Value> {
        let span = &node.span;
        let missing = || SemanticError {
            file: self.file.to_owned(), span: span.clone(), kind: InvalidStatement,
            message: "unresolved expression during lowering".into(),
        };
        let fact = self.analysis.facts.get(span).ok_or_else(missing)?;
        let ty = fact.ty.clone();
        let value = if let Some(data) = &fact.constant {
            Op::Constant(data.clone())
        } else {
            match &node.value {
                Expr::Ident(_) => Op::Local(*self.locals.get(span).ok_or_else(missing)?),
                Expr::Field { base, .. } => Op::Field {
                    index: *self.fields.get(span).ok_or_else(missing)?,
                    base: Box::new(self.lower_value(base)?),
                },
                Expr::Index { base, index } => Op::Index {
                    base: Box::new(self.lower_value(base)?),
                    index: Box::new(self.lower_value(index)?),
                    check_bounds: true,
                },
                Expr::Call { args, .. } => Op::Call {
                    target: self.targets.remove(span).ok_or_else(missing)?,
                    args: self.lower_values(args)?,
                    checks: ir::Checks::Required,
                },
                Expr::Array(values) => Op::Array(self.lower_values(values)?),
                Expr::EmptyArray(_) => Op::Array(Vec::new()),
                Expr::Cast { value, .. } => {
                    let value = Box::new(self.lower_value(value)?);
                    Op::Cast { check_width: value.ty == Ty::Bytes && ty != Ty::Bytes, value }
                }
                Expr::Unary { op, operand } => Op::Unary {
                    op: op.clone(), operand: Box::new(self.lower_value(operand)?),
                },
                Expr::Binary { op, left, right } => {
                    let left = Box::new(self.lower_value(left)?);
                    let right = Box::new(self.lower_value(right)?);
                    let check_divisor = matches!(op, Token::Slash | Token::Percent)
                        && !matches!(&right.value, Op::Constant(data) if data.iter().any(|b| *b != 0));
                    Op::Binary { op: op.clone(), left, right, check_divisor }
                }
                Expr::Literal(_) | Expr::Signature { .. } => return Err(missing()),
            }
        };
        let origin = self.source.as_ref().map(|source| ir::Origin {
            source: source.clone(), span: span.clone(),
        });
        Ok(ir::Value { origin, ty, value })
    }
}
