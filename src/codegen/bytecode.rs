use super::opcode::*;
use std::collections::{HashMap, VecDeque};
use anyhow::{Context, Result, bail, ensure};

fn word(data: &[u8]) -> usize {
    u32::from_be_bytes(data.try_into().expect("four-byte V1 word")) as usize
}

const TRACKED_BYTES: usize = 64;
const MAX_STATES_PER_BLOCK: usize = 32;

fn boundaries(code: &[u8]) -> Result<(Vec<bool>, Vec<bool>)> {
    let mut starts = vec![false; code.len()];
    let mut targets = Vec::new();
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
            continue;
        }
        if op > SAR { bail!("invalid opcode {op:#x} at {at}"); }
        if op == JUMPI && literal.len() >= 4 {
            targets.push((at, word(&literal[literal.len()-4..])));
        }
        literal = &[];
    }
    let mut headers = vec![false; code.len()];
    for (at, target) in targets {
        check_target(&starts, at, target)?;
        if target <= at { headers[target] = true; }
    }
    Ok((starts, headers))
}

fn check_target(starts: &[bool], at: usize, target: usize) -> Result<()> {
    ensure!(starts.get(target) == Some(&true), "jump at {at} targets invalid boundary {target}");
    Ok(())
}

#[derive(Clone, Default, PartialEq)]
struct Stack {
    height: Option<u64>,
    literal: Vec<u8>,
}

impl Stack {
    fn push(&mut self, data: &[u8]) {
        self.height = self.height.and_then(|n| n.checked_add(data.len() as u64));
        let suffix = &data[data.len().saturating_sub(TRACKED_BYTES)..];
        let drop = (self.literal.len() + suffix.len()).saturating_sub(TRACKED_BYTES);
        self.literal.drain(..drop);
        self.literal.extend_from_slice(suffix);
    }

    fn top_word(&self, depth: usize) -> Option<usize> {
        let end = self.literal.len().checked_sub(depth)?;
        Some(word(&self.literal[end.checked_sub(4)?..end]))
    }

    fn consume(&mut self, at: usize, count: usize) -> Result<()> {
        if let Some(n) = self.height {
            ensure!(n >= count as u64, "stack underflow at {at}: expected {count} bytes, got {n}");
            self.height = Some(n - count as u64);
        }
        self.literal.truncate(self.literal.len().saturating_sub(count));
        Ok(())
    }

    fn produce(&mut self, size: Option<usize>) {
        if size == Some(0) { return; }
        self.height = self.height.zip(size).and_then(|(n, len)| n.checked_add(len as u64));
        self.literal.clear();
    }

    fn region(&mut self, at: usize, op: u8) -> Result<()> {
        let offset = self.top_word(4);
        let size = self.top_word(0);
        self.consume(at, 8)?;
        if let (Some(height), Some(len)) = (self.height, size) {
            let end = offset.unwrap_or(0) as u64 + len as u64;
            ensure!(end <= height, "stack operand out of bounds at {at}");
            if op == SWAP {
                ensure!(end <= height - len as u64, "overlapping SWAP regions at {at}");
            }
        }
        let range = self.height.zip(offset).zip(size).and_then(|((height, start), len)| {
            let base = height - self.literal.len() as u64;
            let index = (start as u64).checked_sub(base)? as usize;
            Some(index..index+len)
        });
        match op {
            DUP => {
                if let Some(range) = range {
                    let copy = self.literal[range].to_vec();
                    self.push(&copy);
                } else {
                    self.produce(size);
                }
            }
            POP => {
                if let Some(range) = range {
                    self.literal.drain(range);
                } else if size != Some(0) {
                    self.literal.clear();
                }
                self.height = self.height.zip(size).map(|(n, len)| n - len as u64);
            }
            SWAP => {
                if let Some(range) = range {
                    let split = self.literal.len() - range.len();
                    let (prefix, top) = self.literal.split_at_mut(split);
                    prefix[range].swap_with_slice(top);
                } else if size != Some(0) {
                    self.literal.clear();
                }
            }
            SHA3 => self.produce(Some(32)),
            RETURN | REVERT => (),
            _ => unreachable!(),
        }
        Ok(())
    }

    fn apply(&mut self, at: usize, op: u8) -> Result<()> {
        let (need, output) = match op {
            RETURN | REVERT | DUP | SWAP | POP | SHA3 => return self.region(at, op),
            PC => {
                self.push(&(at as u32).to_be_bytes());
                return Ok(());
            }
            CALL | CREATE | CREATE2 => {
                let length = self.top_word(0);
                self.consume(at, match op { CALL => 56, CREATE => 36, _ => 68 })?;
                if let Some(n) = length {
                    self.consume(at, n)?;
                } else {
                    *self = Self::default();
                }
                self.produce((op != CALL).then_some(21));
                return Ok(());
            }
            EXTCODECOPY => (28, self.top_word(0)),
            BLOCKHASH => (32, Some(32)),
            COINBASE | ADDRESS | CALLER | ORIGIN => (0, Some(20)),
            BASEFEE..=GAS | CALLVALUE | GASPRICE => (0, Some(32)),
            BALANCE | EXTCODESIZE | EXTCODEHASH => (20, Some(32)),
            ADDMOD | MULMOD => (96, Some(32)),
            EQ..=SLT => (64, Some(1)),
            NOT => (32, Some(32)),
            _ => (64, Some(32)),
        };
        self.consume(at, need)?;
        self.produce(output);
        Ok(())
    }
}

pub(super) fn validate(code: &[u8]) -> Result<()> {
    let (starts, headers) = boundaries(code)?;
    let initial = Stack { height: Some(0), literal: Vec::new() };
    let mut pending = VecDeque::from([(0usize, initial, None)]);
    let mut seen = HashMap::<usize, Vec<Stack>>::new();
    while let Some((entry, mut stack, guard)) = pending.pop_front() {
        let mut pc = entry;
        let states = seen.entry(pc).or_default();
        if states.len() > MAX_STATES_PER_BLOCK || states.contains(&stack) { continue; }
        if states.len() == MAX_STATES_PER_BLOCK {
            stack = Stack::default();
        }
        states.push(stack.clone());
        while pc < code.len() {
            if pc != entry && headers[pc] {
                pending.push_back((pc, stack, guard));
                break;
            }
            let at = pc;
            let op = code[pc];
            pc += 1;
            match op {
                PUSH => {
                    let len = word(&code[pc..pc+4]);
                    pc += 4;
                    stack.push(&code[pc..pc+len]);
                    pc += len;
                }
                JUMPI => {
                    let target = stack.top_word(0);
                    let condition = stack.literal.iter().rev().nth(4).copied();
                    stack.consume(at, 5)?;
                    let guard = if condition.is_none() { Some(at) } else { guard };
                    if condition != Some(0) && let Some(dst) = target {
                        check_target(&starts, at, dst)?;
                        let mut taken = stack.clone();
                        if dst <= at && guard.is_some_and(|pc| (dst..=at).contains(&pc))
                            && seen.get(&dst).is_some_and(|prior| prior.iter().any(|s| s.height != taken.height))
                        {
                            taken.height = None;
                        }
                        pending.push_back((dst, taken, guard));
                    }
                    if condition.is_none_or(|c| c == 0) {
                        pending.push_back((pc, stack, guard));
                    }
                    break;
                }
                _ => {
                    stack.apply(at, op)?;
                    if matches!(op, RETURN | REVERT) { break; }
                }
            }
        }
    }
    Ok(())
}
