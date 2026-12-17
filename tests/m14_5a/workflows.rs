use super::*;
use ethabi::{Token,ParamType,encode,short_signature};

const ABI: &str = r#"[
  {"type":"function","name":"submit","stateMutability":"nonpayable",
   "inputs":[{"name":"rows","type":"tuple[]","components":[{"name":"id","type":"uint256"},{"name":"memo","type":"bytes"}]},{"name":"tag","type":"bytes"}],
   "outputs":[{"name":"rows","type":"tuple[]","components":[{"name":"id","type":"uint256"},{"name":"memo","type":"bytes"}]}]},
  {"type":"function","name":"submit","stateMutability":"nonpayable","inputs":[{"type":"bytes"}],"outputs":[{"type":"bool"}]},
  {"type":"error","name":"Rejected","inputs":[{"name":"rows","type":"tuple[]","components":[{"name":"id","type":"uint256"},{"name":"memo","type":"bytes"}]},{"name":"tag","type":"bytes"}]}
]"#;

fn api(body: &str, expected: Outcome) {
    let src=format!("import book from 'book.json';struct Row {{uint id;bytes memo;}}{body}");
    let code=linked(&src,&[("book.json",ABI)]);
    assert_eq!(execute(&code,7),expected,"{src}");
}

fn message(name: &str) -> Vec<u8> {
    let ty=ParamType::Tuple(vec![ParamType::Uint(256),ParamType::Bytes]);
    let sig=short_signature(name,&[ParamType::Array(Box::new(ty)),ParamType::Bytes]);
    let wire=encode(&[Token::Array(vec![row(7,b"abc"),row(9,&[])]),blob(b"tag")]);
    [sig.to_vec(),wire].concat()
}

