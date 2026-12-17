use mulc::ast::{Expr, Item, Program, Stmt};
use mulc::lexer::{Span, Spanned, Token, lex};
use mulc::parser::{ParseError, parse};

#[path = "parser/grammar.rs"]
mod grammar;
#[path = "parser/expressions.rs"]
mod expressions;
#[path = "parser/diagnostics.rs"]
mod diagnostics;
#[path = "parser/properties.rs"]
mod properties;

fn parse_source(source: &str) -> Result<Program, ParseError> {
    let tokens = lex(source).unwrap_or_else(|e| panic!("invalid lexer fixture {source:?}: {e}"));
    parse(&tokens, source.len())
}

fn accepted(source: &str) -> Program {
    parse_source(source).unwrap_or_else(|e| panic!("rejected {source:?}: {e}"))
}

fn rejected(source: &str) -> ParseError {
    match parse_source(source) {
        Ok(_) => panic!("accepted invalid syntax {source:?}"),
        Err(error) => error,
    }
}

fn error_at(source: &str, span: Span) {
    let error = rejected(source);
    assert_eq!(error.span, span, "{source:?}: {error}");
    assert!(!error.to_string().trim().is_empty());
}

fn halt_value(program: &Program) -> &Spanned<Expr> {
    let [item] = program.items.as_slice() else {
        panic!("expected a single item");
    };
    let Item::Statement(Stmt::Halt(Some(value))) = &item.value else {
        panic!("expected halt with a value");
    };
    value
}

fn shape(expr: &Spanned<Expr>) -> String {
    match &expr.value {
        Expr::Ident(name) => name.clone(),
        Expr::Literal(Token::UintLit(digits)) => digits.clone(),
        Expr::Literal(Token::True) => "true".into(),
        Expr::Literal(Token::False) => "false".into(),
        Expr::Literal(Token::TextLit(s)) => format!("{s:?}"),
        Expr::Literal(Token::HexLit(bytes)) => {
            let digits: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            format!("0x{digits}")
        }
        Expr::Unary { op, operand } => format!("({op:?} {})", shape(operand)),
        Expr::Binary { op, left, right } => format!("({op:?} {} {})", shape(left), shape(right)),
        Expr::Field { base, name } => format!("(. {} {name})", shape(base)),
        Expr::Index { base, index } => format!("([] {} {})", shape(base), shape(index)),
        Expr::Call { callee, args } => {
            let mut parts = vec![shape(callee)];
            parts.extend(args.iter().map(shape));
            format!("(call {})", parts.join(" "))
        }
        Expr::Array(elements) => {
            let parts: Vec<_> = elements.iter().map(shape).collect();
            format!("(array {})", parts.join(" "))
        }
        _ => panic!("unexpected expression at {:?}", expr.span),
    }
}

fn expression(source: &str) -> String {
    let program = accepted(&format!("halt {source};"));
    shape(halt_value(&program))
}
