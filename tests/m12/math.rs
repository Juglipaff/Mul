use super::*;

#[derive(Clone,Copy,Debug)]
enum Op { Add, Sub, Mul }

fn arithmetic(c: &Chain, op: Op, x: Uint, y: Uint) {
    let (name,reason,(result,overflow)) = match op {
        Op::Add => ("safeAdd","add",x.overflowing_add(y)),
        Op::Sub => ("safeSub","sub",x.overflowing_sub(y)),
        Op::Mul => ("safeMul","mul",x.overflowing_mul(y)),
    };
    let source = format!("import math from 'lib/safe.mul';halt math.{name}({x},{y});");
    if overflow {
        c.revert(&source,&bytes(reason.as_bytes()));
    } else {
        c.success(&source,&encode(&[Token::Uint(result)]));
    }
}

#[test]
fn checked_add_accepts_max_and_rejects_next_value() {
    scenario(|c| {
        arithmetic(c,Op::Add,Uint::MAX-Uint::one(),Uint::one());
        arithmetic(c,Op::Add,Uint::MAX,Uint::one());
    });
}

#[test]
fn checked_sub_accepts_equality_and_rejects_underflow() {
    scenario(|c| {
        arithmetic(c,Op::Sub,Uint::MAX,Uint::MAX);
        arithmetic(c,Op::Sub,Uint::zero(),Uint::one());
    });
}

#[test]
fn checked_mul_handles_zero_high_bit_and_wrap_to_zero() {
    scenario(|c| {
        arithmetic(c,Op::Mul,Uint::zero(),Uint::MAX);
        arithmetic(c,Op::Mul,Uint::MAX,Uint::zero());
        arithmetic(c,Op::Mul,Uint::one()<<255,Uint::one());
        arithmetic(c,Op::Mul,Uint::one()<<128,Uint::one()<<128);
    });
}

#[test]
fn arithmetic_failure_reverts_preceding_module_side_effect() {
    scenario(|c| {
        c.mint(&c.token,&c.vm,8);
        let source = format!("import p from 'lib/payments.mul';import m from 'lib/safe.mul';
            uint left=p.pay($TOKEN,p.Payment($TO,3));halt m.safeAdd(left,{});",Uint::MAX);
        c.revert(&source,&bytes(b"add"));
        c.balance(&c.token,&c.vm,8);
        c.balance(&c.token,&c.recipient,0);
    });
}

fn operand() -> impl Strategy<Value=Uint> {
    prop_oneof![
        any::<[u8;32]>().prop_map(|n| Uint::from_big_endian(&n)),
        any::<u128>().prop_map(Uint::from),
        prop::sample::select(vec![Uint::zero(),Uint::one(),Uint::MAX,Uint::one()<<255]),
    ]
}

proptest! {
    #![proptest_config(cases())]
    #[test]
    fn generated_additions_match_checked_uint256(a in operand(), b in operand()) {
        scenario(|c| arithmetic(c,Op::Add,a,b));
    }
    #[test]
    fn generated_subtractions_match_checked_uint256(a in operand(), b in operand()) {
        scenario(|c| arithmetic(c,Op::Sub,a,b));
    }
    #[test]
    fn generated_products_match_checked_uint256(a in operand(), b in operand()) {
        scenario(|c| arithmetic(c,Op::Mul,a,b));
    }
}
