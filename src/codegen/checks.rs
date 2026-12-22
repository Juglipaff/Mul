use super::*;
use analysis::{local, root};
use crate::abi::Slot;
use crate::ir::{Builtin, FunctionId};
use facts::Scalar;
use num_bigint::BigUint;
use num_traits::ToPrimitive;
use std::collections::HashSet;

#[derive(Clone, Default, PartialEq)]
struct Fact {
    parameter: Option<usize>,
    floor: u32,
    number: Option<u32>,
    ceiling: Option<u32>,
    bits: Option<u32>,
    signed_bits: Option<u32>,
    nonzero: bool,
    length: Option<u32>,
    nonempty: bool,
    element: Option<Box<Fact>>,
}

impl Fact {
    fn lower(&self) -> u32 {
        self.number.unwrap_or_else(|| self.floor.max(u32::from(self.nonzero)))
    }

    fn upper(&self) -> Option<u32> {
        self.number.or(self.ceiling).or_else(|| {
            self.bits.filter(|&bits| bits <= 32).map(|bits| ((1u64 << bits) - 1) as u32)
        })
    }

    fn scalar(&self, value: &Value) -> Scalar {
        match &value.value {
            Expr::Constant(data) => Scalar::literal(data),
            _ => Scalar::from_parts(self.number, self.bits, self.nonzero),
        }
    }

    fn length(n: u32) -> Self {
        Self { length: Some(n), nonempty: n>0, ..Self::default() }
    }

    fn number(n: u32) -> Self {
        Self { number: Some(n), bits: Some(32-n.leading_zeros()), nonzero: n!=0, ..Self::default() }
    }

    fn literal(ty: &Ty, data: &[u8]) -> Self {
        if *ty == Ty::Bytes {
            return Self::length(data.len() as u32);
        }
        let value = BigUint::from_bytes_be(data);
        let bits = value.bits() as u32;
        let signed = if *ty == Ty::Sint && bits == 256 {
            let inverted: Vec<_> = data.iter().map(|b| !b).collect();
            BigUint::from_bytes_be(&inverted).bits() as u32 + 1
        } else { bits+1 };
        Self {
            floor: value.to_u32().unwrap_or(u32::MAX),
            number: value.to_u32(), bits: Some(bits), signed_bits: Some(signed),
            nonzero: bits>0, ..Self::default()
        }
    }

    fn common(&self, other: &Self) -> Self {
        Self {
            parameter: self.parameter.filter(|p| Some(*p) == other.parameter),
            floor: self.lower().min(other.lower()),
            number: self.number.filter(|n| Some(*n)==other.number),
            ceiling: self.upper().zip(other.upper()).map(|(a, b)| a.max(b)),
            bits: self.bits.zip(other.bits).map(|(a,b)| a.max(b)),
            signed_bits: self.signed_bits.zip(other.signed_bits).map(|(a,b)| a.max(b)),
            nonzero: self.nonzero && other.nonzero,
            length: self.length.filter(|n| Some(*n)==other.length),
            nonempty: self.nonempty && other.nonempty,
            element: self.element.as_ref().zip(other.element.as_ref()).map(|(a,b)| Box::new(a.common(b))),
        }
    }

    fn fits(&self, slot: &Slot) -> bool {
        match slot {
            Slot::Bool | Slot::Address | Slot::String | Slot::Bytes => true,
            Slot::FixedBytes(n) => self.length==Some(*n),
            Slot::Uint(n) => *n==256 || self.bits.is_some_and(|bits| bits<=*n),
            Slot::Int(n) => *n==256 || self.signed_bits.is_some_and(|bits| bits<=*n)
                || self.bits.is_some_and(|bits| bits<*n),
            Slot::Array(elem,_) => self.element.as_ref().is_some_and(|f| f.fits(elem)),
            Slot::Tuple(_) => false,
        }
    }

