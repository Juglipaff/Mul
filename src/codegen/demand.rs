use super::*;
use crate::ir::{Builtin, FunctionId};
use std::collections::HashSet;

type Lengths = HashMap<Local, usize>;
type Parameters = HashMap<(FunctionId, usize), usize>;
type Results = HashSet<(FunctionId, usize)>;

fn length(value: &Value, known: &Lengths) -> Option<usize> {
    match (&value.ty, &value.value) {
        (Ty::Array(_, Some(n)), _) => Some(*n),
        (_, Expr::Array(items)) => Some(items.len()),
        (_, Expr::Local(id)) => known.get(id).copied(),
        _ => None,
    }
}

fn operands(stmt: &Stmt, mut visit: impl FnMut(&Value)) {
    match stmt {
        Stmt::Decl { value, .. } | Stmt::TupleDecl { value, .. } | Stmt::Expr(value)
        | Stmt::Halt(Some(value)) | Stmt::Revert(Some(value)) => visit(value),
        Stmt::If { condition, .. } => visit(condition),
        Stmt::Return(values) => values.iter().for_each(visit),
        Stmt::Assign { target, value } => { visit(target); visit(value); }
        _ => (),
    }
}

struct Body<'a> {
    graph: flow::Graph<'a>,
    function: Option<&'a crate::ir::Function>,
    resized: analysis::Live,
}

impl<'a> Body<'a> {
    fn new(body: &'a [Stmt], function: Option<&'a crate::ir::Function>) -> Self {
        let graph = flow::Graph::new(body);
        let resized = graph.nodes.iter().filter_map(|node| match node.stmt {
            Stmt::Assign { target, .. } => analysis::local(target),
            Stmt::Expr(Value { value: Expr::Call {
                target: Target::Builtin(Builtin::Push | Builtin::Pop), args, ..
            }, .. }) => analysis::local(&args[0]),
            _ => None,
        }).collect();
        Self { graph, function, resized }
    }

    fn lengths(&self, parameters: &Parameters) -> Lengths {
        let mut known = Lengths::new();
        if let Some(f) = self.function {
            for (pos, id) in f.params.iter().enumerate() {
                if !self.resized.contains(id) && let Some(n) = parameters.get(&(f.id, pos)) {
                    known.insert(*id, *n);
                }
            }
        }
        for node in &self.graph.nodes {
            if let Stmt::Decl { binding, value } = node.stmt
                && !self.resized.contains(binding) && let Some(n) = length(value, &known)
            {
                known.insert(*binding, n);
            }
        }
        known
    }
}

