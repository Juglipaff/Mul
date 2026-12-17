use mulc::{lexer::{self, Token}, sema::{self, SemanticType as Ty}};
use proptest::prelude::*;

#[allow(dead_code)]
#[path = "../src/abi/mod.rs"]
mod abi;
#[allow(dead_code)]
#[path = "../src/ir.rs"]
mod ir;
#[allow(dead_code)]
#[path = "../src/codegen/opcode.rs"]
mod opcode;
#[path = "../src/codegen/bytecode.rs"]
mod bytecode;

#[path = "codegen/runtime.rs"]
mod runtime;
#[allow(dead_code)]
#[path = "m11/support.rs"]
mod support;

use runtime::{Outcome::{Returned, Reverted}, execute};
use support::{literal, word};

#[path = "m23/structure.rs"]
mod f12;
#[path = "m23/expansion.rs"]
mod f13;
