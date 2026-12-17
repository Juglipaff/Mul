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

fn payload(data: &[u8]) -> String {
    if data.len()==20 {format!("slice({}00,0,20)",literal(data))} else {literal(data)}
}

fn triangle(n: u128) -> u128 {n*(n+1)/2}

fn matrix(rows: &[Vec<u128>]) -> Vec<u8> {
    sequence(&rows.iter().map(|row|words(row)).collect::<Vec<_>>())
}

const SUM: &str="fn sum(uint n)->uint{if(n==0){return 0;}return n+sum(n-1);}";
const TAIL: &str="fn fold(uint n,uint acc)->uint{if(n==0){return acc;}return fold(n-1,acc+n);}";
const MUTUAL: &str="fn even(uint n)->bool{if(n==0){return true;}return odd(n-1);}
    fn odd(uint n)->bool{if(n==0){return false;}return even(n-1);}";
const TREE: &str="fn tree(uint n)->uint{if(n==0){return 1;}
    uint left=tree(n-1);uint right=tree(n-1);return left+right+1;}";
const NESTED: &str="fn leaf(uint x)->uint{if(x%2==0){return x+1;}x=x+2;return x;}
    fn middle(uint x)->uint{uint saved=x+3;uint child=leaf(x);return saved+child;}
    fn outer(uint x)->uint{uint saved=x+5;uint child=middle(x);return saved+child;}";
const ESCAPE: &str="fn build(uint n,bytes seed)->bytes{
    if(n==0){return seed;}bytes child=build(n-1,seed);return concat(child,bytes(n));}";

fn built(seed: &[u8], n: u128) -> Vec<u8> {
    let mut data=seed.to_vec();
    data.extend((1..=n).flat_map(word));
    data
}

#[path = "m14_7a/frames.rs"]
mod frames;
#[path = "m14_7a/escapes.rs"]
mod escapes;
#[path = "m14_7a/effects.rs"]
mod effects;
#[path = "m14_7a/properties.rs"]
mod properties;
#[path = "m14_7a/performance.rs"]
mod performance;
