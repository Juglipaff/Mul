use super::*;
use analysis::{discardable, local};
use num_bigint::BigUint;
use num_traits::{One, ToPrimitive, Zero};

fn mask(bits: u32) -> BigUint {
    (BigUint::one() << bits.min(256)) - 1u32
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Scalar {
    low: BigUint,
    high: BigUint,
    ones: BigUint,
    possible: BigUint,
}

impl Default for Scalar {
    fn default() -> Self {
        Self::known_bits(BigUint::zero(), mask(256))
    }
}

impl Scalar {
    fn known_bits(ones: BigUint, possible: BigUint) -> Self {
        Self { low: ones.clone(), high: possible.clone(), ones, possible }
    }

    fn exact(n: BigUint) -> Self {
        Self::known_bits(n.clone(), n)
    }

    fn interval(low: BigUint, high: BigUint) -> Self {
        if low > high { return Self::default(); }
        if low == high { return Self::exact(low); }
        let varying = mask((&low ^ &high).bits() as u32);
        let ones = &low ^ (&low & &varying);
        let possible = &high | varying;
        Self { low, high, ones, possible }
    }

    fn modular(low: BigUint, high: BigUint) -> Self {
        if high.bits() <= 256 { return Self::interval(low, high); }
        if (&low >> 256usize) != (&high >> 256usize) { return Self::default(); }
        let word = mask(256);
        Self::interval(low & &word, high & word)
    }

    pub(super) fn from_parts(number: Option<u32>, bits: Option<u32>, nonzero: bool) -> Self {
        if let Some(n) = number { return Self::exact(n.into()); }
        let high = mask(bits.unwrap_or(256));
        if nonzero { Self::interval(BigUint::one(), high) }
        else { Self::known_bits(BigUint::zero(), high) }
    }

    pub(super) fn literal(data: &[u8]) -> Self {
        if data.len() > 32 { return Self::default(); }
        Self::exact(BigUint::from_bytes_be(data))
    }

    fn constant(&self) -> Option<&BigUint> {
        (self.low == self.high).then_some(&self.low)
    }

    pub(super) fn number(&self) -> Option<u32> {
        self.constant()?.to_u32()
    }

    pub(super) fn lower(&self) -> u32 {
        self.low.to_u32().unwrap_or(u32::MAX)
    }

    pub(super) fn upper(&self) -> Option<u32> {
        self.high.to_u32()
    }

    pub(super) fn bits(&self) -> Option<u32> {
        let bits = self.high.bits() as u32;
        (bits < 256).then_some(bits)
    }

    pub(super) fn nonzero(&self) -> bool {
        !self.low.is_zero()
    }

    fn join(&mut self, other: &Self) {
        if self.low > other.low { self.low.clone_from(&other.low); }
        if self.high < other.high { self.high.clone_from(&other.high); }
        self.ones &= &other.ones;
        self.possible |= &other.possible;
    }

    fn narrow(&mut self, low: BigUint, high: BigUint) {
        let low = self.low.clone().max(low);
        let high = self.high.clone().min(high);
        if low > high { return; }
        let range = Self::interval(low, high);
        self.low = range.low;
        self.high = range.high;
        self.ones |= range.ones;
        self.possible &= range.possible;
    }

    fn compare(&self, op: &Token, other: &Self) -> Self {
        use Token::*;
        let result = match op {
            EqEq | NotEq if self.high < other.low || other.high < self.low
                || (&self.ones & &other.possible) != self.ones
                || (&other.ones & &self.possible) != other.ones => *op == NotEq,
            EqEq | NotEq if self.constant().is_some() && other.constant().is_some() => *op == EqEq,
            Lt | Ge if self.high < other.low => *op == Lt,
            Lt | Ge if self.low >= other.high => *op == Ge,
            Gt | Le if self.low > other.high => *op == Gt,
            Gt | Le if self.high <= other.low => *op == Le,
            _ => return Self::from_parts(None, Some(1), false),
        };
        Self::exact(u32::from(result).into())
    }

    pub(super) fn binary(&self, op: &Token, other: &Self) -> Self {
        use Token::*;
        match op {
            EqEq | NotEq | Lt | Le | Gt | Ge => self.compare(op, other),
            Plus => Self::modular(&self.low + &other.low, &self.high + &other.high),
            Star => Self::modular(&self.low * &other.low, &self.high * &other.high),
            Minus if self.low >= other.high =>
                Self::interval(&self.low - &other.high, &self.high - &other.low),
            Minus if self.high < other.low => {
                let modulus = BigUint::one() << 256usize;
                Self::interval(&modulus + &self.low - &other.high, modulus + &self.high - &other.low)
            }
            Slash if other.nonzero() =>
                Self::interval(&self.low / &other.high, &self.high / &other.low),
            Percent if other.nonzero() => {
                if let Some(n) = self.constant().zip(other.constant()).map(|(a, b)| a % b) {
                    return Self::exact(n);
                }
                Self::interval(BigUint::zero(), self.high.clone().min(&other.high - 1u32))
            }
            BitAnd | And => Self::known_bits(&self.ones & &other.ones, &self.possible & &other.possible),
            BitOr | Or => Self::known_bits(&self.ones | &other.ones, &self.possible | &other.possible),
            BitXor => {
                let word = mask(256);
                let ones = (&self.ones & (&word ^ &other.possible)) | (&other.ones & (&word ^ &self.possible));
                let possible = (&self.possible & (&word ^ &other.ones)) | (&other.possible & (&word ^ &self.ones));
                Self::known_bits(ones, possible)
            }
            Shl | Shr if let Some(count) = other.constant() => {
                let amount = count.to_u32_digits().first().copied().unwrap_or(0) & 255;
                if *op == Shl {
                    let word = mask(256);
                    Self::known_bits((&self.ones << amount) & &word, (&self.possible << amount) & word)
                } else {
                    Self {
                        low: &self.low >> amount, high: &self.high >> amount,
                        ones: &self.ones >> amount, possible: &self.possible >> amount,
                    }
                }
            }
            _ => Self::default(),
        }
    }
}

#[derive(Clone, Default)]
struct State {
    values: HashMap<Local, Scalar>,
    propagated: analysis::Live,
}

pub(super) fn unsigned_bound(value: &Value) -> Option<u32> {
    if value.ty != Ty::Uint { return None; }
    State::default().infer(value).upper()
}

impl State {
    fn infer(&self, value: &Value) -> Scalar {
        if !matches!(value.ty, Ty::Uint | Ty::Bool) { return Scalar::default(); }
        match &value.value {
            Expr::Constant(bytes) => Scalar::literal(bytes),
            Expr::Local(id) => self.values.get(id).cloned().unwrap_or_default(),
            Expr::Binary { op, left, right, .. } if matches!(left.ty, Ty::Uint | Ty::Bool) =>
                self.infer(left).binary(op, &self.infer(right)),
            Expr::Unary { op: Token::BitNot | Token::Not, operand } => {
                let width = if value.ty == Ty::Bool { 1 } else { 256 };
                self.infer(operand).binary(&Token::BitXor, &Scalar::exact(mask(width)))
            }
            Expr::Cast { value: inner, .. } if inner.ty == Ty::Bool && value.ty == Ty::Uint =>
                Scalar::from_parts(None, Some(1), false),
            _ if value.ty == Ty::Bool => Scalar::from_parts(None, Some(1), false),
            _ => Scalar::default(),
        }
    }

    fn fold(&self, value: &mut Value) -> bool {
        if !matches!(value.ty, Ty::Uint | Ty::Bool) { return false; }
        let changed = match &mut value.value {
            Expr::Local(id) => self.propagated.contains(id),
            Expr::Binary { left, right, .. } => self.fold(left) | self.fold(right),
            Expr::Unary { operand, .. } => self.fold(operand),
            _ => false,
        };
        if changed && let Some(n) = self.infer(value).constant()
            && discardable(value, &Default::default())
        {
            let len = if value.ty == Ty::Bool { 1 } else { 32 };
            let raw = n.to_bytes_be();
            if raw.len() <= len {
                let mut bytes = vec![0; len];
                bytes[len - raw.len()..].copy_from_slice(&raw);
                value.value = Expr::Constant(bytes);
            }
        }
        changed
    }

    fn bind(&mut self, id: Local, value: &mut Value, in_arm: bool) {
        let changed = self.fold(value);
        let fact = self.infer(value);
        self.propagated.remove(&id);
        if (in_arm || changed) && fact.constant().is_some() {
            self.propagated.insert(id);
        }
        if fact.bits().is_some() || fact.nonzero() || !fact.ones.is_zero() || fact.possible != mask(256) {
            self.values.insert(id, fact);
        } else {
            self.values.remove(&id);
        }
    }

    fn join(&mut self, other: &Self) {
        self.values.retain(|id, fact| {
            let Some(right) = other.values.get(id) else { return false };
            fact.join(right);
            true
        });
        self.propagated.extend(&other.propagated);
        self.propagated.retain(|id| self.values.get(id).is_some_and(|v| v.constant().is_some()));
    }

    fn assume(&mut self, condition: &Value, truth: bool) {
        use Token::*;
        if let Expr::Unary { op: Not, operand } = &condition.value {
            return self.assume(operand, !truth);
        }
        let Expr::Binary { op, left, right, .. } = &condition.value else { return };
        if matches!((op, truth), (And, true) | (Or, false)) {
            self.assume(left, truth);
            self.assume(right, truth);
            return;
        }
        if left.ty != Ty::Uint { return; }
        let Some(id) = local(left) else { return };
        let other = self.infer(right);
        let Some(n) = other.constant() else { return };
        let zero = BigUint::zero();
        let max = mask(256);
        let (low, high) = match (op, truth) {
            (EqEq, true) | (NotEq, false) => (n.clone(), n.clone()),
            (EqEq, false) | (NotEq, true) if n.is_zero() => (BigUint::one(), max),
            (Lt, true) | (Ge, false) if !n.is_zero() => (zero, n - 1u32),
            (Le, true) | (Gt, false) => (zero, n.clone()),
            (Gt, true) | (Le, false) if *n != max => (n + 1u32, max),
            (Ge, true) | (Lt, false) => (n.clone(), max),
            _ => return,
        };
        self.values.entry(id).or_default().narrow(low, high);
    }

    fn block(&mut self, body: &mut Block, in_arm: bool) -> bool {
        let mut reaches = true;
        for mut stmt in std::mem::take(body) {
            let branch = matches!(stmt, Stmt::If { .. });
            if reaches { reaches = self.statement(&mut stmt, in_arm); }
            if branch && let Stmt::Assign { target, value } = &stmt
                && let Some(Stmt::Decl { binding, value: init }) = body.last_mut()
                && local(target) == Some(*binding) && !analysis::references(value, *binding)
                && discardable(init, &Default::default())
            {
                *init = value.clone();
                continue;
            }
            if !matches!(&stmt, Stmt::Block(b) if b.is_empty()) {
                body.push(stmt);
            }
        }
        reaches
    }

    fn statement(&mut self, stmt: &mut Stmt, in_arm: bool) -> bool {
        match stmt {
            Stmt::Decl { binding, value } => self.bind(*binding, value, false),
            Stmt::Assign { target, value } => {
                if let Some(id) = local(target) { self.bind(id, value, in_arm); }
            }
            Stmt::Block(body) => return self.block(body, in_arm),
            Stmt::If { condition, then_body, else_branch } => {
                if let Some(truth) = self.infer(condition).number()
                    && discardable(condition, &Default::default())
                {
                    *stmt = if truth != 0 {
                        Stmt::Block(std::mem::take(then_body))
                    } else {
                        else_branch.take().map_or_else(|| Stmt::Block(Vec::new()), |other| *other)
                    };
                    return self.statement(stmt, in_arm);
                }
                let mut other = self.clone();
                self.assume(condition, true);
                other.assume(condition, false);
                let yes = self.block(then_body, true);
                let no = else_branch.as_deref_mut().is_none_or(|s| other.statement(s, true));
                if yes && no {
                    self.join(&other);
                    if let Some(common) = same_assignment(condition, then_body, else_branch.as_deref()) {
                        *stmt = common;
                    }
                } else if no {
                    *self = other;
                }
                return yes || no;
            }
            Stmt::While(body) => {
                for id in analysis::writes(body) {
                    self.values.remove(&id);
                    self.propagated.remove(&id);
                }
                self.clone().block(body, false);
            }
            Stmt::Return(values) => {
                for value in values { self.fold(value); }
                return false;
            }
            Stmt::Halt(value) | Stmt::Revert(value) => {
                if let Some(v) = value { self.fold(v); }
                return false;
            }
            Stmt::Break | Stmt::Continue => return false,
            Stmt::Reserve(_) | Stmt::Expr(_) | Stmt::TupleDecl { .. } => (),
        }
        true
    }
}

fn masked_remainder(a: &Value, b: &Value) -> bool {
    let Expr::Binary { op: Token::BitAnd, left, right, .. } = &a.value else { return false };
    let Expr::Binary { op: Token::Percent, left: input, right: modulus, .. } = &b.value else { return false };
    let (Expr::Constant(bits), Expr::Constant(divisor)) = (&right.value, &modulus.value) else { return false };
    let divisor = BigUint::from_bytes_be(divisor);
    let bits = BigUint::from_bytes_be(bits);
    &bits + 1u32 == divisor && (&bits & &divisor).is_zero() && dce::same_scalar(left, input)
}

fn same_assignment(condition: &Value, yes: &[Stmt], no: Option<&Stmt>) -> Option<Stmt> {
    let Stmt::Block(no) = no? else { return None };
    let ([first @ Stmt::Assign { target: a, value: x }], [second @ Stmt::Assign { target: b, value: y }])
        = (yes, no.as_slice()) else { return None };
    if x.ty != Ty::Uint || local(a).is_none() || local(a) != local(b)
        || !discardable(condition, &Default::default()) { return None; }
    if dce::same_scalar(x, y) || masked_remainder(x, y) {
        Some(first.clone())
    } else if masked_remainder(y, x) {
        Some(second.clone())
    } else {
        None
    }
}

pub(super) fn simplify(program: &mut Program) {
    State::default().block(&mut program.body, false);
    for function in &mut program.functions {
        State::default().block(&mut function.body, false);
    }
}
