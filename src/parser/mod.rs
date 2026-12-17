use std::fmt;

use crate::ast::{Binding, Block, Expr, Item, Program, Returns, Stmt, Type, Value};
use crate::lexer::{Span, Spanned, Token, Token::*};

#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub span: Span,
    pub expected: String,
    pub found: Option<Token>,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "expected {}, found ", self.expected)?;
        match &self.found {
            Some(token) => write!(f, "{token:?}")?,
            None => write!(f, "end of input")?,
        }
        write!(f, " at byte offset {}..{}", self.span.start, self.span.end)
    }
}

impl std::error::Error for ParseError {}

type Result<T> = std::result::Result<T, ParseError>;

const MAX_DEPTH: usize = 64;

fn type_depth(ty: &Spanned<Type>) -> usize {
    match &ty.value {
        Type::Array { element, .. } => 1 + type_depth(element),
        Type::Tuple(parts) => 1 + parts.iter().map(type_depth).max().unwrap_or(0),
        _ => 0,
    }
}

fn expr_depth(value: &Value) -> usize {
    match &value.value {
        Expr::Binary { left, right, .. } | Expr::Index { base: left, index: right } =>
            1 + expr_depth(left).max(expr_depth(right)),
        Expr::Unary { operand, .. } | Expr::Field { base: operand, .. } |
        Expr::Cast { value: operand, .. } => 1 + expr_depth(operand),
        Expr::Call { callee, args } =>
            1 + expr_depth(callee).max(args.iter().map(expr_depth).max().unwrap_or(0)),
        Expr::Array(items) => 1 + items.iter().map(expr_depth).max().unwrap_or(0),
        Expr::Signature { callee: Some(base), .. } => 1 + expr_depth(base),
        _ => 0,
    }
}

pub fn parse(tokens: &[Spanned<Token>], source_len: usize) -> Result<Program> {
    let mut parser = Parser { tokens, source_len, pos: 0, depth: 0 };
    let mut items = Vec::new();
    while parser.peek().is_some() {
        let start = parser.start();
        let item = parser.item()?;
        items.push(parser.spanned(start, item));
    }
    Ok(Program { items })
}

