use super::*;
use std::mem::{Discriminant, discriminant};

const PUSH_HEADER: usize = 5;
const WORD_PAIR: usize = PUSH_HEADER + 8 + 1;
const OFFSET_OP: usize = PUSH_HEADER + 4 + 1;
const FRAME_BYTES: usize = ARGS as usize + PUSH_HEADER + WORD_PAIR + OFFSET_OP;
const LOCAL_BYTES: usize = 32 + 2 * WORD_PAIR + OFFSET_OP;
const GUARD_BYTES: usize = PUSH_HEADER + 32 + WORD_PAIR + 1 + OFFSET_OP + WORD_PAIR;

#[derive(PartialEq, Eq, Hash)]
enum Key {
    Local(Local),
    Constant(Vec<u8>),
    Input(Discriminant<Builtin>),
    Unary(Discriminant<Token>, usize),
    Cast(usize),
    Binary(Discriminant<Token>, usize, usize, bool),
}

struct Term {
    cost: usize,
    bytes: usize,
    uses: usize,
    can_lift: bool,
}

#[derive(Default)]
struct Tree {
    numbers: HashMap<(Discriminant<Ty>, Key), usize>,
    terms: Vec<Term>,
    postorder: Vec<usize>,
    visited: usize,
    may_fail: bool,
}

impl Tree {
    fn number(&mut self, value: &Value) -> Option<usize> {
        if self.visited == 512 || !matches!(value.ty, Ty::Uint | Ty::Sint | Ty::Address | Ty::Bool) {
            return None;
        }
        self.visited += 1;
        let can_lift = !self.may_fail;
        let (key, cost, bytes) = match &value.value {
            Expr::Local(id) => (Key::Local(*id), 1, WORD_PAIR),
            Expr::Constant(bytes) => (Key::Constant(bytes.clone()), 1, PUSH_HEADER + bytes.len()),
            Expr::Call { target: Target::Builtin(name), args, .. }
                if args.is_empty() && analysis::stable(value) => (Key::Input(discriminant(name)), 1, 1),
            Expr::Unary { op, operand } => {
                let id = self.number(operand)?;
                let term = &self.terms[id];
                (Key::Unary(discriminant(op), id), term.cost + 1, term.bytes + 1)
            }
            Expr::Cast { value, check_width: false } => {
                let id = self.number(value)?;
                (Key::Cast(id), self.terms[id].cost, self.terms[id].bytes)
            }
            Expr::Binary { op, left, right, check_divisor } if !matches!(op, Token::And | Token::Or) => {
                let mut a = self.number(left)?;
                let mut b = self.number(right)?;
                if a > b && matches!(op, Token::Plus | Token::Star | Token::BitAnd | Token::BitOr
                    | Token::BitXor | Token::EqEq | Token::NotEq) {
                    std::mem::swap(&mut a, &mut b);
                }
                self.may_fail |= *check_divisor;
                let cost = self.terms[a].cost + self.terms[b].cost + if *check_divisor { 9 } else { 1 };
                let bytes = self.terms[a].bytes + self.terms[b].bytes + 1
                    + if *check_divisor { GUARD_BYTES } else { 0 };
                (Key::Binary(discriminant(op), a, b, *check_divisor), cost, bytes)
            }
            _ => return None,
        };
        let id = *self.numbers.entry((discriminant(&value.ty), key)).or_insert_with(|| {
            self.terms.push(Term { cost, bytes, uses: 0, can_lift });
            self.terms.len() - 1
        });
        self.terms[id].uses += 1;
        self.postorder.push(id);
        Some(id)
    }

    fn best(&self) -> Option<usize> {
        let setup = FRAME_BYTES + LOCAL_BYTES + if self.may_fail { 2 * WORD_PAIR } else { 0 };
        self.terms.iter().enumerate().filter(|(_, t)| t.can_lift && t.cost >= 4 && t.uses > 1)
            .filter(|(_, t)| (t.uses - 1) * t.bytes >= setup + t.uses * WORD_PAIR)
            .map(|(id, t)| (id, (t.uses - 1) * t.cost - t.uses))
            .filter(|(_, savings)| *savings >= 12)
            .max_by_key(|(_, savings)| *savings)
            .map(|(id, _)| id)
    }
}

fn replace(value: &mut Value, ids: &mut impl Iterator<Item = usize>, chosen: usize,
           binding: Local, first: &mut Option<Value>) {
    analysis::children(value, |child| replace(child, ids, chosen, binding, first));
    if ids.next() == Some(chosen) {
        first.get_or_insert_with(|| value.clone());
        value.value = Expr::Local(binding);
    }
}

fn extract(root: &mut Value, next: &mut Local, output: &mut Block) {
    if !matches!(root.value, Expr::Binary { .. } | Expr::Unary { .. } | Expr::Cast { .. }) {
        return;
    }
    for _ in 0..4 {
        let mut tree = Tree::default();
        if tree.number(root).is_none() { return; }
        let Some(chosen) = tree.best() else { return };
        let Some(binding) = next.checked_add(1) else { return };
        let mut first = None;
        replace(root, &mut tree.postorder.into_iter(), chosen, binding, &mut first);
        output.push(Stmt::Decl { binding, value: first.expect("numbered expression") });
        *next = binding;
    }
}

fn nested(stmt: &mut Stmt, next: &mut Local) {
    match stmt {
        Stmt::Block(body) | Stmt::While(body) => block(body, next),
        Stmt::If { then_body, else_branch, .. } => {
            block(then_body, next);
            if let Some(other) = else_branch { nested(other, next); }
        }
        _ => (),
    }
}

fn block(body: &mut Block, next: &mut Local) {
    let mut output = Vec::with_capacity(body.len());
    for mut stmt in std::mem::take(body) {
        match &mut stmt {
            Stmt::Decl { value, .. } | Stmt::Halt(Some(value)) | Stmt::Revert(Some(value)) =>
                extract(value, next, &mut output),
            Stmt::Assign { target, value } if analysis::local(target).is_some() =>
                extract(value, next, &mut output),
            Stmt::Return(values) if values.len() == 1 => extract(&mut values[0], next, &mut output),
            _ => nested(&mut stmt, next),
        }
        output.push(stmt);
    }
    *body = output;
}

fn scope(body: &mut Block, params: &[Local]) {
    let mut next = params.iter().copied().max().unwrap_or(0);
    for node in flow::Graph::new(body).nodes {
        match node.stmt {
            Stmt::Decl { binding, .. } | Stmt::Reserve(binding) => next = next.max(*binding),
            Stmt::TupleDecl { bindings, .. } => {
                if let Some(id) = bindings.iter().max() { next = next.max(*id); }
            }
            _ => (),
        }
    }
    block(body, &mut next);
}

pub(super) fn simplify(program: &mut Program) {
    scope(&mut program.body, &[]);
    for f in &mut program.functions { scope(&mut f.body, &f.params); }
}
