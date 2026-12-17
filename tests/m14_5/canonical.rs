use super::*;
use ethabi::{Token,encode};

const PAIR: &str = "(bytes a,bytes b)=(bytes,bytes).decode(raw);halt concat(a,b);";
const ROWS: &str = "bytes[] rows=(bytes[]).decode(raw);halt rows;";
const SINGLE: &str = "bytes data=(bytes).decode(raw);halt data;";

#[test]
fn reject_every_truncated_region_and_trailing_data() {
    let raw = encode(&[blob(b"abc"),blob(&[255;33])]);
    decode(PAIR,&raw,Returned(bytes(&[b"abc".to_vec(),vec![255;33]].concat())));
    for n in [0,1,4,20,31,32,33,63,64,65,95,96,98,99,127,128,159,160,192,193,raw.len()-1] {
        rejects(PAIR,&raw[..n]);
    }
    for extra in [vec![0],vec![255],word(0),word(5)] {
        rejects(PAIR,&[raw.clone(),extra].concat());
    }
}

#[test]
fn reject_overlapping_reversed_gapped_and_unaligned_tails() {
    let raw = encode(&[blob(b"a"),blob(b"b")]);
    for (first,second) in [(0,128),(32,128),(64,64),(64,96),(128,64),(65,128),(64,129),(64,160),(64,192)] {
        rejects(PAIR,&replace_word(&replace_word(&raw,0,first),1,second));
    }
    let mut gap = replace_word(&raw,1,160);
    gap.splice(128..128,word(0));
    rejects(PAIR,&gap);
    let mut shared = replace_word(&raw,1,64);
    shared.truncate(128);
    rejects(PAIR,&shared);
}

#[test]
fn reject_dirty_padding_in_each_tail_even_when_unused() {
    let raw = encode(&[blob(b"x"),blob(b"y")]);
    for index in [97,127,161,191] {
        let mut bad = raw.clone();
        bad[index]=1;
        rejects("(bytes a,bytes b)=(bytes,bytes).decode(raw);halt 3;",&bad);
    }
}

#[test]
fn reject_full_width_offsets_lengths_and_counts_without_truncation() {
    let data = encode(&[blob(b"x")]);
    let rows = encode(&[Token::Array(vec![blob(b"x")])]);
    for (template,raw,positions) in [(SINGLE,data,vec![0,1]),(ROWS,rows,vec![0,1,2,3])] {
        for pos in positions {
            for byte in [0,15,27] {
                let mut bad = raw.clone();
                bad[pos*32+byte] |= 128;
                rejects(template,&bad);
            }
            let mut bad = raw.clone();
            bad[pos*32..pos*32+32].fill(255);
            rejects(template,&bad);
        }
    }
}

#[test]
fn offsets_for_dynamic_array_elements_start_after_count() {
    let raw = encode(&[Token::Array(vec![blob(b"a"),blob(b"yz")])]);
    decode(ROWS,&raw,Returned(sequence(&[bytes(b"a"),bytes(b"yz")])));
    for (pos,offset) in [(2,32),(2,96),(2,128),(3,64),(3,127),(3,160)] {
        rejects(ROWS,&replace_word(&raw,pos,offset));
    }
}

#[test]
fn empty_dynamic_values_still_own_their_length_words() {
    let raw = encode(&[blob(b""),blob(b"")]);
    decode(PAIR,&raw,Returned(bytes(b"")));
    rejects(PAIR,&replace_word(&raw,1,64));
    rejects(PAIR,&[word(64),word(64),word(0)].concat());
    rejects(SINGLE,&word(32));
    rejects(ROWS,&word(32));
}

#[test]
fn nested_struct_offsets_cannot_escape_their_tail() {
    let src = "struct R {uint x;bytes b;}(R row,bytes tail)=((uint256,bytes),bytes).decode(raw);halt row.b;";
    let raw = encode(&[Token::Tuple(vec![uint(5),blob(b"inner")]),blob(b"outer")]);
    decode(src,&raw,Returned(bytes(b"inner")));
    for relative in [0,32,63,65,96,128,192] {
        rejects(src,&replace_word(&raw,3,relative));
    }
}

