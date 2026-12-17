#[path = "codegen/runtime.rs"]
mod runtime;
#[path = "m11/support.rs"]
mod support;

use ethabi::{Token, encode};
use runtime::{execute, Outcome, Outcome::{Returned, Reverted}};
use support::{checked, literal, word};
use sha3::{Digest, Keccak256};

const ORDER: &str = "struct Order {address maker;uint amount;bytes memo;}";
const BOOK: &str = r#"[{"type":"function","name":"submitBatch","stateMutability":"nonpayable",
"inputs":[{"name":"orders","type":"tuple[]","components":[{"name":"maker","type":"address"},
{"name":"amount","type":"uint256"},{"name":"memo","type":"bytes"}]}],
"outputs":[{"name":"","type":"bytes32"}]}]"#;
const SUBMIT: &str = "submitBatch((address,uint256,bytes)[])";
const BUILD: &str = "Order[] orders=Order[]();uint i=0;while{if(i==callvalue()){break;}
    push(orders,Order(self(),i+1,0x));i=i+1;}";

#[derive(Clone,Debug)]
struct Order([u8;20],u128,Vec<u8>);

fn frame(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(),data.to_vec()].concat()
}

fn wire(rows: &[Order]) -> Vec<u8> {
    encode(&[Token::Array(rows.iter().map(|Order(maker,amount,memo)| Token::Tuple(vec![
        Token::Address(ethabi::Address::from_slice(maker)),Token::Uint((*amount).into()),
        Token::Bytes(memo.clone())
    ])).collect())])
}

fn calldata(rows: &[Order]) -> Vec<u8> {
    [Keccak256::digest(SUBMIT.as_bytes())[..4].to_vec(),wire(rows)].concat()
}

fn payload(data: &[u8]) -> String {
    if data.len()==20 { format!("slice({}00,0,20)",literal(data)) } else { literal(data) }
}

fn pushes(rows: &[Order]) -> String {
    let mut src=String::from("Order[] orders=Order[]();");
    for Order(maker,amount,memo) in rows {
        src.push_str(&format!("push(orders,Order({},{amount},{}));",literal(maker),payload(memo)));
    }
    src
}

fn compile(body: &str) -> Vec<u8> {
    let src=format!("import b from 'Book.json';{ORDER}{body}");
    mulc::codegen::generate_typed(&checked(&src,&[("Book.json",BOOK)])).expect("compile batch")
}

fn expect(body: &str, n: u128, outcome: Outcome) {
    assert_eq!(execute(&compile(body),n),outcome,"value={n}: {body}");
}

fn encoded(rows: &[Order]) -> Outcome {
    Returned(frame(&wire(rows)))
}

fn series(maker: [u8;20], n: usize) -> Vec<Order> {
    (1..=n).map(|i|Order(maker,i as u128,vec![])).collect()
}

fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i|(i*73+11) as u8).collect()
}

#[path = "m14_5b/batches.rs"]
mod batches;
#[path = "m14_5b/properties.rs"]
mod properties;
#[path = "m14_5b/performance.rs"]
mod performance;
