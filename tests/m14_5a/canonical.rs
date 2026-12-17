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
