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


fn uint(n: u128) -> ethabi::Token {
    ethabi::Token::Uint(n.into())
}

fn blob(data: &[u8]) -> ethabi::Token {
    ethabi::Token::Bytes(data.to_vec())
}

fn encoded(tokens: &[ethabi::Token]) -> Outcome {
    Returned(bytes(&ethabi::encode(tokens)))
}

fn sequence(items: &[Vec<u8>]) -> Vec<u8> {
    [(items.len() as u32).to_le_bytes().to_vec(),items.concat()].concat()
}

fn decode(template: &str, raw: &[u8], expected: Outcome) {
    let source = format!("bytes raw={};{template}",payload(raw));
    run(&source,&[(0,expected)]);
}

fn rejects(template: &str, raw: &[u8]) {
    decode(template,raw,Reverted(vec![]));
}

fn replace_word(raw: &[u8], index: usize, value: u128) -> Vec<u8> {
    let mut changed = raw.to_vec();
    changed[index*32..index*32+32].copy_from_slice(&word(value));
    changed
}

fn payload(data: &[u8]) -> String {
    if data.len()==20 {
        format!("slice({}00,0,20)",literal(data))
    } else {
        literal(data)
    }
}

fn pattern(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i*73+19) as u8).collect()
}

fn row(id: u128, memo: &[u8]) -> ethabi::Token {
    ethabi::Token::Tuple(vec![uint(id),blob(memo)])
}

fn row_value(id: u128, memo: &[u8]) -> Vec<u8> {
    bytes(&[word(id),bytes(memo)].concat())
}

fn rows_source(rows: &[(u128,Vec<u8>)]) -> String {
    let items=rows.iter().map(|(id,data)|format!("Row({id},{})",payload(data)))
        .collect::<Vec<_>>().join(",");
    let init=if rows.is_empty() {"Row[]()".into()} else {format!("[{items}]")};
    format!("struct Row {{uint id;bytes memo;}}Row[] rows={init};")
}

fn rows_token(rows: &[(u128,Vec<u8>)]) -> ethabi::Token {
    ethabi::Token::Array(rows.iter().map(|(id,data)|row(*id,data)).collect())
}

fn rows_value(rows: &[(u128,Vec<u8>)]) -> Vec<u8> {
    sequence(&rows.iter().map(|(id,data)|row_value(*id,data)).collect::<Vec<_>>())
}

const ROWS: &str = "struct Row {uint id;bytes memo;}Row[] rows=(Row[]).decode(raw);";

#[path = "m14_5a/layouts.rs"]
mod layouts;
#[path = "m14_5a/canonical.rs"]
mod canonical;
#[path = "m14_5a/workflows.rs"]
mod workflows;
#[path = "m14_5a/properties.rs"]
mod properties;
#[path = "m14_5a/performance.rs"]
mod performance;
