#[path = "common/runtime.rs"]
mod runtime;
#[path = "common/analysis.rs"]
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

mod layouts {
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
}

mod canonical {
    use super::*;
    use ethabi::{Token,encode};

    fn two_rows() -> Vec<u8> {
        encode(&[Token::Array(vec![row(5,b"x"),row(7,b"yz")])])
    }

    fn reject_rows(raw: &[u8]) {
        rejects(&format!("{ROWS}halt rows[0].id;"),raw);
    }

    #[test]
    fn independent_head_and_tail_bases() {
        let wire=two_rows();
        let expected=[word(32),word(2),word(64),word(192),
            word(5),word(64),word(1),[b"x".to_vec(),vec![0;31]].concat(),
            word(7),word(64),word(2),[b"yz".to_vec(),vec![0;30]].concat()].concat();
        assert_eq!(wire,expected);
        decode(&format!("{ROWS}halt rows[0].id;"),&wire,Returned(word(5)));
    }

    macro_rules! corrupt {
        ($($name:ident: $index:expr => $value:expr;)+) => {$(
            #[test]
            fn $name() {
                reject_rows(&replace_word(&two_rows(),$index,$value));
            }
        )+};
    }

    corrupt! {
        top_level_points_into_head: 0 => 0;
        top_level_unaligned: 0 => 33;
        count_omits_row: 1 => 1;
        count_exceeds_frame: 1 => 3;
        first_element_points_into_offsets: 2 => 32;
        first_element_uses_count_as_base: 2 => 96;
        sibling_alias: 3 => 64;
        sibling_starts_inside_previous_tail: 3 => 160;
        sibling_unaligned: 3 => 193;
        sibling_gap: 3 => 224;
        field_offset_into_tuple: 5 => 32;
        field_offset_points_at_sibling: 5 => 128;
        field_length_crosses_sibling: 6 => 33;
        unused_tuple_field_offset: 9 => 96;
        last_tail_overrun: 10 => 33;
    }

    #[test]
    fn full_width_count_length_and_offset_overflow() {
        for pos in [0,1,2,3,5,6,9,10] {
            for shift in [0,15,27] {
                let mut wire=two_rows();
                wire[pos*32+shift]|=128;
                reject_rows(&wire);
            }
            let mut wire=two_rows();
            wire[pos*32..pos*32+32].fill(255);
            reject_rows(&wire);
        }
    }

    #[test]
    fn physically_valid_gap_is_not_canonical() {
        let mut raw=replace_word(&two_rows(),3,224);
        raw.splice(256..256,word(0));
        reject_rows(&raw);
    }

    #[test]
    fn shared_tail_with_exact_consumption_rejected() {
        let mut raw=replace_word(&two_rows(),3,64);
        raw.truncate(256);
        reject_rows(&raw);
    }

    #[test]
    fn reversed_equally_sized_siblings_rejected() {
        reject_rows(&replace_word(&replace_word(&two_rows(),2,192),3,64));
    }

    #[test]
    fn truncated_heads_tails_and_padding_rejected() {
        let raw=two_rows();
        for n in [0,1,31,32,63,64,95,96,127,128,159,191,192,223,224,225,255,256,287,319,351,352,354,383] {
            reject_rows(&raw[..n]);
        }
    }

    #[test]
    fn trailing_data_rejected_even_for_length_only_consumer() {
        for extra in [vec![0],vec![255],word(0),two_rows()] {
            rejects(&format!("{ROWS}halt len(rows);"),&[two_rows(),extra].concat());
        }
    }

    #[test]
    fn dirty_padding_rejected_for_every_consumption_mode() {
        for pos in [225,255,354,383] {
            let mut bad=two_rows();
            bad[pos]=1;
            for exit in ["halt 1;","halt len(rows);","halt rows[0].id;","halt rows[1].memo;",
                "halt (Row[]).encode(rows);","halt keccak((Row[]).encode(rows));"] {
                rejects(&format!("{ROWS}{exit}"),&bad);
            }
        }
    }

