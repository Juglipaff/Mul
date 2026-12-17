use super::*;
use ethabi::{Token,Uint,encode};
use sha3::{Digest,Keccak256};

cases! {
    wide_static_struct: "struct Swap {address token;address out;uint fee;address to;uint expiry;uint n;uint min;uint price;}
        Swap p=Swap(self(),caller(),3000,caller(),4000000000,callvalue(),1,0);
        halt ((address,address,uint24,address,uint256,uint256,uint256,uint160)).encode(p);", 17 =>
        encoded(&[Token::Tuple(vec![Token::Address(runtime::VM.into()),Token::Address(runtime::USER.into()),
            uint(3000),Token::Address(runtime::USER.into()),uint(4000000000),uint(17),uint(1),uint(0)])]);
    static_struct_inside_dynamic_head: "struct Pair {uint n;bool b;}Pair p=Pair(callvalue(),true);
        halt (bytes,Pair,bytes).encode('a',p,bytes(callvalue()));", 9 =>
        encoded(&[blob(b"a"),Token::Tuple(vec![uint(9),Token::Bool(true)]),blob(&word(9))]);
    expanded_fixed_head: "uint[3] a=[1,callvalue(),3];halt (bytes,uint256[3],bytes).encode('a',a,'b');", 2 =>
        encoded(&[blob(b"a"),Token::FixedArray(vec![uint(1),uint(2),uint(3)]),blob(b"b")]);
    dynamic_tuple_wrapped_once: "struct Row {uint id;bytes memo;}halt (Row).encode(Row(callvalue(),'tag'));", 9 =>
        encoded(&[row(9,b"tag")]);
    unwrapped_slots: "halt (uint256,bytes).encode(callvalue(),'tag');", 9 => encoded(&[uint(9),blob(b"tag")]);
    repeated_pointer_distinct_tails: "bytes b=concat('a',bytes(callvalue()));bytes[] a=[b,b];
        halt (bytes[],bytes,bytes[]).encode(a,b,a);", 9 => {
            let b=blob(&[vec![97],word(9)].concat());
            let xs=Token::Array(vec![b.clone(),b.clone()]);
            encoded(&[xs.clone(),b,xs])
        };
    empty_arrays_and_tuples: "struct Row {uint id;bytes memo;}Row[] rows=Row[]();bytes[] tags=bytes[]();
        halt (Row[],bytes[],Row).encode(rows,tags,Row(callvalue(),0x));", 0 =>
        encoded(&[Token::Array(vec![]),Token::Array(vec![]),row(0,&[])]);
    empty_children_of_ragged_array: "bytes[][] a=[bytes[](),[0x,bytes(callvalue())],bytes[]()];
        halt (bytes[][]).encode(a);", 3 => encoded(&[Token::Array(vec![Token::Array(vec![]),
            Token::Array(vec![blob(&[]),blob(&word(3))]),Token::Array(vec![])])]);
    fixed_array_dynamic_tuples: "struct Row {uint id;bytes memo;}Row[2] a=[Row(1,'a'),Row(callvalue(),0x)];
        halt (Row[2],bytes).encode(a,'z');", 5 =>
        encoded(&[Token::FixedArray(vec![row(1,b"a"),row(5,&[])]),blob(b"z")]);
    rows_with_fixed_children: "struct R {uint[2] ids;bytes memo;}R[] a=[R([1,2],'a'),R([3,callvalue()],'bc')];
        halt (R[]).encode(a);", 4 => encoded(&[Token::Array(vec![
            Token::Tuple(vec![Token::FixedArray(vec![uint(1),uint(2)]),blob(b"a")]),
            Token::Tuple(vec![Token::FixedArray(vec![uint(3),uint(4)]),blob(b"bc")])])]);
    nested_dynamic_structs: "struct Row {uint id;bytes memo;}struct Batch {bytes label;Row[] rows;}
        Batch[] batches=[Batch('one',[Row(callvalue(),'x')]),Batch('two',Row[]())];halt (Batch[]).encode(batches);", 7 =>
        encoded(&[Token::Array(vec![Token::Tuple(vec![blob(b"one"),Token::Array(vec![row(7,b"x")])]),
            Token::Tuple(vec![blob(b"two"),Token::Array(vec![])])])]);
    dynamic_head_and_binary_strings: "bytes[] names=[0xff00,0x,'abc'];halt (string[],bytes).encode(names,bytes(callvalue()));", 5 =>
        encoded(&[Token::Array(vec![blob(&[255,0]),blob(&[]),blob(b"abc")]),blob(&word(5))]);
    signed_and_fixed_width_fields: "struct Item {sint delta;bytes tag;bytes payload;}
        Item[] a=[Item(-sint(callvalue()),0x010203,'x')];halt ((int16,bytes3,bytes)[]).encode(a);", 2 =>
        encoded(&[Token::Array(vec![Token::Tuple(vec![Token::Int(Uint::MAX-Uint::one()),
            Token::FixedBytes(vec![1,2,3]),blob(b"x")])])]);
    full_width_nested_word: "struct Row {uint id;bytes memo;}Row[] a=[Row(~callvalue(),0xff)];halt (Row[]).encode(a);", 0 =>
        encoded(&[Token::Array(vec![Token::Tuple(vec![Token::Uint(Uint::MAX),blob(&[255])])])]);
    runtime_path: "address[] path=[self(),caller()];halt (uint256,address[],address).encode(callvalue(),path,caller());", 19 =>
        encoded(&[uint(19),Token::Array(vec![Token::Address(runtime::VM.into()),Token::Address(runtime::USER.into())]),
            Token::Address(runtime::USER.into())]);
    nested_bytes_encoding: "struct Row {uint id;bytes memo;}Row[] a=[Row(callvalue(),'a')];
        bytes b=(Row[]).encode(a);halt (bytes,bytes).encode(b,b);", 42 => {
            let inner=encode(&[Token::Array(vec![row(42,b"a")])]);
            encoded(&[blob(&inner),blob(&inner)])
        };
    revert_dynamic_frame: "bytes[] tags=['bad',bytes(callvalue())];revert (bytes[],uint256).encode(tags,callvalue());", 7 =>
        Reverted(bytes(&encode(&[Token::Array(vec![blob(b"bad"),blob(&word(7))]),uint(7)])));
    hash_uses_exact_wire: "struct Row {uint id;bytes memo;}Row[] rows=[Row(1,'x'),Row(callvalue(),'')];
        halt uint(keccak((Row[]).encode(rows)));", 8 =>
        Returned(Keccak256::digest(encode(&[Token::Array(vec![row(1,b"x"),row(8,&[])])])).to_vec());
}

