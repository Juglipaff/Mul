use super::*;

const JUMPI: u8 = 1;
const RETURN: u8 = 2;
const REVERT: u8 = 3;
const CALL: u8 = 5;
const DUP: u8 = 8;
const SWAP: u8 = 9;
const POP: u8 = 10;
const ADDRESS: u8 = 20;
const CALLER: u8 = 21;
const VALUE: u8 = 22;
const SHA3: u8 = 29;
const ADD: u8 = 30;
const SUB: u8 = 31;
const MUL: u8 = 32;
const DIV: u8 = 33;
const EQ: u8 = 40;

#[derive(Default)]
pub(crate) struct Tape(pub(crate) Vec<u8>);

impl Tape {
    pub(crate) fn op(&mut self, op: u8) {
        self.0.push(op);
    }

    pub(crate) fn push(&mut self, data: &[u8]) {
        self.op(0);
        self.0.extend((data.len() as u32).to_be_bytes());
        self.0.extend(data);
    }

    pub(crate) fn number(&mut self, x: u128) {
        self.push(&word(x));
    }

    pub(crate) fn range(&mut self, op: u8, start: u32, len: u32) {
        self.push(&[start.to_be_bytes(),len.to_be_bytes()].concat());
        self.op(op);
    }

    pub(crate) fn finish(mut self, start: u32, size: u32) -> Vec<u8> {
        self.range(RETURN,start,size);
        self.0
    }

    pub(crate) fn branch(&mut self) -> usize {
        self.push(&[0;4]);
        self.op(JUMPI);
        self.0.len()-5
    }

    pub(crate) fn mark(&mut self, patch: usize) {
        let pc = self.0.len() as u32;
        self.0[patch..patch+4].copy_from_slice(&pc.to_be_bytes());
    }

    pub(crate) fn jump(&mut self, pc: u32) {
        self.push(&[&[1u8][..],&pc.to_be_bytes()].concat());
        self.op(JUMPI);
    }

    pub(crate) fn address(&mut self, op: u8) {
        self.push(&[0;12]);
        self.op(op);
    }

    pub(crate) fn invoke(&mut self, target: Address, len: u32, base: u32, returned: u32) {
        self.push(&[target.as_slice(),&[0;32],&len.to_be_bytes()].concat());
        self.op(CALL);
        let success = self.branch();
        self.range(REVERT,0,0);
        self.mark(success);
        self.range(POP,base+returned,4);
    }

    fn balance(&mut self, env: &Env, base: u32) {
        self.push(&selector("balanceOf(address)"));
        self.address(ADDRESS);
        self.invoke(env.asset,36,base,32);
    }

    fn approve(&mut self, env: &Env) {
        self.push(&abi("approve(address,uint256)",&[address(env.router)]));
        self.op(VALUE);
        self.invoke(env.asset,68,0,32);
        self.range(POP,0,32);
    }
}

pub fn scalar(name: &str) -> Vec<u8> {
    let mut t = Tape::default();
    match name {
        "empty" => return t.finish(0,0),
        "identity" => t.op(VALUE),
        "affine" => {
            t.op(VALUE);
            t.number(3);
            t.op(MUL);
            t.number(7);
            t.op(ADD);
        }
        "divide" => {
            t.number(1000);
            t.op(VALUE);
            t.op(VALUE);
            t.number(0);
            t.op(EQ);
            let zero = t.branch();
            t.op(DIV);
            t.range(RETURN,0,32);
            t.mark(zero);
            t.range(REVERT,0,0);
            return t.0;
        }
        _ => unreachable!(),
    }
    t.finish(0,32)
}

pub fn counted(env: &Env, name: &str) -> Vec<u8> {
    let mut t = Tape::default();
    t.op(VALUE);
    t.number(0);
    if name=="fibonacci" {
        t.number(1);
    }
    let head = t.0.len() as u32;
    t.range(DUP,0,32);
    t.number(0);
    t.op(EQ);
    let end = t.branch();
    match name {
        "fibonacci" => {
            t.range(DUP,32,64);
            t.op(ADD);
            t.range(POP,32,32);
        }
        "reads" => {
            t.balance(env,64);
            t.op(ADD);
        }
        "sum" => {
            t.range(DUP,0,32);
            t.op(ADD);
        }
        _ => unreachable!(),
    };
    t.range(SWAP,0,32);
    t.number(1);
    t.op(SUB);
    t.range(SWAP,0,32);
    t.jump(head);
    t.mark(end);
    t.finish(32,32)
}

