use super::opcode::*;
use anyhow::{Context, Result, bail, ensure};

fn word(data: &[u8]) -> usize {
    u32::from_be_bytes(data.try_into().expect("four-byte V1 word")) as usize
}

fn stack_effect(op: u8, literal: &[u8]) -> (usize, Option<usize>) {
    match op {
        JUMPI => (5, None),
        RETURN | REVERT => (8, None),
        PC => (0, Some(4)),
        CALL => (56, None),
        CREATE => (36, None),
        CREATE2 => (68, None),
        DUP if literal.len() >= 4 => (8, Some(word(&literal[literal.len()-4..]))),
        DUP | POP => (8, None),
        SWAP => (8, Some(0)),
        BLOCKHASH => (32, Some(32)),
        COINBASE | ADDRESS | CALLER | ORIGIN => (0, Some(20)),
        BASEFEE..=GAS | CALLVALUE | GASPRICE => (0, Some(32)),
        BALANCE | EXTCODESIZE | EXTCODEHASH => (20, Some(32)),
        EXTCODECOPY => (28, None),
        SHA3 => (8, Some(32)),
        ADDMOD | MULMOD => (96, Some(32)),
        EQ..=SLT => (64, Some(1)),
        NOT => (32, Some(32)),
        _ => (64, Some(32)),
    }
}

pub(super) fn validate(code: &[u8]) -> Result<()> {
    let mut starts = vec![false; code.len()];
    let mut targets = Vec::new();
    let mut height = Some(0usize);
    let mut literal: &[u8] = &[];
    let mut pc = 0;
    while pc < code.len() {
        let at = pc;
        starts[at] = true;
        let op = code[pc];
        pc += 1;
        if op == PUSH {
            let header = code.get(pc..pc+4).with_context(|| format!("truncated PUSH header at {at}"))?;
            pc += 4;
            let end = pc.checked_add(word(header)).context("PUSH length overflow")?;
            literal = code.get(pc..end).with_context(|| format!("truncated PUSH payload at {at}"))?;
            pc = end;
            height = height.and_then(|n| n.checked_add(literal.len()));
            continue;
        }
        if op > SAR { bail!("invalid opcode {op:#x} at {at}"); }
        if op == JUMPI && literal.len() >= 4 {
            targets.push((at, word(&literal[literal.len()-4..])));
        }
        if let Some(n) = height {
            let (need, output) = stack_effect(op, literal);
            ensure!(n >= need, "stack underflow at {at}: expected {need} bytes, got {n}");
            if matches!(op, RETURN | REVERT | DUP | SWAP | POP | SHA3) && literal.len() >= 8 {
                let pair = &literal[literal.len()-8..];
                let offset = word(&pair[..4]);
                let size = word(&pair[4..]);
                ensure!(offset + size <= n - need, "stack operand out of bounds at {at}");
            }
            height = output.and_then(|size| (n - need).checked_add(size));
        }
        literal = &[];
    }
    for (at, target) in targets {
        ensure!(starts.get(target) == Some(&true), "jump at {at} targets invalid boundary {target}");
    }
    Ok(())
}
