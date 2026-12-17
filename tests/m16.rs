use mulc::{ast, lexer, parser};
use proptest::prelude::*;
use serde_json::{Value as Json, json};

#[allow(dead_code)]
#[path = "../src/abi/mod.rs"]
mod abi;
#[allow(dead_code)]
#[path = "../src/ir.rs"]
mod ir;
#[allow(dead_code)]
#[path = "../src/sema/mod.rs"]
mod sema;

#[allow(dead_code)]
mod codegen {
    include!("../src/codegen/mod.rs");

    pub(super) fn before_passes(mut analysis: Analysis) -> Result<Vec<u8>> {
        emit(analysis.ir.as_mut().context("missing entry program")?)
    }
}

mod runtime {
    include!("codegen/runtime.rs");
    include!("m16/observe.rs");
}

#[path = "m16/harness.rs"]
mod harness;
#[path = "m16/programs.rs"]
mod programs;
#[path = "m16/effects.rs"]
mod effects;
#[path = "m16/fuzz.rs"]
mod fuzz;

use harness::{campaign, check, example, framed, literal, word};
