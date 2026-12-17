mod common;
#[path = "m12/chain.rs"]
mod chain;
#[path = "m12/transfers.rs"]
mod transfers;
#[path = "m12/swaps.rs"]
mod swaps;
#[path = "m12/permit.rs"]
mod permit;
#[path = "m12/orders.rs"]
mod orders;
#[path = "m12/math.rs"]
mod math;

use chain::*;
use ethabi::{Token, Uint, encode};
use proptest::prelude::*;
use sha3::{Digest, Keccak256};

fn cases() -> ProptestConfig {
    ProptestConfig { cases: 12, max_shrink_iters: 24, failure_persistence: None, ..Default::default() }
}

#[test]
fn caller_origin_and_execution_address_are_distinct_roles() {
    scenario(|c| {
        let expected = encode(&[addr(&c.vm), addr(&c.user), addr(&c.user), num(31337)]);
        c.success("halt (address,address,address,uint256).encode(self(),caller(),origin(),chainid());",
            &bytes(&expected));
    });
}

#[test]
fn empty_program_returns_no_payload() {
    scenario(|c| { c.success("halt;", &[]); });
}

#[test]
fn fibonacci_gate_on_deployed_interpreter() {
    scenario(|c| {
        let code = c.compile("uint a=0;uint b=1;uint i=0;while{if(i==callvalue()){break;}
            uint next=a+b;a=b;b=next;i=i+1;}halt a;");
        let (mut a,mut b) = (0,1);
        for n in 0..=30 {
            assert_eq!(c.simulate(&code,n), Ok(word(a)), "fib({n})");
            (a,b) = (b,a+b);
        }
    });
}