    #[test]
    fn partial_static_tuple_decode_validates_all_scalars() {
        let src="struct Item {uint id;bool flag;address maker;sint delta;bytes tag;}
        Item[] xs=((uint8,bool,address,int8,bytes3)[]).decode(raw);halt xs[0].id;";
        let item=Token::Tuple(vec![uint(9),Token::Bool(true),Token::Address(runtime::USER.into()),
            Token::Int(ethabi::Uint::MAX),Token::FixedBytes(vec![1,2,3])]);
        let raw=encode(&[Token::Array(vec![item.clone(),item])]);
        decode(src,&raw,Returned(word(9)));
        for (index,byte) in [(7,30),(8,31),(9,11),(10,0),(11,3)] {
            let mut bad=raw.clone();
            bad[index*32+byte]^=2;
            rejects(src,&bad);
        }
    }

    #[test]
    fn nested_empty_tail_cannot_share_length_word() {
        let src="bytes[][] xs=(bytes[][]).decode(raw);halt len(xs[1]);";
        let raw=encode(&[Token::Array(vec![Token::Array(vec![]),Token::Array(vec![])])]);
        decode(src,&raw,Returned(word(0)));
        let mut bad=replace_word(&raw,3,64);
        bad.truncate(bad.len()-32);
        rejects(src,&bad);
    }

    #[test]
    fn static_aggregate_preceding_dynamic_tail_contributes_full_width() {
        let src="(uint[3] ids,bytes[] tags)=(uint256[3],bytes[]).decode(raw);halt ids[1];";
        let raw=encode(&[Token::FixedArray(vec![uint(1),uint(2),uint(3)]),Token::Array(vec![blob(b"a")])]);
        decode(src,&raw,Returned(word(2)));
        for offset in [32,64,96,127,129,160] { rejects(src,&replace_word(&raw,3,offset)); }
    }

    #[test]
    fn fixed_array_dynamic_offsets_have_no_count_prefix() {
        let src="struct Row {uint id;bytes memo;}Row[2] xs=(Row[2]).decode(raw);halt xs[1].id;";
        let raw=encode(&[Token::FixedArray(vec![row(2,b"abc"),row(3,b"def")])]);
        decode(src,&raw,Returned(word(3)));
        for (pos,offset) in [(1,32),(1,96),(2,160),(2,224),(4,96),(8,32)] {
            rejects(src,&replace_word(&raw,pos,offset));
        }
    }

    #[test]
    fn untrusted_second_result_is_revalidated() {
        let valid=two_rows();
        let mut dirty=valid.clone();
        dirty[383]=1;
        let src=format!("struct Row {{uint id;bytes memo;}}bytes raw={};Row[] a=(Row[]).decode(raw);
        if(callvalue()!=0){{raw={};}}Row[] b=(Row[]).decode(raw);halt a[0].id+b[1].id;",
            payload(&valid),payload(&dirty));
        run(&src,&[(0,Returned(word(12))),(1,Reverted(vec![]))]);
    }

    #[test]
    fn corrupt_unselected_external_tail_reverts() {
        let mut bad=two_rows();
        bad[383]=255;
        let src=format!("(bool ok,bytes raw)=call({},0,{});if(!ok){{revert 'call';}}
        {ROWS}halt rows[0].id;",literal(&runtime::ECHO),payload(&bad));
        run(&src,&[(0,Reverted(vec![]))]);
    }
}

mod workflows {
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
}

mod properties {
    use super::*;
    use ethabi::{Token,encode};
    use proptest::prelude::*;

    fn data() -> impl Strategy<Value=Vec<u8>> {
        prop_oneof![0usize..97,prop::sample::select(vec![0usize,1,19,20,21,31,32,33,63,64,65,127,128,129])]
            .prop_flat_map(|n|prop::collection::vec(any::<u8>(),n))
    }

    fn records(min: usize) -> impl Strategy<Value=Vec<(u128,Vec<u8>)>> {
        prop::collection::vec((any::<u128>(),data()),min..=5)
    }