#[derive(Clone)]
struct Parser<'a> {
    tokens: &'a [Spanned<Token>],
    source_len: usize,
    pos: usize,
    depth: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos).map(|t| &t.value)
    }

    fn start(&self) -> usize {
        self.tokens.get(self.pos).map_or(self.source_len, |t| t.span.start)
    }

    fn spanned<T>(&self, start: usize, value: T) -> Spanned<T> {
        Spanned { value, span: start..self.tokens[self.pos - 1].span.end }
    }

    fn error(&self, expected: impl Into<String>) -> ParseError {
        let span = self.tokens.get(self.pos)
            .map_or(self.source_len..self.source_len, |t| t.span.clone());
        ParseError { span, expected: expected.into(), found: self.peek().cloned() }
    }

    fn eat(&mut self, token: Token) -> bool {
        if self.peek() != Some(&token) {
            return false;
        }
        self.pos += 1;
        true
    }

    fn expect(&mut self, token: Token) -> Result<()> {
        if self.peek() != Some(&token) {
            return Err(self.error(format!("{token:?}")));
        }
        self.pos += 1;
        Ok(())
    }

    fn ident(&mut self) -> Result<String> {
        let Some(Ident(name)) = self.peek().cloned() else {
            return Err(self.error("identifier"));
        };
        self.pos += 1;
        Ok(name)
    }

    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.depth >= MAX_DEPTH {
            return Err(self.error("shallower syntax nesting"));
        }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }

    fn list<T>(&mut self, end: Token, allow_empty: bool, element: impl std::ops::Fn(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let mut values = Vec::new();
        if !allow_empty || self.peek() != Some(&end) {
            loop {
                values.push(element(self)?);
                if !self.eat(Comma) {
                    break;
                }
            }
        }
        self.expect(end)?;
        Ok(values)
    }

    fn item(&mut self) -> Result<Item> {
        if self.eat(Import) {
            let name = self.ident()?;
            self.expect(From)?;
            let Some(TextLit(path)) = self.peek().cloned() else {
                return Err(self.error("quoted import path"));
            };
            self.pos += 1;
            self.expect(Semi)?;
            return Ok(Item::Import { name, path });
        }
        let exported = self.eat(Export);
        if self.eat(Struct) {
            let name = self.ident()?;
            self.expect(LBrace)?;
            let mut fields = Vec::new();
            loop {
                fields.push(self.binding()?);
                self.expect(Semi)?;
                if self.eat(RBrace) {
                    break;
                }
            }
            return Ok(Item::Struct { exported, name, fields });
        }
        if self.eat(Fn) {
            let name = self.ident()?;
            self.expect(LParen)?;
            let params = self.list(RParen, true, Self::binding)?;
            let returns = if !self.eat(Arrow) {
                Returns::Void
            } else if self.eat(LParen) {
                Returns::Named(self.list(RParen, false, Self::binding)?)
            } else {
                Returns::Single(self.ty(false)?)
            };
            let body = self.block()?;
            return Ok(Item::Function { exported, name, params, returns, body });
        }
        if exported {
            return Err(self.error("fn or struct"));
        }
        Ok(Item::Statement(self.statement()?.value))
    }

    fn binding(&mut self) -> Result<Binding> {
        let ty = self.ty(false)?;
        let name = self.ident()?;
        let span = ty.span.start..self.tokens[self.pos - 1].span.end;
        Ok(Binding { ty, name, span })
    }

    fn ty(&mut self, abi: bool) -> Result<Spanned<Type>> {
        let start = self.start();
        let base = match self.peek() {
            Some(Uint | Sint | Address | Bool | Bytes) => {
                self.pos += 1;
                Type::Scalar(self.tokens[self.pos - 1].value.clone())
            }
            Some(Ident(_)) => {
                let mut path = vec![self.ident()?];
                while self.eat(Dot) {
                    path.push(self.ident()?);
                }
                Type::Named(path)
            }
            Some(LParen) if abi => {
                self.pos += 1;
                Type::Tuple(self.nested(|p| p.list(RParen, true, |p| p.ty(true)))?)
            }
            _ => return Err(self.error("type")),
        };
        let mut ty = self.spanned(start, base);
        let mut height = type_depth(&ty);
        if height > MAX_DEPTH {
            return Err(self.error("shallower type nesting"));
        }
        while self.eat(LBracket) {
            height += 1;
            if height > MAX_DEPTH {
                return Err(self.error("shallower type nesting"));
            }
            let length = if let Some(UintLit(n)) = self.peek().cloned() {
                self.pos += 1;
                Some(n)
            } else {
                None
            };
            self.expect(RBracket)?;
            ty = self.spanned(start, Type::Array { element: Box::new(ty), length });
        }
        Ok(ty)
    }

    fn block(&mut self) -> Result<Block> {
        self.expect(LBrace)?;
        let mut body = Vec::new();
        while !self.eat(RBrace) {
            if self.peek().is_none() {
                return Err(self.error("closing brace"));
            }
            body.push(self.statement()?);
        }
        Ok(body)
    }

    fn statement(&mut self) -> Result<Spanned<Stmt>> {
        let start = self.start();
        let stmt = self.nested(Self::statement_body)?;
        Ok(self.spanned(start, stmt))
    }

    fn statement_body(&mut self) -> Result<Stmt> {
        if self.peek() == Some(&LBrace) {
            return Ok(Stmt::Block(self.block()?));
        }
        if self.eat(While) {
            return Ok(Stmt::While(self.block()?));
        }
        if self.eat(If) {
            self.expect(LParen)?;
            let condition = self.expr()?;
            self.expect(RParen)?;
            let then_body = self.block()?;
            let else_branch = if self.eat(Else) {
                if !matches!(self.peek(), Some(If | LBrace)) {
                    return Err(self.error("if or block"));
                }
                Some(Box::new(self.statement()?))
            } else {
                None
            };
            return Ok(Stmt::If { condition, then_body, else_branch });
        }
        let stmt = if self.eat(Break) {
            Stmt::Break
        } else if self.eat(Continue) {
            Stmt::Continue
        } else if self.eat(Halt) {
            Stmt::Halt(self.optional_value()?)
        } else if self.eat(Revert) {
            Stmt::Revert(self.optional_value()?)
        } else if self.eat(Return) {
            Stmt::Return(self.return_values()?)
        } else {
            self.simple_statement()?
        };
        self.expect(Semi)?;
        Ok(stmt)
    }

    fn optional_value(&mut self) -> Result<Option<Value>> {
        if self.peek() == Some(&Semi) {
            Ok(None)
        } else {
            self.expr().map(Some)
        }
    }

    fn return_values(&mut self) -> Result<Vec<Value>> {
        if self.peek() == Some(&Semi) {
            return Ok(Vec::new());
        }
        let mut probe = self.clone();
        if probe.eat(LParen)
            && let Ok(values) = probe.list(RParen, false, Self::expr)
            && values.len() > 1
        {
            self.pos = probe.pos;
            return Ok(values);
        }
        Ok(vec![self.expr()?])
    }

    fn simple_statement(&mut self) -> Result<Stmt> {
        let mut probe = self.clone();
        if probe.eat(LParen) {
            if let Ok(bindings) = probe.list(RParen, false, Self::binding) {
                self.pos = probe.pos;
                self.expect(Eq)?;
                return Ok(Stmt::TupleDecl { bindings, value: self.expr()? });
            }
        } else if let Ok(ty) = probe.ty(false)
            && (matches!(probe.peek(), Some(Ident(_)))
                || matches!(self.peek(), Some(Uint | Sint | Bool | Address | Bytes))
                    && probe.peek() != Some(&LParen))
        {
            self.pos = probe.pos;
            let name = self.ident()?;
            let span = ty.span.start..self.tokens[self.pos - 1].span.end;
            self.expect(Eq)?;
            return Ok(Stmt::Decl { binding: Binding { ty, name, span }, value: self.expr()? });
        }

        let starts_with_name = matches!(self.peek(), Some(Ident(_)));
        let target = self.expr()?;
        if self.peek() != Some(&Eq) {
            return Ok(Stmt::Expr(target));
        }
        let mut base = &target.value;
        while let Expr::Field { base: next, .. } | Expr::Index { base: next, .. } = base {
            base = &next.value;
        }
        if !starts_with_name || !matches!(base, Expr::Ident(_)) {
            return Err(self.error("assignable name, field or index"));
        }
        self.pos += 1;
        Ok(Stmt::Assign { target, value: self.expr()? })
    }

    fn expr(&mut self) -> Result<Value> {
        self.binary(1)
    }

    fn precedence(token: &Token) -> Option<u8> {
        Some(match token {
            Or => 1,
            And => 2,
            EqEq | NotEq => 3,
            Lt | Le | Gt | Ge => 4,
            BitOr => 5,
            BitXor => 6,
            BitAnd => 7,
            Shl | Shr => 8,
            Plus | Minus => 9,
            Star | Slash | Percent => 10,
            Power => 11,
            _ => return None,
        })
    }

    fn binary(&mut self, minimum: u8) -> Result<Value> {
        self.nested(|p| {
            let start = p.start();
            let mut left = p.unary()?;
            let mut height = expr_depth(&left);
            if height > MAX_DEPTH {
                return Err(p.error("shallower expression nesting"));
            }
            while let Some(level) = p.peek().and_then(Self::precedence) {
                if level < minimum {
                    break;
                }
                let op = p.tokens[p.pos].value.clone();
                p.pos += 1;
                let next = if op == Power { level } else { level + 1 };
                let right = p.binary(next)?;
                height = 1 + height.max(expr_depth(&right));
                if height > MAX_DEPTH {
                    return Err(p.error("shallower expression nesting"));
                }
                left = p.spanned(start, Expr::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                });
                if matches!(level, 3 | 4) && p.peek().and_then(Self::precedence) == Some(level) {
                    return Err(p.error("parentheses around chained comparisons"));
                }
            }
            Ok(left)
        })
    }

    fn unary(&mut self) -> Result<Value> {
        let start = self.start();
        if matches!(self.peek(), Some(Not | BitNot | Minus)) {
            let op = self.tokens[self.pos].value.clone();
            self.pos += 1;
            let operand = Box::new(self.nested(Self::unary)?);
            return Ok(self.spanned(start, Expr::Unary { op, operand }));
        }
        let mut value = self.primary()?;
        let mut suffixes = 0;
        loop {
            let expr = if self.eat(Dot) {
                Expr::Field { base: Box::new(value), name: self.ident()? }
            } else if self.eat(LBracket) {
                let index = Box::new(self.expr()?);
                self.expect(RBracket)?;
                Expr::Index { base: Box::new(value), index }
            } else if self.eat(LParen) {
                if matches!(value.value, Expr::Field { .. })
                    && let Some(inputs) = self.signature_inputs()
                {
                    Expr::Signature { callee: Some(Box::new(value)), inputs }
                } else {
                    let args = self.list(RParen, true, Self::expr)?;
                    Expr::Call { callee: Box::new(value), args }
                }
            } else {
                break;
            };
            suffixes += 1;
            if suffixes > MAX_DEPTH {
                return Err(self.error("shallower postfix nesting"));
            }
            value = self.spanned(start, expr);
        }
        Ok(value)
    }

    fn signature_inputs(&mut self) -> Option<Vec<Spanned<Type>>> {
        let mut probe = self.clone();
        let inputs = probe.list(RParen, true, |p| p.ty(true)).ok()?;
        let end = probe.pos;
        if probe.eat(Dot)
            && matches!(probe.peek(), Some(Ident(s)) if matches!(s.as_str(), "encode" | "decode" | "selector"))
        {
            self.pos = end;
            Some(inputs)
        } else {
            None
        }
    }

    fn primary(&mut self) -> Result<Value> {
        let start = self.start();
        let value = match self.peek() {
            Some(UintLit(_) | TextLit(_) | HexLit(_) | True | False) => {
                self.pos += 1;
                Expr::Literal(self.tokens[self.pos - 1].value.clone())
            }
            Some(LParen) => {
                self.pos += 1;
                if let Some(inputs) = self.signature_inputs() {
                    Expr::Signature { callee: None, inputs }
                } else {
                    let inner = self.expr()?;
                    self.expect(RParen)?;
                    inner.value
                }
            }
            Some(LBracket) => {
                self.pos += 1;
                Expr::Array(self.list(RBracket, false, Self::expr)?)
            }
            Some(Ident(_) | Uint | Sint | Address | Bool | Bytes) => {
                let mut probe = self.clone();
                if let Ok(ty) = probe.ty(false)
                    && matches!(ty.value, Type::Array { length: None, .. })
                    && probe.eat(LParen)
                {
                    self.pos = probe.pos;
                    self.expect(RParen)?;
                    Expr::EmptyArray(ty)
                } else if matches!(self.peek(), Some(Ident(_))) {
                    Expr::Ident(self.ident()?)
                } else {
                    let ty = self.ty(false)?;
                    if !matches!(ty.value, Type::Scalar(_)) {
                        return Err(self.error("dynamic array constructor"));
                    }
                    self.expect(LParen)?;
                    let value = Box::new(self.expr()?);
                    self.expect(RParen)?;
                    Expr::Cast { ty, value }
                }
            }
            _ => return Err(self.error("expression")),
        };
        Ok(self.spanned(start, value))
    }
}
