use super::Stmt;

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
