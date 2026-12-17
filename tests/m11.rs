#[path = "codegen/runtime.rs"]
mod runtime;
#[path = "m11/support.rs"]
mod support;

use mulc::sema::Analysis;
use runtime::{execute, Outcome, Outcome::{Returned, Reverted}};
use support::*;

fn emit(analysis: &Analysis) -> Vec<u8> {
    let code = mulc::codegen::generate_typed(analysis)
        .unwrap_or_else(|e| panic!("accepted typed program failed emission: {e:#}"));
    assert!(!code.is_empty());
    code
}

fn framed(count: usize, data: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(count).unwrap().to_le_bytes().to_vec();
    out.extend(data);
    out
}

fn bytes(data: &[u8]) -> Vec<u8> {
    framed(data.len(), data)
}

fn run(source: &str, imports: &[(&str, &str)], cases: &[(u128, Outcome)]) {
    let analysis = checked(source, imports);
    let code = emit(&analysis);
    for (input, expected) in cases {
        assert_eq!(&execute(&code, *input), expected, "{source} with callvalue={input}");
    }
}

macro_rules! examples {
    ($($name:ident: $source:expr, $value:expr => $result:expr;)+) => {$(
        #[test]
        fn $name() {
            run($source, &[], &[($value, $result)]);
        }
    )+};
}

#[path = "m11/resolution.rs"]
mod resolution;
#[path = "m11/checks.rs"]
mod checks;
#[path = "m11/abi.rs"]
mod abi;
#[path = "m11/properties.rs"]
mod properties;