    fn validated(&mut self, slot: &Slot) {
        match slot {
            Slot::Uint(n) => self.bits = Some(self.bits.unwrap_or(256).min(*n)),
            Slot::Int(n) => self.signed_bits = Some(self.signed_bits.unwrap_or(256).min(*n)),
            Slot::FixedBytes(n) => *self = Self::length(*n),
            _ => (),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Local(Local),
    Literal(u32),
}

fn key(v: &Value) -> Option<Key> {
    match &v.value {
        Expr::Local(id) => Some(Key::Local(*id)),
        Expr::Constant(data) => BigUint::from_bytes_be(data).to_u32().map(Key::Literal),
        _ => None,
    }
}

#[derive(Clone, Copy)]
enum Bound {
    Known(u32),
    Parameter(usize),
}

impl Bound {
    fn length(fact: &Fact) -> Option<Self> {
        fact.length.map(Self::Known).or_else(|| fact.parameter.map(Self::Parameter))
    }

    fn index(fact: &Fact) -> Self {
        fact.parameter.map(Self::Parameter).unwrap_or_else(|| Self::Known(fact.lower()))
    }
}

#[derive(Clone, Copy)]
enum FirstEffect {
    Pure,
    Barrier,
    Revert,
    Access { length: Bound, index: Bound },
}

impl FirstEffect {
    fn access(length: Option<Bound>, index: Bound) -> Self {
        match (length, index) {
            (None, _) => Self::Barrier,
            (Some(Bound::Known(0)), _) => Self::Revert,
            (Some(Bound::Known(n)), Bound::Known(i)) =>
                if i >= n { Self::Revert } else { Self::Barrier },
            (Some(length), index) => Self::Access { length, index },
        }
    }

    fn at_call(self, args: &[Fact]) -> Self {
        match self {
            Self::Access { length, index } => {
                let limit = match length {
                    Bound::Known(_) => Some(length),
                    Bound::Parameter(i) => Bound::length(&args[i]),
                };
                let start = match index {
                    Bound::Known(_) => index,
                    Bound::Parameter(i) => Bound::index(&args[i]),
                };
                Self::access(limit, start)
            }
            Self::Revert => Self::Revert,
            _ => Self::Barrier,
        }
    }
}

#[derive(Clone)]
struct State<'a> {
    facts: HashMap<Local,Fact>,
    indices: HashSet<(Local,Key)>,
    outside: HashSet<(Local,Key)>,
    slices: HashSet<(Local,Key,Key)>,
    summaries: &'a HashMap<FunctionId, FirstEffect>,
    entry: FirstEffect,
    current: FirstEffect,
}

impl<'a> State<'a> {
    fn new(summaries: &'a HashMap<FunctionId, FirstEffect>, params: &[Local]) -> Self {
        let facts = params.iter().enumerate().map(|(i, &id)| {
            (id, Fact { parameter: Some(i), ..Fact::default() })
        }).collect();
        Self {
            facts, summaries, entry: FirstEffect::Pure, current: FirstEffect::Pure,
            indices: HashSet::new(), outside: HashSet::new(), slices: HashSet::new(),
        }
    }

    fn observe(&mut self, event: FirstEffect) {
        if matches!(self.current, FirstEffect::Pure) { self.current = event; }
        if matches!(self.entry, FirstEffect::Pure) { self.entry = event; }
    }

    fn forget(&mut self, id: Local) {
        self.facts.remove(&id);
        let k = Key::Local(id);
        self.indices.retain(|&(a,i)| a!=id && i!=k);
        self.outside.retain(|&(a,i)| a!=id && i!=k);
        self.slices.retain(|&(a,i,n)| a!=id && i!=k && n!=k);
    }

    fn merge(&mut self, other: &Self) {
        self.facts.retain(|id,f| {
            let Some(g) = other.facts.get(id) else { return false };
            *f = f.common(g);
            true
        });
        self.indices.retain(|k| other.indices.contains(k));
        self.outside.retain(|k| other.outside.contains(k));
        self.slices.retain(|k| other.slices.contains(k));
    }