pub fn words(array: bool) -> Vec<u8> {
    let mut t = Tape::default();
    t.number(0);
    if array {
        t.number(32);
        t.op(VALUE);
    }
    let head = t.0.len() as u32;
    t.range(DUP,0,32);
    t.op(VALUE);
    t.op(EQ);
    let done = t.branch();
    t.range(DUP,0,32);
    t.number(1);
    t.op(ADD);
    t.range(SWAP,0,32);
    t.jump(head);
    t.mark(done);
    t.op(VALUE);
    t.number(32);
    t.op(MUL);
    if array {
        t.number(64);
        t.op(ADD);
    }
    t.range(SWAP,0,32);
    t.push(&32u32.to_be_bytes());
    t.range(DUP,28,4);
    t.op(SHA3);
    t.range(SWAP,0,32);
    t.finish(0,32)
}

pub fn blob(name: &str, data: &[u8]) -> Vec<u8> {
    let mut t = Tape::default();
    let n = data.len() as u32;
    match name {
        "hashBlob" => {
            t.push(data);
            t.push(&32u32.to_le_bytes());
            t.range(SHA3,0,n);
            t.finish(n,36)
        }
        "middle" => {
            t.push(data);
            t.push(&(n/2).to_le_bytes());
            t.range(DUP,n/4,n/2);
            t.finish(n,4+n/2)
        }
        "pair" => {
            let padded = n.div_ceil(32)*32;
            t.push(&(96+padded).to_le_bytes());
            t.op(VALUE);
            t.number(64);
            t.number(n as u128);
            let mut tail = data.to_vec();
            tail.resize(padded as usize,0);
            t.push(&tail);
            t.finish(0,100+padded)
        }
        _ => unreachable!(),
    }
}

pub fn payment(env: &Env, name: &str) -> Vec<u8> {
    let mut t = Tape::default();
    t.push(&selector("transfer(address,uint256)"));
    t.address(CALLER);
    if name=="half" {
        t.balance(env,36);
        t.number(2);
        t.op(DIV);
    } else {
        t.op(VALUE);
    }
    t.invoke(env.asset,68,0,32);
    if name=="rollback" {
        t.range(REVERT,0,0);
        t.0
    } else {
        t.finish(0,32)
    }
}

pub fn v2(env: &Env) -> Vec<u8> {
    let mut t = Tape::default();
    t.approve(env);
    let path = [num(2),address(env.asset),address(env.out)];
    t.push(&selector("getAmountsOut(uint256,address[])"));
    t.op(VALUE);
    t.number(64);
    t.push(&encode(&path));
    t.invoke(env.router,164,0,128);
    t.push(&selector("swapExactTokensForTokens(uint256,uint256,address[],address,uint256)"));
    t.op(VALUE);
    t.range(DUP,96,32);
    t.number(160);
    t.address(CALLER);
    t.number(4_000_000_000);
    t.push(&encode(&path));
    t.invoke(env.router,260,128,128);
    t.finish(224,32)
}

pub fn v3(env: &Env) -> Vec<u8> {
    let mut t = Tape::default();
    t.approve(env);
    t.push(&abi("exactInputSingle((address,address,uint24,address,uint256,uint256,uint256,uint160))",
        &[address(env.asset),address(env.out),num(3000)]));
    t.address(CALLER);
    t.number(4_000_000_000);
    t.op(VALUE);
    t.push(&encode(&[num(1),num(0)]));
    t.invoke(env.router,260,0,32);
    t.finish(0,32)
}

pub fn batch(env: &Env, n: u32) -> Vec<u8> {
    let mut t = Tape::default();
    t.push(&abi("submitBatch((address,uint256,bytes)[])",&[num(32)]));
    t.op(VALUE);
    for i in 0..n {
        t.number((32*n+128*i) as u128);
    }
    for i in 0..n {
        t.address(ADDRESS);
        t.balance(env,68+32*n+128*i+32);
        t.number(96);
        t.number(0);
    }
    t.invoke(env.book,68+160*n,0,32);
    t.finish(0,32)
}
