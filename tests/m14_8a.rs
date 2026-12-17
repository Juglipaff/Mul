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
    let expanded = source.replace("$echo",&literal(&runtime::ECHO))
        .replace("$fail",&literal(&runtime::FAIL))
        .replace("$counter",&literal(&runtime::COUNTER));
    let code = compile(&expanded);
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

fn code_returning(data: &[u8], success: bool) -> Vec<u8> {
    let [hi,lo]=u16::try_from(data.len()).unwrap().to_be_bytes();
    let exit=if success {0xf3} else {0xfd};
    let mut code=vec![0x61,hi,lo,0x60,12,0x5f,0x39,0x61,hi,lo,0x5f,exit];
    code.extend(data);
    code
}

fn deploy(code: &[u8]) -> String {
    format!("bytes init={};(bool installed,address target)=create(0,init);if(!installed){{revert 'fixture';}}",
        literal(&code_returning(code,true)))
}

fn reply(data: &[u8], success: bool, body: &str) -> String {
    format!("{}(bool ok,bytes ret)=call(target,0,0x12345678);{body}",deploy(&code_returning(data,success)))
}

fn patterned(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i*73+19) as u8).collect()
}

fn payload(data: &[u8]) -> String {
    if data.len()==20 {
        format!("slice({}00,0,20)",literal(data))
    } else {
        literal(data)
    }
}

fn destination(success: bool) -> &'static str {
    if success { "$echo" } else { "$fail" }
}

fn call(data: &[u8], success: bool, body: &str) -> String {
    format!("bytes input={};(bool ok,bytes ret)=call({},0,input);{body}",
        payload(data),destination(success))
}

#[path = "m14_8a/behavior.rs"]
mod behavior;
#[path = "m14_8a/effects.rs"]
mod effects;
#[path = "m14_8a/abi.rs"]
mod abi;
#[path = "m14_8a/properties.rs"]
mod properties;
#[path = "m14_8a/performance.rs"]
mod performance;
