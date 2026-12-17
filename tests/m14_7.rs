#[path = "codegen/runtime.rs"]
mod runtime;
#[path = "m11/support.rs"]
mod support;

use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};
use support::{checked, literal, word};

fn bytes(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(),data.to_vec()].concat()
}

fn compile(source: &str) -> Vec<u8> {
    mulc::compile(source).unwrap_or_else(|e| panic!("rejected {source}: {e:#}"))
}

fn linked(source: &str, imports: &[(&str,&str)]) -> Vec<u8> {
    mulc::codegen::generate_typed(&checked(source,imports)).expect("emit imported program")
}

fn run(source: &str, cases: &[(u128,Outcome)]) {
    let code = compile(source);
    for (value,expected) in cases {
        assert_eq!(&execute(&code,*value),expected,"{source} with callvalue={value}");
    }
}

fn counter(body: &str) -> String {
    format!("fn tick()->uint{{
        (bool ok,bytes data)=call({},0,0x);
        if(!ok){{revert 'counter';}}
        return uint(data);
    }} {body}",literal(&runtime::COUNTER))
}

macro_rules! cases {
    ($($name:ident: $source:expr, $value:expr => $result:expr;)+) => {$(
        #[test]
        fn $name() {
            run($source,&[($value,$result)]);
        }
    )+};
}

macro_rules! guarded {
    ($($name:ident: $source:expr, $good:expr => $expected:expr, $bad:expr;)+) => {$(
        #[test]
        fn $name() {
            run($source,&[($good,Returned($expected)),($bad,Reverted(vec![]))]);
        }
    )+};
}

#[path = "m14_7/behavior.rs"]
mod behavior;
#[path = "m14_7/boundaries.rs"]
mod boundaries;
#[path = "m14_7/effects.rs"]
mod effects;
#[path = "m14_7/properties.rs"]
mod properties;
#[path = "m14_7/performance.rs"]
mod performance;

fn sequence(items: &[Vec<u8>]) -> Vec<u8> {
    [(items.len() as u32).to_le_bytes().to_vec(),items.concat()].concat()
}

fn words(values: &[u128]) -> Vec<u8> {
    sequence(&values.iter().copied().map(word).collect::<Vec<_>>())
}

fn blobs(values: &[&[u8]]) -> Vec<u8> {
    sequence(&values.iter().map(|v| bytes(v)).collect::<Vec<_>>())
}

fn array(values: &[u128]) -> String {
    if values.is_empty() { return "uint[]()".into(); }
    format!("[{}]",values.iter().map(u128::to_string).collect::<Vec<_>>().join(","))
}