#[test]
fn runtime_tail_boundaries_share_one_program() {
    let data=pattern(1025);
    let src=format!("bytes raw={};bytes a=slice(raw,0,callvalue());bytes b=slice(raw,callvalue(),len(raw)-callvalue());
        halt (bytes,uint256,bytes,bytes).encode(a,callvalue(),b,a);",payload(&data));
    let cases=[0,1,19,20,31,32,33,63,64,65,255,256,257,1023,1024,1025].map(|n|{
        let (a,b)=data.split_at(n);
        (n as u128,encoded(&[blob(a),uint(n as u128),blob(b),blob(a)]))
    });
    run(&src,&cases);
}

#[test]
fn runtime_count_including_empty() {
    let src="struct Row {uint id;bytes memo;}Row[] rows=Row[]();uint i=0;
        while{if(i==callvalue()){break;}push(rows,Row(i,slice(bytes(i),0,i)));i=i+1;}
        halt (Row[]).encode(rows);";
    let cases=[0,1,2,4,8].map(|n:u128|(n,encoded(&[Token::Array(
        (0..n).map(|i|row(i,&word(i)[..i as usize])).collect())])));
    run(src,&cases);
}

#[test]
fn wire_offsets_independent_of_prior_unaligned_allocations() {
    let src="bytes previous=slice(bytes(~callvalue()),0,callvalue());
        bytes[] xs=[previous,0x,previous];bytes wire=(bytes[],bytes).encode(xs,previous);
        halt concat(previous,wire);";
    for n in [0,1,4,15,19,20,28,31] {
        let data=vec![255;n];
        let raw=encode(&[Token::Array(vec![blob(&data),blob(&[]),blob(&data)]),blob(&data)]);
        run(src,&[(n as u128,Returned(bytes(&[data,raw].concat())))]);
    }
}

#[test]
fn decoded_row_values_and_projected_fields() {
    let rows=vec![(5,vec![]),(7,pattern(33)),(11,pattern(65))];
    let raw=encode(&[rows_token(&rows)]);
    decode(&format!("{ROWS}halt rows;"),&raw,Returned(rows_value(&rows)));
    decode(&format!("{ROWS}halt rows[1].memo;"),&raw,Returned(bytes(&rows[1].1)));
    decode(&format!("{ROWS}halt rows[0].id+rows[2].id;"),&raw,Returned(word(16)));
    decode(&format!("{ROWS}halt len(rows);"),&raw,Returned(word(3)));
}

#[test]
fn fixed_dynamic_array_followed_by_ragged_array() {
    let raw=encode(&[Token::FixedArray(vec![blob(b"x"),blob(b"yz")]),
        Token::Array(vec![Token::Array(vec![]),Token::Array(vec![uint(8),uint(9)])])]);
    decode("(bytes[2] a,uint[][] b)=(bytes[2],uint256[][]).decode(raw);
        halt concat(a[1],bytes(b[1][0]));",&raw,Returned(bytes(&[b"yz".to_vec(),word(8)].concat())));
}

#[test]
fn dynamic_projection_from_actual_return_data() {
    let raw=encode(&[Token::Array(vec![row(3,b"a"),row(7,b"second")])]);
    let src=format!("(bool ok,bytes raw)=call({},0,{});if(!ok){{revert;}}
        {ROWS}halt rows[callvalue()].memo;",literal(&runtime::ECHO),payload(&raw));
    run(&src,&[(0,Returned(bytes(b"a"))),(1,Returned(bytes(b"second"))),(2,Reverted(vec![]))]);
}