    proptest! {
        #![proptest_config(ProptestConfig {cases:24,max_shrink_iters:24,failure_persistence:None,..Default::default()})]

        #[test]
        fn record_encoding_matches_reference(xs in records(0)) {
            let src=format!("{}halt (Row[]).encode(rows);",rows_source(&xs));
            run(&src,&[(0,encoded(&[rows_token(&xs)]))]);
        }

        #[test]
        fn reference_frames_decode_to_exact_values(xs in records(0)) {
            let raw=encode(&[rows_token(&xs)]);
            decode(&format!("{ROWS}halt rows;"),&raw,Returned(rows_value(&xs)));
        }

        #[test]
        fn random_access_uses_element_relative_base(xs in records(1), pick in 0usize..100) {
            let i=pick%xs.len();
            let raw=encode(&[rows_token(&xs)]);
            let src=format!("bytes raw={};{ROWS}halt rows[callvalue()].memo;",payload(&raw));
            run(&src,&[(i as u128,Returned(bytes(&xs[i].1)))]);
        }

        #[test]
        fn replacing_tail_relocates_successors_without_changing_source(
            mut xs in records(1), pick in 0usize..100, next in data()
        ) {
            let i=pick%xs.len();
            let raw=encode(&[rows_token(&xs)]);
            let src=format!("bytes raw={};{ROWS}rows[callvalue()].memo={};
            halt concat((Row[]).encode(rows),raw);",payload(&raw),payload(&next));
            xs[i].1=next;
            run(&src,&[(i as u128,Returned(bytes(&[encode(&[rows_token(&xs)]),raw].concat())))]);
        }

        #[test]
        fn expanded_head_between_dynamic_tails(a in data(), b in data(), x in any::<u64>()) {
            let src=format!("uint[2] pair=[callvalue(),42];halt (bytes,uint256[2],bytes).encode({},pair,{});",
                payload(&a),payload(&b));
            let args=[blob(&a),Token::FixedArray(vec![uint(x.into()),uint(42)]),blob(&b)];
            run(&src,&[(x.into(),encoded(&args))]);
            decode("(bytes a,uint[2] pair,bytes b)=(bytes,uint256[2],bytes).decode(raw);
            halt concat(concat(b,bytes(pair[0])),a);",&encode(&args),Returned(bytes(&[b,word(x.into()),a].concat())));
        }

        #[test]
        fn ragged_arrays_retain_empty_children(groups in prop::collection::vec(prop::collection::vec(any::<u32>(),0..5),1..5)) {
            let init=groups.iter().map(|g|if g.is_empty() {"uint[]()".to_owned()} else {
                format!("[{}]",g.iter().map(u32::to_string).collect::<Vec<_>>().join(","))
            }).collect::<Vec<_>>().join(",");
            let token=Token::Array(groups.iter().map(|g|Token::Array(g.iter().map(|&n|uint(n.into())).collect())).collect());
            let args=[token];
            run(&format!("uint[][] xs=[{init}];halt (uint256[][]).encode(xs);"),&[(0,encoded(&args))]);
            let items=groups.iter().map(|g|sequence(&g.iter().map(|&n|word(n.into())).collect::<Vec<_>>())).collect::<Vec<_>>();
            decode("uint[][] xs=(uint256[][]).decode(raw);halt xs;",&encode(&args),Returned(sequence(&items)));
        }

        #[test]
        fn runtime_split_and_repeated_tails(data in data(), seed in 0usize..256) {
            let src=format!("bytes raw={};bytes a=slice(raw,0,callvalue());
            bytes b=slice(raw,callvalue(),len(raw)-callvalue());bytes[] xs=[b,a,b];
            halt (bytes[],bytes).encode(xs,a);",payload(&data));
            let cases=[0,seed%(data.len()+1),data.len()].map(|i|{
                let (a,b)=data.split_at(i);
                (i as u128,encoded(&[Token::Array(vec![blob(b),blob(a),blob(b)]),blob(a)]))
            });
            run(&src,&cases);
        }

        #[test]
        fn call_roundtrip_preserves_all_fields(xs in records(0), tag in data()) {
            let src=format!("{}(bool ok,bytes raw)=call({},0,(Row[],bytes).encode(rows,{}));
            if(!ok){{revert;}}(Row[] out,bytes label)=(Row[],bytes).decode(raw);
            halt (bytes,Row[]).encode(label,out);",rows_source(&xs),literal(&runtime::ECHO),payload(&tag));
            run(&src,&[(0,encoded(&[blob(&tag),rows_token(&xs)]))]);
        }

        #[test]
        fn noncanonical_element_offset_rejected(xs in records(1), seed in 0usize..100, delta in 1u128..64) {
            let raw=encode(&[rows_token(&xs)]);
            let index=2+seed%xs.len();
            let old=u128::from_be_bytes(raw[index*32+16..index*32+32].try_into().unwrap());
            let body=format!("{ROWS}halt len(rows);");
            decode(&body,&raw,Returned(word(xs.len() as u128)));
            rejects(&body,&replace_word(&raw,index,old+delta));
        }

        #[test]
        fn unobserved_padding_still_checked(mut xs in records(1), dirty in 1u8..=255) {
            xs.push((9,vec![1;33]));
            let mut raw=encode(&[rows_token(&xs)]);
            let body=format!("{ROWS}halt rows[0].id;");
            decode(&body,&raw,Returned(word(xs[0].0)));
            *raw.last_mut().unwrap()=dirty;
            rejects(&body,&raw);
        }

        #[test]
        fn every_proper_prefix_invalid(xs in records(0), seed in any::<usize>()) {
            let raw=encode(&[rows_token(&xs)]);
            rejects(&format!("{ROWS}halt 1;"),&raw[..seed%raw.len()]);
        }

        #[test]
        fn excess_bytes_never_accepted(xs in records(0), extra in prop::collection::vec(any::<u8>(),1..65)) {
            let mut raw=encode(&[rows_token(&xs)]);
            raw.extend(extra);
            rejects(&format!("{ROWS}halt len(rows);"),&raw);
        }

        #[test]
        fn dynamic_narrow_field_checks_before_encoding(memo in data(), n in 0u128..256, high in 1u128..65536) {
            let src=format!("struct Row {{uint id;bytes memo;}}Row[] rows=[Row(0,0x),Row(callvalue(),{})];
            halt ((uint8,bytes)[]).encode(rows);",payload(&memo));
            run(&src,&[(n,encoded(&[Token::Array(vec![row(0,&[]),row(n,&memo)])])),(n+high*256,Reverted(vec![]))]);
        }
    }
}

mod performance {
    use super::*;
    use ethabi::{Token, encode};
    use revm::primitives::hex;
    use sha3::{Digest, Keccak256};
    use proptest::prelude::*;
    use revm::primitives::Address;
    use serde_json::{Value, json};
    use std::{collections::BTreeMap, sync::OnceLock};

    mod engine {
        include!("../benches/performance/engine.rs");
    }

    mod hand {
        include!("../benches/performance/hand.rs");
    }

    mod workloads {
        include!("../benches/performance/workloads.rs");
    }

    use engine::Env;
    use workloads::Case;

    const FUNDS: u128 = 100_001;
    const RESERVE_IN: u128 = 1_000_000;
    const RESERVE_OUT: u128 = 2_000_000;

    fn num(n: u128) -> Token {
        Token::Uint(n.into())
    }

    fn address(a: Address) -> Token {
        Token::Address(ethabi::Address::from_slice(a.as_slice()))
    }

    fn selector(signature: &str) -> Vec<u8> {
        Keccak256::digest(signature.as_bytes())[..4].to_vec()
    }

    fn abi(signature: &str, args: &[Token]) -> Vec<u8> {
        [selector(signature),encode(args)].concat()
    }

    struct Fixture {
        env: Env,
        imports: BTreeMap<String,String>,
        cases: BTreeMap<String,Case>,
    }

    fn fixture() -> &'static Fixture {
        static FIXTURE: OnceLock<Fixture> = OnceLock::new();
        FIXTURE.get_or_init(|| {
            let (env, imports) = Env::fixture();
            let cases = workloads::all(&env).into_iter().map(|c| (c.name.clone(),c)).collect();
            Fixture {env,imports,cases}
        })
    }

    const FIELDS: [&str;6] = ["transaction gas","execution gas","program bytes","calldata gas","EVM steps","peak frame bytes"];

    #[derive(Clone,Copy,Debug)]
    struct Cost([u64;6]);

    impl Cost {
        fn read(metrics: &Value) -> Self {
            Self([&metrics["tx_gas"],&metrics["execution_gas"],&metrics["program"]["bytes"],
                &metrics["calldata_gas"],&metrics["steps"],&metrics["peak_frame_bytes"]]
                .map(|v| v.as_u64().expect("benchmark metric")))
        }

        fn excess(self, limit: Self) -> Vec<String> {
            FIELDS.iter().zip(self.0).zip(limit.0).filter_map(|((field,value),cap)| {
                (value>cap).then(|| format!("{field} {value} exceeds {cap}"))
            }).collect()
        }
    }

    const IDENTITY: &str = "0x0000000000000000000000000000000000000004";

    fn sample(src: &str, value: u128, expected: &[u8], calls: usize) -> (Cost,engine::Effects) {
        let case=Case {
            name:format!("complex ABI, value {value}, calls {calls}"),source:src.into(),
            value,expected:expected.to_vec(),calls,revert:false,hand:vec![],native:vec![],
        };
        let (m,effects)=fixture().env.measure(&case,"Mul",Some(&compile(src)));
        (Cost::read(&m),effects)
    }

    fn compare(src: &str, control: &str, value: u128, expected: &[u8], calls: usize, allowance: [u64;6]) {
        let (actual,effects)=sample(src,value,expected,calls);
        let (direct,reference)=sample(control,value,expected,calls);
        assert_eq!(effects,reference,"downstream effects: {src}");
        let limit=Cost(std::array::from_fn(|i|direct.0[i]+allowance[i]));
        let errors=actual.excess(limit);
        assert!(errors.is_empty(),"{}\nactual {actual:?}, control {direct:?}\n{src}",errors.join(", "));
    }
    fn workload(name: &str, src: Option<&str>) -> Cost {
        let f=fixture();
        let case=&f.cases[name];
        let imports:Vec<_>=f.imports.iter().map(|(k,v)|(k.as_str(),v.as_str())).collect();
        let code=linked(src.unwrap_or(&case.source),&imports);
        let (_,native)=f.env.measure(case,"Solidity",None);
        let (_,manual)=f.env.measure(case,"handwritten",Some(&case.hand));
        let (metrics,effects)=f.env.measure(case,"Mul",Some(&code));
        assert_eq!(effects,manual,"{name}: handwritten V1 effects");
        assert_eq!(effects,native,"{name}: Solidity effects");
        Cost::read(&metrics)
    }

    fn budget(n: usize, size: usize) -> [u64;6] {
        let n=n as u64;
        let size=size as u64;
        let execution=100_000+70_000*n+12*size;
        let program=1400+220*n;
        [execution+16*program,execution,program,16*program,execution/3,768+128*n+2*size]
    }

    fn records(n: usize, width: usize) -> Vec<(u128,Vec<u8>)> {
        (0..n).map(|i|(7+i as u128,pattern(width))).collect()
    }

    fn packing(xs: &[(u128,Vec<u8>)]) {
        let raw=encode(&[rows_token(xs)]);
        let src=format!("{}halt (Row[]).encode(rows);",rows_source(xs));
        compare(&src,&format!("halt {};",payload(&raw)),0,&bytes(&raw),0,budget(xs.len(),raw.len()));
    }

    fn projection(xs: &[(u128,Vec<u8>)], i: usize) {
        let raw=encode(&[rows_token(xs)]);
        let src=format!("bytes raw={};{ROWS}halt rows[callvalue()].id;",payload(&raw));
        let control=format!("halt {};",xs[i].0);
        let len=raw.len() as u64;
        let mut cap=budget(xs.len(),raw.len());
        cap[0]+=16*len;
        cap[2]+=len;
        cap[3]+=16*len;
        cap[5]=len+1024+64*xs.len() as u64;
        compare(&src,&control,i as u128,&word(xs[i].0),0,cap);
    }

    #[test]
    fn wide_tuple_overhead_over_flat_arguments() {
        let src="struct P {uint a;uint b;uint c;uint d;uint e;uint f;uint g;uint h;}
        P p=P(1,2,3,4,5,callvalue(),7,8);halt (P).encode(p);";
        let flat="halt (uint256,uint256,uint256,uint256,uint256,uint256,uint256,uint256).encode(1,2,3,4,5,callvalue(),7,8);";
        let args=(1..=8).map(num).collect::<Vec<_>>();
        compare(src,flat,6,&bytes(&encode(&args)),0,[60_000,52_000,640,8000,16_000,512]);
    }

    #[test]
    fn contiguous_address_path_with_static_neighbors() {
        let path=(1u8..=5).map(|i|Address::from([i;20])).collect::<Vec<_>>();
        let items=path.iter().map(|a|format!("{a:#x}")).collect::<Vec<_>>().join(",");
        let raw=encode(&[num(42),Token::Array(path.into_iter().map(address).collect()),num(99)]);
        let src=format!("address[] path=[{items}];halt (uint256,address[],uint256).encode(callvalue(),path,99);");
        compare(&src,&format!("halt {};",payload(&raw)),42,&bytes(&raw),0,
            [150_000,130_000,1600,20_000,40_000,1408]);
    }

    #[test]
    fn repeated_empty_tuple_tails_scale_with_count() {
        for n in [0,1,2,4,8,16] {
            packing(&records(n,0));
        }
    }

    #[test]
    fn padding_boundaries_keep_packing_cost_bounded() {
        for width in [1,31,32,33,63,64,65,257] {
            packing(&records(4,width));
        }
    }

    #[test]
    fn first_and_last_projection_validate_without_full_materialization() {
        for n in [1,4,8] {
            let xs=records(n,257);
            projection(&xs,0);
            projection(&xs,n-1);
        }
    }

    #[test]
    fn validated_reencoding_over_prebuilt_frame() {
        let raw=encode(&[rows_token(&records(6,65))]);
        let src=format!("bytes raw={};{ROWS}halt (Row[]).encode(rows);",payload(&raw));
        compare(&src,&format!("halt {};",payload(&raw)),0,&bytes(&raw),0,budget(6,raw.len()));
    }

    #[test]
    fn hashed_frame_has_bounded_overhead() {
        let xs=records(4,33);
        let raw=encode(&[rows_token(&xs)]);
        let src=format!("{}halt uint(keccak((Row[]).encode(rows)));",rows_source(&xs));
        let control=format!("halt uint(keccak({}));",payload(&raw));
        compare(&src,&control,0,&Keccak256::digest(&raw),0,budget(xs.len(),raw.len()));
    }

    #[test]
    fn direct_and_local_call_inputs_match_prebuilt_calldata() {
        let xs=records(5,31);
        let raw=encode(&[rows_token(&xs)]);
        let send=|arg:&str|format!("(bool ok,bytes ret)=call({IDENTITY},0,{arg});if(!ok){{revert;}}halt ret;");
        let control=send(&payload(&raw));
        for (init,arg) in [("","(Row[]).encode(rows)"),("bytes data=(Row[]).encode(rows);","data")] {
            let src=format!("{}{init}{}",rows_source(&xs),send(arg));
            compare(&src,&control,0,&bytes(&raw),1,budget(xs.len(),raw.len()));
        }
    }

    #[test]
    fn long_tail_cost_tracks_payload_without_growing_encoder() {
        let measure=|n:usize| {
            let data=pattern(n);
            let src=format!("bytes a=slice({},0,callvalue());halt (bytes,bytes).encode(a,'x');",payload(&data));
            let expected=bytes(&encode(&[blob(&data),blob(b"x")]));
            sample(&src,n as u128,&expected,0).0
        };
        let small=measure(33);
        let large=measure(4096);
        let growth=[125_000,55_000,4100,66_000,17_000,4*4096+256];
        let limit=Cost(std::array::from_fn(|i|small.0[i]+growth[i]));
        let errors=large.excess(limit);
        assert!(errors.is_empty(),"{}",errors.join(", "));
    }

    #[test]
    fn repeated_encoding_reuses_temporary_workspace() {
        let src="struct Row {uint id;bytes memo;}Row[] rows=[Row(7,'a'),Row(8,'b')];
        uint i=0;uint total=0;while{if(i==callvalue()){break;}rows[1].id=i;
        total=total+len((Row[]).encode(rows));i=i+1;}halt total;";
        let size=encode(&[Token::Array(vec![row(7,b"a"),row(0,b"b")])]).len() as u128;
        let measure=|n|sample(src,n,&word(n*size),0).0;
        let first=measure(1);
        let many=measure(16);
        assert!(many.0[5]<=first.0[5]+256,"workspace grows: {first:?} -> {many:?}");
        assert!(many.0[1]<=first.0[1]+15*200_000,"loop cost: {first:?} -> {many:?}");
    }

    fn transaction(name: &str, ceiling: u64) {
        let cost=workload(name,None);
        assert!(cost.0[0]<=ceiling,"{name} exceeds {ceiling} transaction gas: {cost:?}");
    }

    #[test]
    fn swap_v2_path_and_dynamic_return() {
        transaction("swap_v2",600_000);
    }

    #[test]
    fn swap_v3_wide_tuple() {
        transaction("swap_v3",300_000);
    }

    #[test]
    fn eight_order_batch() {
        transaction("batch/8",1_500_000);
    }

    #[test]
    fn marginal_batch_cost_and_workspace() {
        let mut previous=workload("batch/1",None);
        for n in [2u64,4,8] {
            let current=workload(&format!("batch/{n}"),None);
            let more=n/2;
            let growth=[145_000*more,145_000*more,0,0,45_000*more,512*more];
            let limit=Cost(std::array::from_fn(|i|previous.0[i]+growth[i]));
            let errors=current.excess(limit);
            assert!(errors.is_empty(),"batch/{} -> batch/{n}: {}",n/2,errors.join(", "));
            previous=current;
        }
    }

    #[test]
    fn invalid_final_tail_rolls_back_transfer_and_events() {
        let case=&fixture().cases["rollback"];
        let prefix=case.source.strip_suffix("revert;").unwrap();
        let mut raw=encode(&[Token::Array(vec![row(1,b"a"),row(2,b"b")])]);
        *raw.last_mut().unwrap()=255;
        let src=format!("{prefix}bytes raw={};{ROWS}halt rows[0].id;",payload(&raw));
        workload("rollback",Some(&src));
    }

    proptest! {
        #![proptest_config(ProptestConfig {cases:12,max_shrink_iters:12,failure_persistence:None,..Default::default()})]

        #[test]
        fn heterogeneous_tuple_packing_cost(xs in prop::collection::vec((any::<u128>(),prop::collection::vec(any::<u8>(),0..97)),0..9)) {
            packing(&xs);
        }

        #[test]
        fn projection_cost_independent_of_selected_payload(xs in prop::collection::vec((any::<u128>(),prop::collection::vec(any::<u8>(),0..161)),1..9), pick in 0usize..100) {
            projection(&xs,pick%xs.len());
        }
    }

    mod budget_checks {
        include!("common/cost.rs");
    }
}