fn argument_lengths(bodies: &[Body<'_>]) -> Parameters {
    let mut parameters = Parameters::new();
    loop {
        let mut next = Parameters::new();
        for body in bodies {
            let known = body.lengths(&parameters);
            for node in &body.graph.nodes {
                operands(node.stmt, |value| analysis::visit(value, &mut |expr| {
                    let Expr::Call { target: Target::Function(id), args, .. } = expr else { return };
                    for (pos, arg) in args.iter().enumerate() {
                        if !matches!(arg.ty, Ty::Array(_, None)) { continue; }
                        let n = length(arg, &known).unwrap_or(0);
                        let bound = next.entry((*id, pos)).or_insert(n);
                        *bound = (*bound).min(n);
                    }
                }));
            }
        }
        if next == parameters { return parameters; }
        parameters = next;
    }
}

fn removable(value: &Value, known: &Lengths) -> bool {
    fn prove(value: &mut Value, known: &Lengths) {
        analysis::children(value, |child| prove(child, known));
        if let Expr::Index { base, index, check_bounds } = &mut value.value
            && let (Some(n), Some(last)) = (length(base, known), facts::unsigned_bound(index))
            && (last as usize) < n
        {
            *check_bounds = false;
        }
    }
    if !analysis::repeatable(value) { return false; }
    let pure = HashSet::new();
    if analysis::discardable(value, &pure) { return true; }
    let mut candidate = value.clone();
    prove(&mut candidate, known);
    analysis::discardable(&candidate, &pure)
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Place {
    root: Local,
    fields: Vec<usize>,
}

impl Place {
    fn root(root: Local) -> Self {
        Self { root, fields: Vec::new() }
    }

    fn of(mut value: &Value) -> Option<(Self, bool)> {
        let mut fields = Vec::new();
        let mut exact = true;
        loop {
            match &value.value {
                Expr::Local(root) => {
                    fields.reverse();
                    return Some((Self { root: *root, fields }, exact));
                }
                Expr::Field { base, index } => {
                    fields.push(*index);
                    value = base;
                }
                Expr::Index { base, .. } => {
                    fields.clear();
                    exact = false;
                    value = base;
                }
                _ => return None,
            }
        }
    }
}

type Live = HashSet<Place>;

#[derive(Default)]
struct Tracked(HashMap<Local, HashSet<Vec<usize>>>);

impl Tracked {
    fn insert(&mut self, place: Place) {
        self.0.entry(place.root).or_default().insert(place.fields);
    }

    fn read(&self, value: &Value, live: &mut Live) {
        if let Some((access, true)) = Place::of(value) {
            if let Some(paths) = self.0.get(&access.root) {
                for path in paths {
                    if path.starts_with(&access.fields) || access.fields.starts_with(path) {
                        live.insert(Place { root: access.root, fields: path.clone() });
                    }
                }
            }
            return;
        }
        match &value.value {
            Expr::Constant(_) | Expr::Local(_) => (),
            Expr::Unary { operand, .. } | Expr::Cast { value: operand, .. }
            | Expr::Field { base: operand, .. } => self.read(operand, live),
            Expr::Binary { left, right, .. } | Expr::Index { base: left, index: right, .. } => {
                self.read(left, live);
                self.read(right, live);
            }
            Expr::Call { args, .. } | Expr::Array(args) => {
                for arg in args { self.read(arg, live); }
            }
        }
    }

    fn before(&self, stmt: &Stmt, live: &mut Live, caller: Option<FunctionId>, results: &mut Results) {
        match stmt {
            Stmt::Assign { target, value } => {
                if let Some((dst, true)) = Place::of(target) {
                    live.retain(|p| p.root != dst.root || !p.fields.starts_with(&dst.fields));
                } else {
                    self.read(target, live);
                }
                self.read(value, live);
            }
            Stmt::Decl { binding, value } => {
                live.retain(|p| p.root != *binding);
                self.read(value, live);
            }
            Stmt::TupleDecl { bindings, value } => {
                if let Expr::Call { target: Target::Function(id), .. } = &value.value {
                    for (i, binding) in bindings.iter().enumerate() {
                        if live.contains(&Place::root(*binding)) { results.insert((*id, i)); }
                    }
                }
                live.retain(|p| !bindings.contains(&p.root));
                self.read(value, live);
            }
            Stmt::Return(values) => {
                for (i, value) in values.iter().enumerate() {
                    if values.len() > 1 && analysis::local(value).is_some()
                        && caller.is_some_and(|id| !results.contains(&(id, i)))
                    { continue; }
                    self.read(value, live);
                }
            }
            _ => operands(stmt, |v| self.read(v, live)),
        }
    }
}

struct Demand<'a> {
    body: &'a Body<'a>,
    tracked: Tracked,
    candidates: Vec<Option<Place>>,
}

impl<'a> Demand<'a> {
    fn new(body: &'a Body<'a>, parameters: &Parameters) -> Self {
        let known = body.lengths(parameters);
        let mut tracked = Tracked::default();
        let mut candidates = Vec::with_capacity(body.graph.nodes.len());
        for node in &body.graph.nodes {
            let candidate = match node.stmt {
                Stmt::Assign { target, value } if analysis::local(target).is_none()
                    && removable(target, &known) && removable(value, &known) =>
                    Place::of(target).map(|(place, _)| place),
                Stmt::TupleDecl { bindings, value: Value {
                    value: Expr::Call { target: Target::Function(_), .. }, ..
                }} => {
                    for &id in bindings { tracked.insert(Place::root(id)); }
                    None
                }
                _ => None,
            };
            if let Some(place) = &candidate { tracked.insert(place.clone()); }
            candidates.push(candidate);
        }
        Self { body, tracked, candidates }
    }

    fn dead_stores(&self, results: &mut Results) -> Vec<bool> {
        if self.tracked.0.is_empty() { return vec![]; }
        let graph = &self.body.graph;
        let mut queued = graph.reachable();
        let mut pending: Vec<_> = (0..graph.nodes.len()).filter(|&i| queued[i]).collect();
        let mut after = vec![Live::new(); graph.nodes.len()];
        let mut dead = vec![false; graph.nodes.len()];
        let caller = self.body.function.map(|f| f.id);
        while let Some(i) = pending.pop() {
            queued[i] = false;
            let node = &graph.nodes[i];
            let mut live = after[i].clone();
            dead[i] = self.candidates[i].as_ref().is_some_and(|place| !live.contains(place));
            if !dead[i] { self.tracked.before(node.stmt, &mut live, caller, results); }
            for &p in &node.predecessors {
                let old = after[p].len();
                after[p].extend(live.iter().cloned());
                if after[p].len() != old && !std::mem::replace(&mut queued[p], true) {
                    pending.push(p);
                }
            }
        }
        dead
    }
}

fn remove(body: &mut Block, dead: &[bool]) {
    fn keep(stmt: &mut Stmt, flags: &mut std::slice::Iter<'_, bool>) -> bool {
        if *flags.next().unwrap() { return false; }
        match stmt {
            Stmt::Block(children) | Stmt::While(children) =>
                children.retain_mut(|child| keep(child, flags)),
            Stmt::If { then_body, else_branch, .. } => {
                then_body.retain_mut(|child| keep(child, flags));
                if let Some(child) = else_branch && !keep(child, flags) { *else_branch = None; }
            }
            _ => (),
        }
        true
    }
    if dead.iter().any(|&remove| remove) {
        let mut flags = dead.iter();
        body.retain_mut(|stmt| keep(stmt, &mut flags));
    }
}

pub(super) fn simplify(program: &mut Program) {
    let mut bodies = vec![Body::new(&program.body, None)];
    bodies.extend(program.functions.iter().map(|f| Body::new(&f.body, Some(f))));
    let parameters = argument_lengths(&bodies);
    let analyses: Vec<_> = bodies.iter().map(|body| Demand::new(body, &parameters)).collect();
    let mut results = Results::new();
    let dead = loop {
        let previous = results.len();
        let dead: Vec<_> = analyses.iter().map(|analysis| analysis.dead_stores(&mut results)).collect();
        if previous == results.len() { break dead; }
    };
    remove(&mut program.body, &dead[0]);
    for (f, marks) in program.functions.iter_mut().zip(&dead[1..]) {
        remove(&mut f.body, marks);
    }
}