#[test]
fn overloaded_call_includes_selector_once() {
    let src=format!("Row[] rows=[Row(callvalue(),'abc'),Row(9,0x)];
        (bool ok,bytes ret)=call({},0,book.submit(Row[],bytes).encode(rows,'tag'));
        if(!ok){{revert;}}halt ret;",literal(&runtime::ECHO));
    api(&src,Returned(bytes(&message("submit"))));
}

#[test]
fn forwarded_revert_contains_exact_nested_error() {
    let src=format!("Row[] rows=[Row(callvalue(),'abc'),Row(9,0x)];
        (bool ok,bytes ret)=call({},0,book.Rejected(Row[],bytes).encode(rows,'tag'));
        if(!ok){{revert ret;}}halt 1;",literal(&runtime::FAIL));
    api(&src,Reverted(bytes(&message("Rejected"))));
}

#[test]
fn nested_error_decode_uses_selector_relative_base() {
    let raw=message("Rejected");
    let check=|v:&[u8],expected| api(&format!("(Row[] xs,bytes tag)=book.Rejected(Row[],bytes).decode({});
        halt concat(xs[0].memo,tag);",payload(v)),expected);
    check(&raw,Returned(bytes(b"abctag")));
    check(&message("submit"),Reverted(vec![]));
    check(&raw[4..],Reverted(vec![]));
    check(&[raw[..4].to_vec(),replace_word(&raw[4..],0,68)].concat(),Reverted(vec![]));
    check(&[raw.clone(),word(0)].concat(),Reverted(vec![]));
}

#[test]
fn imported_return_frame_excludes_selector() {
    let wire=encode(&[Token::Array(vec![row(7,b"abc"),row(9,&[])])]);
    let check=|data:&[u8],expected| api(&format!("Row[] xs=book.submit(Row[],bytes).decode({});
        halt xs[0].id+xs[1].id;",payload(data)),expected);
    check(&wire,Returned(word(16)));
    check(&[message("submit")[..4].to_vec(),wire].concat(),Reverted(vec![]));
}

#[test]
fn argument_order_survives_direct_call_encoding() {
    let src=counter(&format!("struct Row {{uint id;bytes memo;}}
        Row[] rows=[Row(tick(),bytes(tick())),Row(tick(),bytes(tick()))];
        (bool ok,bytes ret)=call({},0,(bytes,Row[],uint256).encode(bytes(tick()),rows,tick()));
        if(!ok){{revert;}}halt concat(ret,bytes(tick()));",literal(&runtime::ECHO)));
    let raw=encode(&[blob(&word(5)),Token::Array(vec![row(1,&word(2)),row(3,&word(4))]),uint(6)]);
    run(&src,&[(0,Returned(bytes(&[raw,word(7)].concat())))]);
}

#[test]
fn encoded_length_cannot_skip_effects() {
    let src=counter("bytes[] a=[bytes(tick()),bytes(tick())];uint n=len((bytes[],bytes).encode(a,bytes(tick())));
        halt n+tick();");
    let wire=encode(&[Token::Array(vec![blob(&word(1)),blob(&word(2))]),blob(&word(3))]);
    run(&src,&[(0,Returned(word(wire.len() as u128+4)))]);
}

#[test]
fn projection_evaluates_input_once() {
    let src=counter("struct Row {uint id;bytes memo;}Row[] xs=[Row(tick(),bytes(tick())),Row(tick(),bytes(tick()))];
        bytes raw=(Row[]).encode(xs);Row[] ys=(Row[]).decode(raw);halt ys[0].id*10+tick();");
    run(&src,&[(0,Returned(word(15)))]);
}

#[test]
fn invalid_unselected_late_element_cannot_be_folded_away() {
    let src="struct R {uint id;bytes data;}R[] items=[R(1,'a'),R(callvalue(),'b')];
        bytes raw=((uint8,bytes)[]).encode(items);R[] out=((uint8,bytes)[]).decode(raw);halt out[0].id;";
    run(src,&[(255,Returned(word(1))),(256,Reverted(vec![]))]);
}

#[test]
fn fixed_bytes_inside_dynamic_tuple_checked_each_time() {
    let src="struct R {bytes tag;bytes memo;}bytes t=slice('abcd',0,callvalue());
        R[] a=[R('xyz','abc'),R(t,0x)];halt len(((bytes3,bytes)[]).encode(a));";
    let expected=encode(&[Token::Array(vec![
        Token::Tuple(vec![Token::FixedBytes(b"xyz".to_vec()),blob(b"abc")]),
        Token::Tuple(vec![Token::FixedBytes(b"abc".to_vec()),blob(&[])])])]);
    run(src,&[(2,Reverted(vec![])),(3,Returned(word(expected.len() as u128))),(4,Reverted(vec![]))]);
}

#[test]
fn signed_lower_bound_in_later_element() {
    let src="struct R {sint delta;bytes data;}R[] xs=[R(-1,0x),R(-sint(callvalue()),'x')];
        bytes b=((int8,bytes)[]).encode(xs);halt len(b);";
    let token=|n:u64,data:&[u8]|Token::Tuple(vec![Token::Int(ethabi::Uint::MAX-ethabi::Uint::from(n-1)),blob(data)]);
    let raw=encode(&[Token::Array(vec![token(1,&[]),token(128,b"x")])]);
    run(src,&[(128,Returned(word(raw.len() as u128))),(129,Reverted(vec![]))]);
}

#[test]
fn source_decode_and_reencode_are_independent_snapshots() {
    let mut rows=vec![(1,b"one".to_vec()),(2,b"two".to_vec())];
    let first=encode(&[rows_token(&rows)]);
    let src=format!("{}bytes a=(Row[]).encode(rows);Row[] copy=(Row[]).decode(a);
        rows[0].memo='source';copy[1].memo='changed';push(copy,Row(3,'next'));
        bytes b=(Row[]).encode(copy);copy[0].memo='later';
        halt concat(a,concat(b,(Row[]).encode(rows)));",rows_source(&rows));
    let mut copy=rows.clone();
    rows[0].1=b"source".to_vec();
    copy[1].1=b"changed".to_vec();
    copy.push((3,b"next".to_vec()));
    let expected=[first,encode(&[rows_token(&copy)]),encode(&[rows_token(&rows)])].concat();
    run(&src,&[(0,Returned(bytes(&expected)))]);
}

#[test]
fn decode_mutate_reencode_external_response() {
    let rows=vec![(3,b"memo".to_vec()),(4,b"x".to_vec())];
    let raw=encode(&[rows_token(&rows)]);
    let src=format!("(bool ok,bytes raw)=call({},0,{});if(!ok){{revert;}}{ROWS}
        rows[1].memo=concat(rows[0].memo,bytes(callvalue()));rows[0].id=17;
        (bool sent,bytes result)=call({},0,(Row[]).encode(rows));if(!sent){{revert;}}
        halt concat(raw,result);",literal(&runtime::ECHO),payload(&raw),literal(&runtime::ECHO));
    let memo=[b"memo".to_vec(),word(5)].concat();
    let next=encode(&[Token::Array(vec![row(17,b"memo"),row(4,&memo)])]);
    run(&src,&[(5,Returned(bytes(&[raw,next].concat())))]);
}

#[test]
fn function_boundary_keeps_dynamic_fields_live() {
    let src="struct Row {uint id;bytes memo;}
        fn pack(Row[] xs)->bytes{xs[0].id=8;return (Row[]).encode(xs);}
        fn unpack(bytes b)->Row[]{Row[] xs=(Row[]).decode(b);return xs;}
        Row[] rows=[Row(3,'x')];Row[] result=unpack(pack(rows));halt result[0].id*10+rows[0].id;";
    run(src,&[(0,Returned(word(83)))]);
}
