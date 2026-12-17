use crate::lexer::{Span, Spanned, Token};

pub type Block = Vec<Spanned<Stmt>>;
pub type Value = Spanned<Expr>;

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub items: Vec<Spanned<Item>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Import {
        name: String,
        path: String,
    },
    Struct {
        exported: bool,
        name: String,
        fields: Vec<Binding>,
    },
    Function {
        exported: bool,
        name: String,
        params: Vec<Binding>,
        returns: Returns,
        body: Block,
    },
    Statement(Stmt),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    pub ty: Spanned<Type>,
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    Scalar(Token),
    Named(Vec<String>),
    Array {
        element: Box<Spanned<Type>>,
        length: Option<String>,
    },
    Tuple(Vec<Spanned<Type>>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Returns {
    Void,
    Single(Spanned<Type>),
    Named(Vec<Binding>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Decl { binding: Binding, value: Value },
    TupleDecl { bindings: Vec<Binding>, value: Value },
    Assign { target: Value, value: Value },
    Expr(Value),
    Block(Block),
    If {
        condition: Value,
        then_body: Block,
        else_branch: Option<Box<Spanned<Stmt>>>,
    },
    While(Block),
    Break,
    Continue,
    Return(Vec<Value>),
    Halt(Option<Value>),
    Revert(Option<Value>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Ident(String),
    Literal(Token),
    Unary { op: Token, operand: Box<Value> },
    Binary { op: Token, left: Box<Value>, right: Box<Value> },
    Field { base: Box<Value>, name: String },
    Index { base: Box<Value>, index: Box<Value> },
    Call { callee: Box<Value>, args: Vec<Value> },
    Array(Vec<Value>),
    EmptyArray(Spanned<Type>),
    Cast { ty: Spanned<Type>, value: Box<Value> },
    Signature { callee: Option<Box<Value>>, inputs: Vec<Spanned<Type>> },
}