    fn refine(&mut self, condition: &Value, truth: bool) {
        use Token::*;
        if let Expr::Unary { op: Not, operand } = &condition.value {
            self.refine(operand, !truth);
            return;
        }
        let Expr::Binary { op,left,right,.. } = &condition.value else { return };
        if matches!((op,truth),(And,true)|(Or,false)) {
            self.refine(left,truth);
            self.refine(right,truth);
            return;
        }
        let equal = matches!((op,truth),(EqEq,true)|(NotEq,false));
        let unequal = matches!((op,truth),(EqEq,false)|(NotEq,true));
        let less = matches!((op,truth),(Lt,true)|(Ge,false));
        let greater = matches!((op,truth),(Gt,true)|(Le,false));
        let at_least = matches!((op,truth),(Ge,true)|(Lt,false));
        let at_most = matches!((op,truth),(Le,true)|(Gt,false));
        if let Some(Key::Literal(n)) = key(right) {
            if let Some(id) = local(left) {
                let fact = self.facts.entry(id).or_default();
                if n==0 && (unequal || greater || less) { fact.nonzero = true; }
                if left.ty == Ty::Uint && (at_least || greater || equal) {
                    fact.floor = fact.floor.max(n.saturating_add(u32::from(greater)));
                }
                if left.ty==Ty::Uint && less && n>0 {
                    let bits = 32-(n-1).leading_zeros();
                    fact.bits = Some(fact.bits.unwrap_or(256).min(bits));
                }
            }
            if let Expr::Call { target:Target::Builtin(Builtin::Len),args,.. } = &left.value
                && let Some(id) = local(&args[0])
            {
                let fact = self.facts.entry(id).or_default();
                if equal {
                    fact.length = Some(n);
                    fact.nonempty = n>0;
                } else if greater || (unequal && n==0) {
                    fact.nonempty = true;
                }
            }
        }
        for (index, limit, invalid) in [(left, right, at_least || greater || equal),
                                        (right, left, at_most || less || equal)] {
            if invalid && index.ty == Ty::Uint
                && let Expr::Call { target: Target::Builtin(Builtin::Len), args, .. } = &limit.value
                && let (Some(id), Some(i)) = (local(&args[0]), key(index))
            {
                self.outside.insert((id, i));
            }
        }
        let (index, limit) = if greater { (right, left) } else { (left, right) };
        if (less || greater) && index.ty==Ty::Uint
            && let Expr::Call { target:Target::Builtin(Builtin::Len),args,.. } = &limit.value
            && let (Some(id),Some(i)) = (local(&args[0]),key(index))
        {
            self.indices.insert((id,i));
        }
    }

    fn value(&mut self, v: &mut Value) -> Fact {
        use Token::*;
        if let Expr::Cast { value, .. } = &v.value
            && value.ty == Ty::Bytes
            && let Expr::Cast { value: original, .. } = &value.value
            && original.ty == v.ty && values::width(&v.ty).is_some()
        {
            *v = original.as_ref().clone();
        }
        let mut fact = match &mut v.value {
            Expr::Constant(data) => Fact::literal(&v.ty,data),
            Expr::Local(id) => self.facts.get(id).cloned().unwrap_or_default(),
            Expr::Array(items) => {
                let mut seq = Fact::length(items.len() as u32);
                seq.element = items.iter_mut().map(|x| self.value(x)).reduce(|a,b| a.common(&b)).map(Box::new);
                seq
            }
            Expr::Field { base,.. } => {
                self.value(base);
                Fact::default()
            }
            Expr::Index { base,index,check_bounds } => {
                let seq = self.value(base);
                let i = self.value(index);
                let known = seq.length.zip(i.upper()).is_some_and(|(n,k)| k<n);
                let pair = local(base).zip(key(index));
                let repeated = pair.is_some_and(|k| !self.indices.insert(k));
                *check_bounds = !(known || repeated);
                if *check_bounds {
                    let at_end = matches!(&index.value,
                        Expr::Call { target: Target::Builtin(Builtin::Len), args, .. }
                            if local(base).is_some() && local(base) == local(&args[0]));
                    let event = if at_end || pair.is_some_and(|k| self.outside.contains(&k))
                        || seq.length.is_some_and(|n| i.lower() >= n)
                    {
                        FirstEffect::Revert
                    } else {
                        FirstEffect::access(Bound::length(&seq), Bound::index(&i))
                    };
                    self.observe(event);
                }
                seq.element.map(|e| *e).unwrap_or_default()
            }
            Expr::Cast { value,check_width } => {
                let input = self.value(value);
                if v.ty==value.ty {
                    input
                } else if v.ty==Ty::Bytes {
                    Fact::length(values::width(&value.ty).unwrap())
                } else if value.ty==Ty::Bytes {
                    let width = values::width(&v.ty).unwrap();
                    *check_width = input.length != Some(width);
                    if let Some(id) = local(value) { self.facts.insert(id,Fact::length(width)); }
                    Fact::default()
                } else {
                    input
                }
            }
            Expr::Unary { operand,.. } => {
                self.value(operand);
                Fact::default()
            }
            Expr::Binary { op,left,right,check_divisor } => {
                let a = self.value(left);
                if matches!(op,And|Or) {
                    let mut rhs = self.clone();
                    rhs.refine(left,*op==And);
                    rhs.value(right);
                    if !matches!(rhs.current, FirstEffect::Pure) {
                        self.observe(FirstEffect::Barrier);
                    }
                    Fact::default()
                } else {
                    let b = self.value(right);
                    if matches!(op,Slash|Percent) {
                        *check_divisor = !b.nonzero;
                        if let Some(id) = local(right) {
                            self.facts.entry(id).or_default().nonzero = true;
                        }
                    }
                    if v.ty == Ty::Uint {
                        let scalar = a.scalar(left).binary(op, &b.scalar(right));
                        Fact {
                            number: scalar.number(), floor: scalar.lower(), ceiling: scalar.upper(),
                            bits: scalar.bits(), nonzero: scalar.nonzero(), ..Fact::default()
                        }
                    } else {
                        let mut out = Fact::default();
                        match op {
                            BitAnd => out.bits = a.bits.into_iter().chain(b.bits).min(),
                            BitOr => out.nonzero = a.nonzero || b.nonzero,
                            _ => (),
                        }
                        out
                    }
                }
            }
            Expr::Call { target,args,checks } => {
                let facts: Vec<_> = args.iter_mut().map(|a| self.value(a)).collect();
                if let Target::Function(id) = target && let Some(first) = self.summaries.get(id) {
                    self.observe(first.at_call(&facts));
                }
                self.call(target,args,&facts,checks)
            }
        };
        if matches!(self.current, FirstEffect::Pure) && !analysis::discardable_op(&v.value, |_| false) {
            self.observe(FirstEffect::Barrier);
        }
        match &v.ty {
            Ty::Bool => fact = Fact { bits:Some(1), ..Fact::default() },
            Ty::Address => fact.bits = Some(160),
            Ty::Array(_,Some(n)) => {
                fact.length = u32::try_from(*n).ok();
                fact.nonempty = *n>0;
            }
            _ => (),
        }
        fact
    }

