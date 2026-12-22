use super::*;
use analysis::{local, root};
use crate::abi::Slot;
use crate::ir::Builtin;
use facts::Scalar;
use num_bigint::BigUint;
use num_traits::ToPrimitive;
use std::collections::HashSet;

#[derive(Clone, Default, PartialEq)]
struct Fact {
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
            number: value.to_u32(), bits: Some(bits), signed_bits: Some(signed),
            nonzero: bits>0, ..Self::default()
        }
    }

    fn common(&self, other: &Self) -> Self {
        Self {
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

#[derive(Clone, Default)]
struct State {
    facts: HashMap<Local,Fact>,
    indices: HashSet<(Local,Key)>,
    slices: HashSet<(Local,Key,Key)>,
}

impl State {
    fn forget(&mut self, id: Local) {
        self.facts.remove(&id);
        let k = Key::Local(id);
        self.indices.retain(|&(a,i)| a!=id && i!=k);
        self.slices.retain(|&(a,i,n)| a!=id && i!=k && n!=k);
    }

    fn merge(&mut self, other: &Self) {
        self.facts.retain(|id,f| {
            let Some(g) = other.facts.get(id) else { return false };
            *f = f.common(g);
            true
        });
        self.indices.retain(|k| other.indices.contains(k));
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
        if let Some(Key::Literal(n)) = key(right) {
            if let Some(id) = local(left) {
                let fact = self.facts.entry(id).or_default();
                if n==0 && (unequal || greater || less) { fact.nonzero = true; }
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
                let repeated = local(base).zip(key(index)).is_some_and(|k| !self.indices.insert(k));
                *check_bounds = !(known || repeated);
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
                            number: scalar.number(), ceiling: scalar.upper(),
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
                self.call(target,args,&facts,checks)
            }
        };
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
        body.iter_mut().all(|stmt| self.statement(stmt))
    }

    fn statement(&mut self, stmt: &mut Stmt) -> bool {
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
            }
            Stmt::While(body) => {
                for id in analysis::writes(body) { self.forget(id); }
                self.clone().block(body);
            }
            Stmt::Return(values) => {
                for v in values { self.value(v); }
                return false;
            }
            Stmt::Halt(value) | Stmt::Revert(value) => {
                if let Some(v) = value { self.value(v); }
                return false;
            }
            Stmt::Break | Stmt::Continue => return false,
            Stmt::Reserve(_) => (),
        }
        true
    }
}

pub(super) fn eliminate(program: &mut Program) {
    State::default().block(&mut program.body);
    for function in &mut program.functions {
        State::default().block(&mut function.body);
    }
}
