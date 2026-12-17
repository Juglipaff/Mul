use crate::abi::Slot;
use crate::lexer::Token;
use crate::sema::SemanticType as Ty;
use std::collections::HashMap;

pub type Local = usize;
pub type FunctionId = usize;
pub type Block = Vec<Stmt>;

#[derive(Debug, Clone, Default)]
pub struct Program {
    pub body: Block,
    pub functions: Vec<Function>,
    pub fields: HashMap<Ty, Vec<Ty>>,
}

#[derive(Debug, Clone)]
pub struct Function {
    pub id: FunctionId,
    pub params: Vec<Local>,
    pub results: usize,
    pub body: Block,
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Reserve(Local),
    Decl { binding: Local, value: Value },
    TupleDecl { bindings: Vec<Local>, value: Value },
    Assign { target: Value, value: Value },
    Expr(Value),
    Block(Block),
    If { condition: Value, then_body: Block, else_branch: Option<Box<Stmt>> },
    While(Block),
    Break,
    Continue,
    Return(Vec<Value>),
    Halt(Option<Value>),
    Revert(Option<Value>),
}

#[derive(Debug, Clone)]
pub struct Source {
    pub file: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Origin {
    pub source: std::sync::Arc<Source>,
    pub span: crate::lexer::Span,
}

#[derive(Debug, Clone)]
pub struct Value {
    pub origin: Option<Origin>,
    pub ty: Ty,
    pub value: Expr,
}

#[derive(Debug, Clone)]
pub enum Expr {
    Constant(Vec<u8>),
    Local(Local),
    Unary { op: Token, operand: Box<Value> },
    Binary { op: Token, left: Box<Value>, right: Box<Value>, check_divisor: bool },
    Field { base: Box<Value>, index: usize },
    Index { base: Box<Value>, index: Box<Value>, check_bounds: bool },
    Call { target: Target, args: Vec<Value>, checks: Checks },
    Array(Vec<Value>),
    Cast { value: Box<Value>, check_width: bool },
}

#[derive(Debug, Clone)]
pub enum Checks {
    Required,
    Proven,
    Encoding(Vec<bool>),
}

#[derive(Debug, Clone)]
pub enum Target {
    Function(FunctionId),
    Constructor,
    Builtin(Builtin),
    Encode { slots: Vec<Slot>, selector: Option<[u8;4]> },
    Decode { slots: Vec<Slot>, selector: Option<[u8;4]> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Builtin {
    Len, Concat, Slice, Push, Pop, Keccak, Call, Create, Create2,
    BlockHash, Coinbase, BaseFee, PrevRandao, ChainId, GasLimit, Number, Timestamp,
    Gas, SelfAddress, Caller, CallValue, GasPrice, Origin, Balance, ExtCodeSize,
    ExtCodeCopy, ExtCodeHash,
}
