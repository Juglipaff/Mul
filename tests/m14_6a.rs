#[path = "codegen/runtime.rs"]
mod runtime;
#[path = "m11/support.rs"]
mod support;

use runtime::{execute, Outcome, Outcome::{Returned, Reverted}};
use support::{checked, literal, word};

fn compile(source: &str) -> Vec<u8> {
    mulc::compile(source).unwrap_or_else(|e| panic!("rejected {source}: {e:#}"))
}

fn run(source: &str, value: u128, expected: Outcome) {
    let src = source.replace("$echo", &literal(&runtime::ECHO))
        .replace("$fail", &literal(&runtime::FAIL))
        .replace("$counter", &literal(&runtime::COUNTER));
    assert_eq!(execute(&compile(&src), value), expected, "{source} with callvalue={value}");
}

fn bytes(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(), data.to_vec()].concat()
}

fn blobs(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = (items.len() as u32).to_le_bytes().to_vec();
    for item in items {
        out.extend(bytes(item));
    }
    out
}

fn blob(data: &[u8]) -> String {
    if data.len() == 20 {
        format!("slice({}00,0,20)", literal(data))
    } else {
        literal(data)
    }
}

fn pattern(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 73 + 19) as u8).collect()
}

#[path = "m14_6a/behavior.rs"]
mod behavior;
#[path = "m14_6a/properties.rs"]
mod properties;
#[path = "m14_6a/performance.rs"]
mod performance;
