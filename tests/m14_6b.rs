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

fn matrix(rows: &[Vec<u128>]) -> Vec<u8> {
    sequence(&rows.iter().map(|r| words(r)).collect::<Vec<_>>())
}

fn bucket(tag: u128, cells: &[u128], memo: &[u8]) -> Vec<u8> {
    bytes(&[word(tag),words(cells),bytes(memo)].concat())
}

fn payload(data: &[u8]) -> String {
    if data.len()==20 { format!("slice({}00,0,20)",literal(data)) } else { literal(data) }
}

const FILTER: &str = "uint[] a=uint[]();uint i=0;while{if(i>=callvalue()){break;}
    if(i%2==0){push(a,i);}i=i+1;}halt a;";
const SKIP: &str = "uint[] a=uint[]();uint i=0;while{if(i>=callvalue()){break;}
    uint x=i;i=i+1;if(x%2!=0){continue;}push(a,x);}halt a;";
const HELPER: &str = "fn add(uint[] xs,uint n)->uint[]{if(n%2==0){push(xs,n);}return xs;}
    uint[] a=uint[]();uint i=0;while{if(i>=callvalue()){break;}a=add(a,i);i=i+1;}halt a;";

fn evens(n: u128) -> Vec<u8> {
    words(&(0..n).filter(|i|i%2==0).collect::<Vec<_>>())
}

#[path = "m14_6b/ownership.rs"]
mod ownership;
#[path = "m14_6b/control.rs"]
mod control;
#[path = "m14_6b/effects.rs"]
mod effects;
#[path = "m14_6b/properties.rs"]
mod properties;
#[path = "m14_6b/performance.rs"]
mod performance;
