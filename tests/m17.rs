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

    pub(super) use asm::Asm as TestAssembler;
}

mod runtime {
    include!("codegen/runtime.rs");
    include!("m16/observe.rs");
}

#[path = "m16/harness.rs"]
mod harness;
use harness::{campaign, check, example, framed, literal, word};

fn typed(source: &str) -> sema::Analysis {
    let tokens = lexer::lex(source).unwrap();
    let program = parser::parse(&tokens, source.len()).unwrap();
    sema::analyze(&program, "main.mul", &Default::default()).unwrap()
}

#[path = "m17/flow.rs"]
mod flow;
#[path = "m17/effects.rs"]
mod effects;
#[path = "m17/ownership.rs"]
mod ownership;
#[path = "m17/validation.rs"]
mod validation;
#[path = "m17/bytecode.rs"]
mod bytecode;