    fn call(&mut self, target: &Target, args: &[Value], facts: &[Fact], checks: &mut Checks) -> Fact {
        use Builtin::*;
        match target {
            Target::Encode { slots,selector } => {
                *checks = Checks::Encoding(facts.iter().zip(slots).map(|(f,s)| f.fits(s)).collect());
                for (arg,slot) in args.iter().zip(slots) {
                    if let Some(id) = local(arg) { self.facts.entry(id).or_default().validated(slot); }
                }
                if slots.iter().all(|slot| matches!(slot,Slot::Bool | Slot::Address |
                    Slot::Uint(_) | Slot::Int(_) | Slot::FixedBytes(_)))
                {
                    return Fact::length(slots.len() as u32*32 + if selector.is_some() {4} else {0});
                }
            }
            Target::Decode { slots,.. } if slots.len()==1 => {
                let mut fact = Fact::default();
                fact.validated(&slots[0]);
                return fact;
            }
            Target::Builtin(name) => match name {
                Keccak | BlockHash | ExtCodeHash => return Fact::length(32),
                Len => return facts[0].length.map(Fact::number).unwrap_or_default(),
                Concat => {
                    if let Some(n) = facts[0].length.zip(facts[1].length).and_then(|(a,b)| a.checked_add(b)) {
                        return Fact::length(n);
                    }
                }
                Slice => {
                    let known = facts[1].upper().zip(facts[2].upper())
                        .and_then(|(start,n)| start.checked_add(n))
                        .zip(facts[0].length).is_some_and(|(end,n)| end<=n);
                    let repeated = match (local(&args[0]),key(&args[1]),key(&args[2])) {
                        (Some(id),Some(i),Some(n)) => !self.slices.insert((id,i,n)),
                        _ => false,
                    };
                    if known || repeated { *checks = Checks::Proven; }
                    return facts[2].number.map(Fact::length).unwrap_or_default();
                }
                Push | Pop => {
                    if *name==Pop && facts[0].nonempty { *checks = Checks::Proven; }
                    if let Some(id) = root(&args[0]) {
                        self.forget(id);
                        if local(&args[0]).is_some() {
                            let length = facts[0].length.and_then(|n| {
                                if *name==Push { n.checked_add(1) } else { n.checked_sub(1) }
                            });
                            let mut seq = length.map(Fact::length).unwrap_or_default();
                            seq.nonempty |= *name==Push;
                            self.facts.insert(id,seq);
                        }
                    }
                }
                Create2 if facts[0].length==Some(32) => *checks = Checks::Proven,
                ExtCodeCopy => return facts[2].number.map(Fact::length).unwrap_or_default(),
                _ => (),
            },
            _ => (),
        }
        Fact::default()
    }

