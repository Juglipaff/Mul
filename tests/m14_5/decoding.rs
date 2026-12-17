use super::*;
use ethabi::{Token,Uint,encode};

macro_rules! decoded {
    ($($name:ident: $src:literal, $tokens:expr => $expected:expr;)+) => {$(
        #[test]
        fn $name() {
            decode($src,&encode($tokens),Returned($expected));
        }
    )+};
}

decoded! {
    single_word: "uint x=(uint256).decode(raw);halt x;", &[uint(42)] => word(42);
    all_bits: "uint x=(uint256).decode(raw);halt x;", &[Token::Uint(Uint::MAX)] => vec![255;32];
    negative_narrow: "sint x=(int8).decode(raw);halt x;", &[Token::Int(Uint::MAX)] => vec![255;32];
    address_only: "address x=(address).decode(raw);halt x;", &[Token::Address(runtime::USER.into())] => runtime::USER.to_vec();
    mixed_packed_outputs: "struct R {bool ok;address who;uint amount;}
        (bool b,address a,uint n)=(bool,address,uint16).decode(raw);halt R(b,a,n);",
        &[Token::Bool(true),Token::Address(runtime::VM.into()),uint(65535)] =>
        [vec![1],runtime::VM.to_vec(),word(65535)].concat();
    zero_length_bytes: "bytes x=(bytes).decode(raw);halt x;", &[blob(&[])] => bytes(&[]);
    binary_string: "bytes x=(string).decode(raw);halt x;", &[blob(&[0,255,128])] => bytes(&[0,255,128]);
    all_empty_tails: "(bytes x,bytes y,bytes z)=(bytes,string,bytes).decode(raw);halt concat(x,concat(y,z));",
        &[blob(&[]),blob(&[]),blob(&[])] => bytes(&[]);
    fixed_array_words: "uint[3] xs=(uint256[3]).decode(raw);halt xs;",
        &[Token::FixedArray(vec![uint(2),uint(3),uint(7)])] => [word(2),word(3),word(7)].concat();
    dynamic_array_words: "uint[] xs=(uint256[]).decode(raw);halt xs;",
        &[Token::Array(vec![uint(2),uint(3),uint(7)])] => sequence(&[word(2),word(3),word(7)]);
    empty_array: "bytes[] xs=(bytes[]).decode(raw);halt xs;", &[Token::Array(vec![])] => sequence(&[]);
    fixed_array_dynamic_members: "bytes[2] xs=(bytes[2]).decode(raw);halt xs;",
        &[Token::FixedArray(vec![blob(&[]),blob(b"x")])] => bytes(&[bytes(&[]),bytes(b"x")].concat());
    dynamic_array_of_fixed_bytes: "bytes[] xs=(bytes3[]).decode(raw);halt xs;",
        &[Token::Array(vec![Token::FixedBytes(b"abc".to_vec()),Token::FixedBytes(b"xyz".to_vec())])] =>
        sequence(&[bytes(b"abc"),bytes(b"xyz")]);
    ragged_array_with_empty_child: "uint[][] xs=(uint256[][]).decode(raw);halt xs;",
        &[Token::Array(vec![Token::Array(vec![uint(3)]),Token::Array(vec![]),Token::Array(vec![uint(5),uint(7)])])] =>
        sequence(&[sequence(&[word(3)]),sequence(&[]),sequence(&[word(5),word(7)])]);
    tuple_array_with_multiple_offset_bases: "struct R {uint id;bytes b;}R[] xs=((uint256,bytes)[]).decode(raw);halt xs;",
        &[Token::Array(vec![Token::Tuple(vec![uint(7),blob(b"x")]),Token::Tuple(vec![uint(9),blob(b"yz")])])] =>
        sequence(&[bytes(&[word(7),bytes(b"x")].concat()),bytes(&[word(9),bytes(b"yz")].concat())]);
    head_after_static_aggregate: "(bytes b,uint[2] a,bytes c)=(bytes,uint256[2],bytes).decode(raw);
        halt concat(c,concat(bytes(a[1]),b));",
        &[blob(b"ab"),Token::FixedArray(vec![uint(11),uint(22)]),blob(b"z")] =>
        bytes(&[b"z".to_vec(),word(22),b"ab".to_vec()].concat());
    nominal_nested_tuple: "struct P {uint x;bytes tag;}struct S {bytes label;P p;}
        S s=(S).decode(raw);halt concat(s.label,concat(s.p.tag,bytes(s.p.x)));",
        &[Token::Tuple(vec![blob(b"A"),Token::Tuple(vec![uint(77),blob(b"B")])])] =>
        bytes(&[b"AB".to_vec(),word(77)].concat());
    decoded_array_independent_of_source: "uint[] xs=(uint256[]).decode(raw);xs[0]=99;push(xs,5);
        uint[] ys=(uint256[]).decode(raw);halt xs[0]*100+ys[0];",
        &[Token::Array(vec![uint(7)])] => word(9907);
    decoded_bytes_outlive_input: "bytes x=(bytes).decode(raw);raw=0x;halt x;", &[blob(b"keep")] => bytes(b"keep");
    decoded_tuple_independent_after_copy: "struct S {uint[] xs;bytes b;}S a=(S).decode(raw);S b=a;
        b.xs[0]=9;b.b='new';halt concat(a.b,bytes(a.xs[0]));",
        &[Token::Tuple(vec![Token::Array(vec![uint(5)]),blob(b"old")])] => bytes(&[b"old".to_vec(),word(5)].concat());
    two_decodes_preserve_both_results: "(bytes a,uint x)=(bytes,uint256).decode(raw);
        (bytes b,uint y)=(bytes,uint256).decode(raw);halt concat(concat(a,b),bytes(x+y));",
        &[blob(b"x"),uint(5)] => bytes(&[b"xx".to_vec(),word(10)].concat());
}

#[test]
fn decoding_from_non_word_aligned_slice() {
    let data = encode(&[uint(23),blob(b"binary")]);
    for offset in [1usize,3,4,19,31,32,33] {
        let input = [vec![255;offset],data.clone(),vec![255;9]].concat();
        let src = format!("bytes packed={};bytes raw=slice(packed,callvalue(),{});
            (uint n,bytes b)=(uint256,bytes).decode(raw);halt concat(bytes(n),b);",literal(&input),data.len());
        run(&src,&[(offset as u128,Returned(bytes(&[word(23),b"binary".to_vec()].concat())))]);
    }
}

#[test]
fn all_fixed_byte_slots_strip_only_padding() {
    for n in 1usize..=32 {
        let mut b = vec![255;n];
        b[n-1]=0;
        let raw = encode(&[Token::FixedBytes(b.clone()),uint(9)]);
        decode(&format!("(bytes b,uint n)=(bytes{n},uint256).decode(raw);halt b;"),&raw,Returned(bytes(&b)));
    }
}

#[test]
fn exact_outer_length_is_required_even_for_zero_outputs() {
    decode("().decode(raw);halt 1;",&[],Returned(word(1)));
    rejects("().decode(raw);halt 1;",&word(0));
}
