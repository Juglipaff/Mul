use super::{Token, Ty};
use anyhow::{Result, bail};

pub(super) const PUSH: u8 = 0x00;
pub(super) const JUMPI: u8 = 0x01;
pub(super) const RETURN: u8 = 0x02;
pub(super) const REVERT: u8 = 0x03;
pub(super) const PC: u8 = 0x04;
pub(super) const CALL: u8 = 0x05;
pub(super) const CREATE: u8 = 0x06;
pub(super) const CREATE2: u8 = 0x07;
pub(super) const DUP: u8 = 0x08;
pub(super) const SWAP: u8 = 0x09;
pub(super) const POP: u8 = 0x0a;
pub(super) const BLOCKHASH: u8 = 0x0b;
pub(super) const COINBASE: u8 = 0x0c;
pub(super) const BASEFEE: u8 = 0x0d;
pub(super) const PREVRANDAO: u8 = 0x0e;
pub(super) const CHAINID: u8 = 0x0f;
pub(super) const GASLIMIT: u8 = 0x10;
pub(super) const NUMBER: u8 = 0x11;
pub(super) const TIMESTAMP: u8 = 0x12;
pub(super) const GAS: u8 = 0x13;
pub(super) const ADDRESS: u8 = 0x14;
pub(super) const CALLER: u8 = 0x15;
pub(super) const CALLVALUE: u8 = 0x16;
pub(super) const GASPRICE: u8 = 0x17;
pub(super) const ORIGIN: u8 = 0x18;
pub(super) const BALANCE: u8 = 0x19;
pub(super) const EXTCODESIZE: u8 = 0x1a;
pub(super) const EXTCODECOPY: u8 = 0x1b;
pub(super) const EXTCODEHASH: u8 = 0x1c;
pub(super) const SHA3: u8 = 0x1d;
pub(super) const ADD: u8 = 0x1e;
pub(super) const SUB: u8 = 0x1f;
pub(super) const MUL: u8 = 0x20;
pub(super) const DIV: u8 = 0x21;
pub(super) const SDIV: u8 = 0x22;
pub(super) const MOD: u8 = 0x23;
pub(super) const SMOD: u8 = 0x24;
pub(super) const EXP: u8 = 0x25;
pub(super) const ADDMOD: u8 = 0x26;
pub(super) const MULMOD: u8 = 0x27;
pub(super) const EQ: u8 = 0x28;
pub(super) const GT: u8 = 0x29;
pub(super) const SGT: u8 = 0x2a;
pub(super) const LT: u8 = 0x2b;
pub(super) const SLT: u8 = 0x2c;
pub(super) const NOT: u8 = 0x2d;
pub(super) const AND: u8 = 0x2e;
pub(super) const OR: u8 = 0x2f;
pub(super) const XOR: u8 = 0x30;
pub(super) const SHL: u8 = 0x31;
pub(super) const SHR: u8 = 0x32;
pub(super) const SAR: u8 = 0x33;

pub(super) fn builtin(name: crate::ir::Builtin) -> Option<u8> {
    use crate::ir::Builtin::*;
    Some(match name {
        BlockHash => BLOCKHASH,
        Coinbase => COINBASE,
        BaseFee => BASEFEE,
        PrevRandao => PREVRANDAO,
        ChainId => CHAINID,
        GasLimit => GASLIMIT,
        Number => NUMBER,
        Timestamp => TIMESTAMP,
        Gas => GAS,
        SelfAddress => ADDRESS,
        Caller => CALLER,
        CallValue => CALLVALUE,
        GasPrice => GASPRICE,
        Origin => ORIGIN,
        Balance => BALANCE,
        ExtCodeSize => EXTCODESIZE,
        ExtCodeHash => EXTCODEHASH,
        _ => return None,
    })
}

pub(super) fn binary(op: &Token, input: &Ty) -> Result<u8> {
    use Token::*;
    let signed = *input == Ty::Sint;
    Ok(match op {
        Plus => ADD, Minus => SUB, Star => MUL, Power => EXP,
        Slash => if signed { SDIV } else { DIV },
        Percent => if signed { SMOD } else { MOD },
        EqEq | NotEq => EQ,
        Gt | Le => if signed { SGT } else { GT },
        Lt | Ge => if signed { SLT } else { LT },
        BitAnd => AND, BitOr => OR, BitXor => XOR,
        Shl => SHL, Shr if signed => SAR, Shr => SHR,
        _ => bail!("unsupported operator {op:?}"),
    })
}