    fn block(&mut self, body: &mut Block) -> bool {
        for (i, stmt) in body.iter_mut().enumerate() {
            if !self.statement(stmt) {
                if matches!(stmt, Stmt::Revert(None)) { body.truncate(i + 1); }
                return false;
            }
        }
        true
    }

    fn statement(&mut self, stmt: &mut Stmt) -> bool {
        self.current = FirstEffect::Pure;
        let mut falls = true;
        match stmt {
            Stmt::Decl { binding,value } => {
                let fact = self.value(value);
                self.facts.insert(*binding,fact);
            }
            Stmt::TupleDecl { bindings,value } => {
                self.value(value);
                if let Expr::Call { target:Target::Decode { slots,.. },.. } = &value.value {
                    for (&id,slot) in bindings.iter().zip(slots) {
                        self.facts.entry(id).or_default().validated(slot);
                    }
                }
            }
            Stmt::Assign { target,value } => {
                self.value(target);
                let fact = self.value(value);
                if let Some(id) = root(target) {
                    self.forget(id);
                    if local(target).is_some() { self.facts.insert(id,fact); }
                }
            }
            Stmt::Expr(value) => { self.value(value); }
            Stmt::Block(body) => return self.block(body),
            Stmt::If { condition,then_body,else_branch } => {
                self.value(condition);
                if matches!(self.current, FirstEffect::Revert) {
                    *stmt = Stmt::Revert(None);
                    return false;
                }
                self.observe(FirstEffect::Barrier);
                let mut other = self.clone();
                self.refine(condition,true);
                other.refine(condition,false);
                let yes = self.block(then_body);
                let no = else_branch.as_deref_mut().is_none_or(|stmt| other.statement(stmt));
                match (yes,no) {
                    (true,true) => self.merge(&other),
                    (false,true) => *self = other,
                    (false,false) => return false,
                    _ => (),
                }
                return true;
            }
            Stmt::While(body) => {
                self.observe(FirstEffect::Barrier);
                for id in analysis::writes(body) { self.forget(id); }
                self.clone().block(body);
            }
            Stmt::Return(values) => {
                for v in values { self.value(v); }
                falls = false;
            }
            Stmt::Halt(value) | Stmt::Revert(value) => {
                if let Some(v) = value { self.value(v); }
                falls = false;
            }
            Stmt::Break | Stmt::Continue => return false,
            Stmt::Reserve(_) => (),
        }
        if matches!(self.current, FirstEffect::Revert) {
            *stmt = Stmt::Revert(None);
            return false;
        }
        falls
    }
}

pub(super) fn eliminate(program: &mut Program) {
    let positions: HashMap<_, _> = program.functions.iter().enumerate().map(|(i, f)| (f.id, i)).collect();
    let mut pending: Vec<_> = (0..program.functions.len()).map(|i| (i, false)).collect();
    let mut visited = HashSet::new();
    let mut summaries = HashMap::new();
    while let Some((i, ready)) = pending.pop() {
        let function = &mut program.functions[i];
        if ready {
            let mut state = State::new(&summaries, &function.params);
            state.block(&mut function.body);
            let first = state.entry;
            summaries.insert(function.id, first);
        } else if visited.insert(i) {
            pending.push((i, true));
            for stmt in &mut function.body {
                analysis::values_mut(stmt, &mut |value| analysis::visit(value, &mut |expr| {
                    if let Expr::Call { target: Target::Function(id), .. } = expr {
                        pending.push((positions[id], false));
                    }
                }));
            }
        }
    }
    State::new(&summaries, &[]).block(&mut program.body);
}
