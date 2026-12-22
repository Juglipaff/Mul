use super::{Block, Expr, HashMap, Local, Stmt, Token, Ty, Value, analysis};

pub(super) fn inverted(condition: Value) -> Value {
    match condition.value {
        Expr::Unary { op: Token::Not, operand } => *operand,
        Expr::Binary { op: Token::NotEq, left, right, .. } => Value {
            value: Expr::Binary { op: Token::EqEq, left, right, check_divisor: false },
            ..condition
        },
        _ => Value {
            origin: condition.origin.clone(),
            ty: Ty::Bool,
            value: Expr::Unary { op: Token::Not, operand: Box::new(condition) },
        },
    }
}

fn as_block(stmt: Stmt) -> Block {
    match stmt {
        Stmt::Block(body) => body,
        other => vec![other],
    }
}

fn expose_loop_exit(body: &mut Block) {
    let [Stmt::If { condition, then_body, else_branch }] = body.as_mut_slice() else { return };
    let Some(other) = else_branch.as_deref() else { return };
    let no = match other {
        Stmt::Block(block) => block.as_slice(),
        stmt => std::slice::from_ref(stmt),
    };
    let exit_on_true = matches!(then_body.as_slice(), [Stmt::Break]);
    if !exit_on_true && !matches!(no, [Stmt::Break]) { return; }
    let mut work = as_block(*else_branch.take().unwrap());
    if !exit_on_true {
        *condition = inverted(condition.clone());
        std::mem::swap(then_body, &mut work);
    }
    body.extend(work);
}

#[derive(Default)]
struct Guards {
    references: HashMap<Local, usize>,
}

impl Guards {
    fn forward(&self, prefix: &mut Block, condition: &mut Value) {
        let Some(Stmt::Decl { binding, value }) = prefix.last() else { return };
        let (tested, negated) = match &condition.value {
            Expr::Unary { op: Token::Not, operand } => (analysis::local(operand), true),
            _ => (analysis::local(condition), false),
        };
        if tested == Some(*binding) && self.references.get(binding) == Some(&1)
            && analysis::repeatable(value)
            && let Some(Stmt::Decl { value, .. }) = prefix.pop()
        {
            *condition = if negated { inverted(value) } else { value };
        }
    }

    fn statement(&self, stmt: &mut Stmt) {
        match stmt {
            Stmt::Block(body) => self.block(body),
            Stmt::While(body) => {
                self.block(body);
                expose_loop_exit(body);
            }
            Stmt::If { condition, then_body, else_branch } => {
                self.block(then_body);
                if let Some(other) = else_branch.as_deref_mut() {
                    self.statement(other);
                }
                if matches!(else_branch.as_deref(), Some(Stmt::Block(b)) if b.is_empty()) {
                    *else_branch = None;
                } else if then_body.is_empty() && let Some(other) = else_branch.take() {
                    *condition = inverted(condition.clone());
                    *then_body = as_block(*other);
                }
            }
            _ => (),
        }
    }

    fn block(&self, body: &mut Block) {
        let mut out = Vec::with_capacity(body.len());
        for mut stmt in std::mem::take(body) {
            self.statement(&mut stmt);
            if let Stmt::If { condition, .. } = &mut stmt {
                self.forward(&mut out, condition);
            }
            out.push(stmt);
        }
        *body = out;
    }
}

pub(super) fn normalize_guards(body: &mut Block) {
    let mut guards = Guards::default();
    for stmt in &mut *body {
        analysis::values_mut(stmt, &mut |value| analysis::visit(value, &mut |expr| {
            if let Expr::Local(id) = expr {
                *guards.references.entry(*id).or_default() += 1;
            }
        }));
    }
    guards.block(body);
}

pub(super) struct Node<'a> {
    pub(super) stmt: &'a Stmt,
    pub(super) predecessors: Vec<usize>,
    pub(super) successors: Vec<usize>,
}

pub(super) struct Graph<'a> {
    pub(super) entry: Option<usize>,
    pub(super) nodes: Vec<Node<'a>>,
}

#[derive(Default)]
struct Loop {
    head: usize,
    breaks: Vec<usize>,
}

impl<'a> Graph<'a> {
    pub(super) fn new(body: &'a [Stmt]) -> Self {
        let mut graph = Self { entry: (!body.is_empty()).then_some(0), nodes: Vec::new() };
        graph.block(body, Vec::new(), &mut Loop::default());
        graph
    }

    fn connect(&mut self, from: usize, to: usize) {
        if !self.nodes[from].successors.contains(&to) {
            self.nodes[from].successors.push(to);
            self.nodes[to].predecessors.push(from);
        }
    }

    fn block(&mut self, body: &'a [Stmt], mut incoming: Vec<usize>, scope: &mut Loop) -> Vec<usize> {
        for stmt in body {
            let id = self.nodes.len();
            self.nodes.push(Node { stmt, predecessors: Vec::new(), successors: Vec::new() });
            for predecessor in incoming.drain(..) {
                self.connect(predecessor, id);
            }
            match stmt {
                Stmt::While(body) => {
                    let mut inner = Loop { head: id, breaks: Vec::new() };
                    for tail in self.block(body, vec![id], &mut inner) {
                        self.connect(tail, id);
                    }
                    incoming = inner.breaks;
                }
                Stmt::If { then_body, else_branch, .. } => {
                    incoming = self.block(then_body, vec![id], scope);
                    if let Some(other) = else_branch.as_deref() {
                        incoming.extend(self.block(std::slice::from_ref(other), vec![id], scope));
                    } else {
                        incoming.push(id);
                    }
                }
                Stmt::Block(body) => incoming = self.block(body, vec![id], scope),
                Stmt::Break => scope.breaks.push(id),
                Stmt::Continue => self.connect(id, scope.head),
                Stmt::Return(_) | Stmt::Halt(_) | Stmt::Revert(_) => (),
                _ => incoming.push(id),
            }
        }
        incoming
    }

    pub(super) fn reachable(&self) -> Vec<bool> {
        let mut reached = vec![false; self.nodes.len()];
        let mut pending: Vec<_> = self.entry.into_iter().collect();
        while let Some(id) = pending.pop() {
            if !std::mem::replace(&mut reached[id], true) {
                pending.extend(self.nodes[id].successors.iter().copied());
            }
        }
        reached
    }
}
