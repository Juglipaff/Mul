use super::*;
use num_bigint::{BigInt, Sign};
use num_traits::{One, Zero};
use Token::*;

fn modulus() -> BigInt {
    BigInt::one() << 256usize
}

pub(super) fn word(value: impl Into<BigInt>) -> Vec<u8> {
    let n = value.into() & (modulus() - 1u8);
    let bytes = n.to_bytes_be().1;
    let mut result = vec![0; 32];
    result[32 - bytes.len()..].copy_from_slice(&bytes);
    result
}

pub(super) fn literal(text: &str, ty: Ty, negative: bool) -> Option<Fact> {
    let magnitude = text.parse::<BigInt>().ok()?;
    let limit = if ty == Ty::Sint { modulus() >> 1usize } else { modulus() };
    if magnitude > limit || magnitude == limit && !negative {
        return None;
    }
    Some(Fact::known(ty, word(if negative { -magnitude } else { magnitude })))
}

pub(super) fn cast(source: &Fact, target: &Ty) -> Option<Vec<u8>> {
    let data = source.constant.as_ref()?;
    if source.ty == Ty::Bytes {
        let width = match target {
            Ty::Uint | Ty::Sint => 32,
            Ty::Address => 20,
            Ty::Bool => 1,
            _ => return None,
        };
        if data.len() != width {
            return None;
        }
    }
    match target {
        Ty::Bool => Some(vec![data.iter().any(|&b| b != 0) as u8]),
        Ty::Uint | Ty::Sint => Some(word(BigInt::from_bytes_be(Sign::Plus, data))),
        Ty::Bytes | Ty::Address => Some(data.clone()),
        _ => None,
    }
}

fn number(fact: &Fact) -> Option<BigInt> {
    let bytes = fact.constant.as_ref()?;
    Some(if fact.ty == Ty::Sint {
        BigInt::from_signed_bytes_be(bytes)
    } else {
        BigInt::from_bytes_be(Sign::Plus, bytes)
    })
}

pub(super) fn unary(op: &Token, input: &Fact) -> Option<Vec<u8>> {
    let n = number(input)?;
    if input.ty == Ty::Bool {
        return Some(vec![n.is_zero() as u8]);
    }
    Some(word(if *op == Minus { -n } else { !n }))
}

pub(super) fn binary(op: &Token, lhs: &Fact, rhs: &Fact) -> Option<Vec<u8>> {
    let left = lhs.constant.as_ref()?;
    if *op == And && left == &[0] || *op == Or && left == &[1] {
        return Some(left.clone());
    }
    let right = rhs.constant.as_ref()?;
    if matches!(op, EqEq | NotEq) {
        return Some(vec![((left == right) == (*op == EqEq)) as u8]);
    }
    let a = number(lhs)?;
    let b = number(rhs)?;
    let result = match op {
        Plus => a + b,
        Minus => a - b,
        Star => a * b,
        Slash if !b.is_zero() => a / b,
        Percent if !b.is_zero() => a % b,
        Power => a.modpow(&BigInt::from_bytes_be(Sign::Plus, right), &modulus()),
        BitAnd | And => a & b,
        BitOr | Or => a | b,
        BitXor => a ^ b,
        Shl => a << usize::from(*right.last()?),
        Shr => a >> usize::from(*right.last()?),
        Lt => return Some(vec![(a < b) as u8]),
        Le => return Some(vec![(a <= b) as u8]),
        Gt => return Some(vec![(a > b) as u8]),
        Ge => return Some(vec![(a >= b) as u8]),
        _ => return None,
    };
    if lhs.ty == Ty::Bool {
        Some(vec![(!result.is_zero()) as u8])
    } else {
        Some(word(result))
    }
}