#[test]
fn fixed_array_of_dynamic_values_has_no_count_word() {
    let src = "bytes[2] values=(bytes[2]).decode(raw);halt values[0];";
    let raw = encode(&[Token::FixedArray(vec![blob(b"first"),blob(b"second")])]);
    decode(src,&raw,Returned(bytes(b"first")));
    rejects(src,&encode(&[Token::Array(vec![blob(b"first"),blob(b"second")])]));
    rejects(src,&replace_word(&raw,2,64));
}

#[test]
fn static_and_dynamic_arrays_validate_every_member() {
    for pos in 0..4 {
        let mut items = vec![uint(1);4];
        items[pos]=uint(256);
        rejects("uint[4] a=(uint8[4]).decode(raw);halt a[0];",&encode(&[Token::FixedArray(items.clone())]));
        rejects("uint[] a=(uint8[]).decode(raw);halt a[0];",&encode(&[Token::Array(items)]));
    }
}

#[test]
fn dynamic_word_array_count_must_match_exact_payload() {
    let raw = encode(&[Token::Array(vec![uint(2),uint(4)])]);
    let src = "uint[] xs=(uint256[]).decode(raw);halt len(xs);";
    decode(src,&raw,Returned(word(2)));
    for count in [0,1,3,u32::MAX as u128,1u128<<32] {
        rejects(src,&replace_word(&raw,1,count));
    }
}

#[test]
fn static_head_does_not_accept_prefixes_or_suffixes() {
    let src = "(uint a,uint b)=(uint256,uint256).decode(raw);halt a;";
    let raw = encode(&[uint(7),uint(9)]);
    for n in [0,4,31,32,33,63] { rejects(src,&raw[..n]); }
    rejects(src,&[raw.clone(),vec![0]].concat());
    rejects(src,&[raw,word(0)].concat());
}

#[test]
fn every_narrow_integer_requires_canonical_extension() {
    for n in 1usize..32 {
        let bits = n*8;
        let mut unsigned = vec![0;32];
        unsigned[31-n]=1;
        rejects(&format!("uint x=(uint{bits}).decode(raw);halt x;"),&unsigned);
        let mut negative = vec![0;32];
        negative[32-n..].fill(255);
        let src = format!("sint x=(int{bits}).decode(raw);halt x;");
        rejects(&src,&negative);
        let mut positive = vec![255;32];
        positive[32-n..].fill(0);
        rejects(&src,&positive);
        decode(&src,&[255;32],Returned(vec![255;32]));
    }
}

#[test]
fn noncanonical_scalar_words_are_rejected_even_if_reencoded() {
    for (slot,ty,raw) in [
        ("bool","bool",word(2)),
        ("bool","bool",vec![255;32]),
        ("address","address",vec![255;32]),
        ("bytes4","bytes",word(1)),
        ("int8","sint",word(255)),
        ("uint8","uint",word(256)),
    ] {
        rejects(&format!("{ty} x=({slot}).decode(raw);halt ({slot}).encode(x);"),&raw);
    }
}

#[test]
fn every_fixed_byte_padding_region_is_checked() {
    for n in 1usize..32 {
        let src = format!("bytes x=(bytes{n}).decode(raw);halt x;");
        for i in [n,31] {
            let mut raw = vec![0;32];
            raw[i]=1;
            rejects(&src,&raw);
        }
    }
}

#[test]
fn correct_length_does_not_imply_matching_schema() {
    run("bytes b=(uint256).encode(callvalue());bool ok=(bool).decode(b);halt ok;",
        &[(1,Returned(vec![1])),(2,Reverted(vec![]))]);
    run("bytes b=(bytes).encode('ab');uint[] a=(uint256[]).decode(b);halt a;",&[(0,Reverted(vec![]))]);
}

#[test]
fn malformed_data_on_skipped_path_never_reverts_early() {
    run("if(callvalue()==0){halt 7;}uint x=(uint256).decode(0x01);halt x;",
        &[(0,Returned(word(7))),(1,Reverted(vec![]))]);
}
