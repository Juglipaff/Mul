use super::*;
use ethabi::{Token,Uint};

cases! {
    zero_slots: "halt ().encode();", 0 => Returned(bytes(b""));
    scalar: "halt (uint256).encode(callvalue());", u128::MAX => encoded(&[uint(u128::MAX)]);
    full_word: "halt (uint256).encode(~callvalue());", 0 => encoded(&[Token::Uint(Uint::MAX)]);
    greater_than_128_bits: "halt (uint256).encode((1<<219)+callvalue());", 7 =>
        encoded(&[Token::Uint((Uint::one()<<219)+Uint::from(7u8))]);
    sign_extension: "halt (int8,int256).encode(-128,-sint(callvalue()));", 1 =>
        encoded(&[Token::Int(Uint::MAX-Uint::from(127u8)),Token::Int(Uint::MAX)]);
    address_and_flag_alignment: "halt (address,bool,uint8,address,bool).encode(caller(),true,callvalue(),self(),false);", 255 =>
        encoded(&[Token::Address(runtime::USER.into()),Token::Bool(true),uint(255),Token::Address(runtime::VM.into()),Token::Bool(false)]);
    left_and_right_padding: "halt (uint16,bytes2,bytes1,uint8).encode(258,0x0102,0xff,255);", 0 =>
        encoded(&[uint(258),Token::FixedBytes(vec![1,2]),Token::FixedBytes(vec![255]),uint(255)]);
    empty_dynamic_slots: "halt (bytes,string,bytes).encode(0x,'',0x);", 0 =>
        encoded(&[blob(&[]),Token::String(String::new()),blob(&[])]);
    utf8_offsets_are_byte_counts: "halt (string,bytes,string).encode('ёж',0x00ff,'🦀');", 0 =>
        encoded(&[Token::String("ёж".into()),blob(&[0,255]),Token::String("🦀".into())]);
    binary_string_preserves_octets: "halt (string).encode(0xff0080);", 0 => encoded(&[blob(&[255,0,128])]);
    aliased_payload_has_distinct_tails: "bytes b=bytes(callvalue());halt (bytes,bytes,bytes).encode(b,b,b);", 9 =>
        encoded(&[blob(&word(9)),blob(&word(9)),blob(&word(9))]);
    static_array_expands_head: "uint[3] a=[1,callvalue(),3];halt (bytes,uint256[3],bytes).encode('x',a,'yz');", 2 =>
        encoded(&[blob(b"x"),Token::FixedArray(vec![uint(1),uint(2),uint(3)]),blob(b"yz")]);
    static_tuple_expands_head: "struct P {uint x;bool ok;}halt (bytes,(uint64,bool),bytes).encode('a',P(callvalue(),true),'c');", 13 =>
        encoded(&[blob(b"a"),Token::Tuple(vec![uint(13),Token::Bool(true)]),blob(b"c")]);
    fixed_array_dynamic_members: "bytes[2] a=['a',0x];halt (bytes[2],uint256).encode(a,callvalue());", 7 =>
        encoded(&[Token::FixedArray(vec![blob(b"a"),blob(&[])]),uint(7)]);
    empty_arrays: "halt (uint256[],bytes[]).encode(uint[](),bytes[]());", 0 =>
        encoded(&[Token::Array(vec![]),Token::Array(vec![])]);
    dynamic_arrays_of_words: "uint[] a=[0,callvalue(),9];halt (uint256[],uint256[]).encode(a,a);", 5 =>
        encoded(&[Token::Array(vec![uint(0),uint(5),uint(9)]),Token::Array(vec![uint(0),uint(5),uint(9)])]);
    dynamic_array_of_static_tuples: "struct R {uint x;bool y;}R[] a=[R(5,true),R(7,false)];halt ((uint256,bool)[]).encode(a);", 0 =>
        encoded(&[Token::Array(vec![Token::Tuple(vec![uint(5),Token::Bool(true)]),Token::Tuple(vec![uint(7),Token::Bool(false)])])]);
    ragged_array: "uint[][] a=[[1,2],uint[](),[callvalue()]];halt (uint256[][]).encode(a);", 9 =>
        encoded(&[Token::Array(vec![Token::Array(vec![uint(1),uint(2)]),Token::Array(vec![]),Token::Array(vec![uint(9)])])]);
    nested_tuple_array: "struct R {uint x;bytes y;}struct Batch {bytes tag;R[] rows;}
        Batch b=Batch('t',[R(1,'x'),R(callvalue(),0x)]);halt (Batch,bytes).encode(b,'end');", 3 =>
        encoded(&[Token::Tuple(vec![blob(b"t"),Token::Array(vec![
            Token::Tuple(vec![uint(1),blob(b"x")]),Token::Tuple(vec![uint(3),blob(&[])])])]),blob(b"end")]);
    nested_encoded_bytes: "halt (bytes,uint256).encode((uint256,bytes).encode(callvalue(),'x'),7);", 5 =>
        encoded(&[blob(&ethabi::encode(&[uint(5),blob(b"x")])),uint(7)]);
    abi_in_revert: "revert (uint256,bytes).encode(callvalue(),'oops');", 12 =>
        Reverted(bytes(&ethabi::encode(&[uint(12),blob(b"oops")])));
    raw_abi_length_excludes_mul_prefix: "halt len((uint256,bytes).encode(7,'x'));", 0 => Returned(word(128));
    slice_only_sees_abi_payload: "halt slice((uint256,bytes).encode(1,'foo'),96,3);", 0 => Returned(bytes(b"foo"));
    two_encodes_keep_old_snapshot: "uint[] a=[1,2];bytes old=(uint256[]).encode(a);a[1]=callvalue();
        bytes next=(uint256[]).encode(a);halt concat(old,next);", 8 =>
        Returned(bytes(&[ethabi::encode(&[Token::Array(vec![uint(1),uint(2)])]),ethabi::encode(&[Token::Array(vec![uint(1),uint(8)])])].concat()));
    narrow_last_element_still_checked: "uint[] xs=[1,2,callvalue()];halt (uint8[]).encode(xs);", 256 => Reverted(vec![]);
    bad_width_in_tail: "bytes[] xs=['ab','c'];halt (bytes2[]).encode(xs);", 0 => Reverted(vec![]);
    invalid_static_tuple_member: "struct P {bool b;sint n;}halt ((bool,int8)).encode(P(true,-129));", 0 => Reverted(vec![]);
}

#[test]
fn padding_and_offsets_at_word_boundaries() {
    for n in [0usize,1,19,20,31,32,33,63,64,65,255,256,257,1024,4097] {
        let data: Vec<_> = (0..n).map(|i| (i*73+19) as u8).collect();
        let source = format!("bytes data={};halt (uint256,bytes,bytes,bytes).encode(callvalue(),data,0x,'end');",literal(&data));
        run(&source,&[(n as u128,encoded(&[uint(n as u128),blob(&data),blob(&[]),blob(b"end")]))]);
    }
}

#[test]
fn every_fixed_bytes_width_zero_pads_on_right() {
    for n in 1usize..=32 {
        let data: Vec<_> = (1..=n as u8).collect();
        let src = format!("bytes b={};halt (bytes{n},uint256).encode(b,callvalue());",literal(&data));
        run(&src,&[(255,encoded(&[Token::FixedBytes(data),uint(255)]))]);
    }
}

#[test]
fn unaligned_prior_allocations_do_not_pollute_padding() {
    let src = "bytes prior=concat(0xffff,bytes(callvalue()));bytes a=slice(prior,0,1);
        bytes b=(bytes,bytes3,bytes).encode(a,0xffffff,a);halt concat(prior,b);";
    let old = [vec![255,255],word(17)].concat();
    let abi = ethabi::encode(&[blob(&[255]),Token::FixedBytes(vec![255;3]),blob(&[255])]);
    run(src,&[(17,Returned(bytes(&[old,abi].concat())))]);
}
