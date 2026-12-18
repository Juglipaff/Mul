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
    let source = format!("bytes raw={};{template}",literal(raw));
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

mod encoding {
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
}

mod decoding {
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
}

mod canonical {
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
}

mod boundaries {
    use super::*;
    use ethabi::{ParamType, Token, encode, short_signature};
    use sha3::{Digest, Keccak256};

    const API: &str = r#"[
    {"type":"constructor","stateMutability":"nonpayable","inputs":[{"type":"uint256"},{"type":"bytes"}]},
    {"type":"function","name":"store","stateMutability":"nonpayable","inputs":[{"type":"uint256"},{"type":"bytes"}],"outputs":[{"type":"bool"},{"type":"bytes"}]},
    {"type":"function","name":"store","stateMutability":"nonpayable","inputs":[{"type":"address"}],"outputs":[{"type":"uint256"}]},
    {"type":"function","name":"ping","stateMutability":"view","inputs":[],"outputs":[]},
    {"type":"error","name":"Denied","inputs":[{"type":"uint256"},{"type":"bytes"}]}
]"#;

    fn api(body: &str, expected: Outcome) {
        let source = format!("import t from 'api.json';{body}");
        let code = linked(&source,&[("api.json",API)]);
        assert_eq!(execute(&code,7),expected,"{body}");
    }

    fn message(name: &str) -> Vec<u8> {
        let sig = short_signature(name,&[ParamType::Uint(256),ParamType::Bytes]);
        [sig.to_vec(),encode(&[uint(7),blob(b"abc")])].concat()
    }

    #[test]
    fn selector_is_outside_dynamic_offset_base() {
        api("halt t.store(uint256,bytes).encode(callvalue(),'abc');",Returned(bytes(&message("store"))));
        api("halt t.constructor(uint256,bytes).encode(callvalue(),'abc');",encoded(&[uint(7),blob(b"abc")]));
        api("revert t.Denied(uint256,bytes).encode(callvalue(),'abc');",Reverted(bytes(&message("Denied"))));
    }

    #[test]
    fn zero_arguments_emit_only_selector() {
        api("halt t.ping().encode();",Returned(bytes(&short_signature("ping",&[]))));
    }

    #[test]
    fn overload_retains_input_and_output_types() {
        let sig = short_signature("store",&[ParamType::Address]);
        let args = encode(&[Token::Address(runtime::USER.into())]);
        api("halt t.store(address).encode(caller());",Returned(bytes(&[sig.to_vec(),args].concat())));
        api("halt t.store(address).decode(bytes(callvalue()));",Returned(word(7)));
    }

    #[test]
    fn error_requires_exact_selector_and_body() {
        let raw = message("Denied");
        let check = |data: &[u8], expected| api(&format!(
            "(uint n,bytes b)=t.Denied(uint256,bytes).decode({});halt concat(b,bytes(n));",literal(data)),expected);
        check(&raw,Returned(bytes(&[b"abc".to_vec(),word(7)].concat())));
        for bad in [message("store"),raw[4..].to_vec(),raw[..3].to_vec(),raw[..raw.len()-1].to_vec(),
            [raw.clone(),word(0)].concat(),[raw[..4].to_vec(),replace_word(&raw[4..],1,68)].concat()] {
            check(&bad,Reverted(vec![]));
        }
    }

    #[test]
    fn function_returns_have_no_selector_even_when_inputs_match_layout() {
        let raw = encode(&[Token::Bool(true),blob(b"yes")]);
        let check = |data: &[u8], expected| api(&format!(
            "(bool ok,bytes b)=t.store(uint256,bytes).decode({});if(!ok){{revert 'false';}}halt b;",literal(data)),expected);
        check(&raw,Returned(bytes(b"yes")));
        check(&[message("store")[..4].to_vec(),raw.clone()].concat(),Reverted(vec![]));
        check(&replace_word(&raw,0,2),Reverted(vec![]));
        check(&[raw,word(0)].concat(),Reverted(vec![]));
    }

    #[test]
    fn external_call_and_revert_data_keep_exact_calldata() {
        for (target,success) in [(runtime::ECHO,true),(runtime::FAIL,false)] {
            api(&format!("(bool ok,bytes b)=call({},0,t.store(uint256,bytes).encode(callvalue(),'abc'));
            if(ok!={success}){{revert 'status';}}halt b;",literal(&target)),Returned(bytes(&message("store"))));
        }
    }

    cases! {
        arguments_evaluated_once_in_source_order: &counter("halt (uint256,bytes,uint256).encode(tick(),bytes(tick()),tick());"), 0 =>
            encoded(&[uint(1),blob(&word(2)),uint(3)]);
        discarded_encode_preserves_calls: &counter("bytes unused=(uint256,bytes).encode(tick(),bytes(tick()));halt tick();"), 0 => Returned(word(3));
        decoder_input_evaluated_once: &counter("uint n=(uint256).decode(bytes(tick()));halt n*10+tick();"), 0 => Returned(word(12));
        length_still_checks_width: "halt len((uint8).encode(callvalue()));", 256 => Reverted(vec![]);
        dead_tail_still_checked: "(uint n,bool ok)=(uint256,bool).decode(concat(bytes(uint(1)),bytes(callvalue())));halt n;", 2 => Reverted(vec![]);
        dead_decode_still_checks_size: "uint n=(uint256).decode(0x01);halt 7;", 0 => Reverted(vec![]);
        skipped_encode_has_no_side_effects: &counter("if(callvalue()!=0&&len((uint8).encode(tick()+256))>0){halt 0;}halt tick();"), 0 => Returned(word(1));
        argument_revert_bubbles: "fn bad()->bytes{revert 'bad';}halt (uint256,bytes).encode(callvalue(),bad());", 4 => Reverted(bytes(b"bad"));
        hash_excludes_length_prefix: "halt keccak((bytes,uint256).encode('abc',callvalue()));", 71 =>
            Returned(bytes(&Keccak256::digest(encode(&[blob(b"abc"),uint(71)]))));
        loop_preserves_previous_tails: "bytes out=0x;uint i=0;while{if(i==callvalue()){break;}
        out=concat(out,(uint256,bytes).encode(i,slice('abc',0,i)));i=i+1;}halt out;", 4 =>
            Returned(bytes(&(0..4usize).flat_map(|i| encode(&[uint(i as u128),blob(&b"abc"[..i])])).collect::<Vec<_>>()));
    }
}

mod properties {
    use super::*;
    use ethabi::{Token, Uint, encode};
    use proptest::prelude::*;

    fn payload() -> impl Strategy<Value=Vec<u8>> {
        prop_oneof![
            3 => prop::sample::select(vec![0usize,1,19,20,31,32,33,63,64,65,95,96,97]),
            2 => 0usize..129,
        ].prop_flat_map(|size| prop::collection::vec(any::<u8>(),size))
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases:32, failure_persistence:None, ..Default::default() })]

        #[test]
        fn arbitrary_word_with_dynamic_siblings(w in any::<[u8;32]>(), a in payload(), b in payload()) {
            let source = format!("bytes a={};bytes b={};bytes w={};halt (bytes,uint256,bytes).encode(a,uint(w),b);",
                literal(&a),literal(&b),literal(&w));
            let tokens = [blob(&a),Token::Uint(Uint::from_big_endian(&w)),blob(&b)];
            run(&source,&[(0,encoded(&tokens))]);
            decode("(bytes a,uint n,bytes b)=(bytes,uint256,bytes).decode(raw);halt (bytes,bytes,uint256).encode(b,a,n);",
                &encode(&tokens),encoded(&[blob(&b),blob(&a),tokens[1].clone()]));
        }

        #[test]
        fn fixed_bytes_between_tails(data in prop::collection::vec(any::<u8>(),1..=32), tail in payload()) {
            let n = data.len();
            let src = format!("bytes d={};bytes t={};halt (bytes,bytes{n},bytes).encode(t,d,t);",literal(&data),literal(&tail));
            let args = [blob(&tail),Token::FixedBytes(data.clone()),blob(&tail)];
            run(&src,&[(0,encoded(&args))]);
            decode(&format!("(bytes a,bytes d,bytes b)=(bytes,bytes{n},bytes).decode(raw);halt d;"),
                &encode(&args),Returned(bytes(&data)));
        }

        #[test]
        fn narrow_unsigned_round_trip_and_first_illegal_bit(n in 1usize..32, mut w in any::<[u8;32]>()) {
            w[..32-n].fill(0);
            let bits = n*8;
            let src = format!("uint x=(uint{bits}).decode(raw);halt x;");
            decode(&src,&w,Returned(w.to_vec()));
            let enc = format!("halt (uint{bits}).encode(uint(raw));");
            decode(&enc,&w,Returned(bytes(&w)));
            w[31-n]=1;
            rejects(&src,&w);
            rejects(&enc,&w);
        }

        #[test]
        fn signed_extension_depends_on_sign_bit(n in 1usize..32, mut w in any::<[u8;32]>()) {
            let sign = if w[32-n]&128==0 {0} else {255};
            w[..32-n].fill(sign);
            let src = format!("sint x=(int{}).decode(raw);halt x;",n*8);
            decode(&src,&w,Returned(w.to_vec()));
            w[31-n]^=1;
            rejects(&src,&w);
        }

        #[test]
        fn arrays_have_independent_tails(items in prop::collection::vec(payload(),0..6)) {
            let mut src = String::from("bytes[] xs=bytes[]();");
            for (i,v) in items.iter().enumerate() {
                src.push_str(&format!("bytes v{i}={};push(xs,v{i});",literal(v)));
            }
            src.push_str("halt (bytes[]).encode(xs);");
            let args = [Token::Array(items.iter().map(|v|blob(v)).collect())];
            run(&src,&[(0,encoded(&args))]);
            decode("bytes[] xs=(bytes[]).decode(raw);halt xs;",&encode(&args),
                Returned(sequence(&items.iter().map(|v|bytes(v)).collect::<Vec<_>>())));
        }

        #[test]
        fn ragged_word_arrays(rows in prop::collection::vec(prop::collection::vec(any::<u16>(),0..6),0..5)) {
            let mut src = String::from("uint[][] xs=uint[][]();");
            let mut packed = vec![];
            let mut args = vec![];
            for (i,row) in rows.iter().enumerate() {
                src.push_str(&format!("uint[] r{i}=uint[]();"));
                for v in row { src.push_str(&format!("push(r{i},{v});")); }
                src.push_str(&format!("push(xs,r{i});"));
                args.push(Token::Array(row.iter().map(|&v|uint(v.into())).collect()));
                packed.push(sequence(&row.iter().map(|&v|word(v.into())).collect::<Vec<_>>()));
            }
            src.push_str("halt (uint256[][]).encode(xs);");
            let tokens = [Token::Array(args)];
            run(&src,&[(0,encoded(&tokens))]);
            decode("uint[][] xs=(uint256[][]).decode(raw);halt xs;",&encode(&tokens),Returned(sequence(&packed)));
        }

        #[test]
        fn dynamic_struct_arrays(rows in prop::collection::vec((any::<u32>(),payload()),1..5)) {
            let mut src = String::from("struct R {uint n;bytes b;}R[] xs=R[]();");
            let mut packed = vec![];
            let mut args = vec![];
            for (i,(n,b)) in rows.iter().enumerate() {
                src.push_str(&format!("bytes b{i}={};push(xs,R({n},b{i}));",literal(b)));
                args.push(Token::Tuple(vec![uint((*n).into()),blob(b)]));
                packed.push(bytes(&[word((*n).into()),bytes(b)].concat()));
            }
            src.push_str("halt (R[]).encode(xs);");
            let tokens = [Token::Array(args)];
            run(&src,&[(0,encoded(&tokens))]);
            decode("struct R {uint n;bytes b;}R[] xs=((uint256,bytes)[]).decode(raw);halt xs;",
                &encode(&tokens),Returned(sequence(&packed)));
        }

        #[test]
        fn mutated_offset_invalidates_whole_result(a in payload(), b in payload(), bit in 0usize..256, index in 0usize..2) {
            let mut raw = encode(&[blob(&a),blob(&b)]);
            raw[32*index+bit/8]^=1<<(bit%8);
            rejects("(bytes x,bytes y)=(bytes,bytes).decode(raw);halt x;",&raw);
        }

        #[test]
        fn malformed_nested_count_or_offset(items in prop::collection::vec(payload(),1..6), i in any::<usize>()) {
            let mut raw = encode(&[Token::Array(items.iter().map(|v|blob(v)).collect())]);
            raw[(1+i%(1+items.len()))*32+31]^=1;
            rejects("bytes[] xs=(bytes[]).decode(raw);halt len(xs);",&raw);
        }

        #[test]
        fn nonzero_right_padding_rejected(data in prop::collection::vec(any::<u8>(),1..32), v in 1u8..=255, i in any::<usize>()) {
            let mut raw = encode(&[blob(&data)]);
            raw[64+data.len()+i%(32-data.len())]=v;
            rejects("bytes x=(bytes).decode(raw);halt (bytes).encode(x);",&raw);
        }

        #[test]
        fn strict_consumption_of_complete_frame(a in payload(), b in payload(), i in any::<usize>(), extra in prop::collection::vec(any::<u8>(),1..65)) {
            let raw = encode(&[blob(&a),uint(5),blob(&b)]);
            let src = "(bytes x,uint n,bytes y)=(bytes,uint256,bytes).decode(raw);halt n;";
            rejects(src,&raw[..i%raw.len()]);
            rejects(src,&[raw,extra].concat());
        }

        #[test]
        fn unaligned_subslice_ignores_neighbors(prefix in payload(), data in payload(), suffix in payload()) {
            let raw = encode(&[blob(&data)]);
            let src = format!("bytes x=(bytes).decode(slice(raw,{},{}));halt x;",prefix.len(),raw.len());
            decode(&src,&[prefix,raw,suffix].concat(),Returned(bytes(&data)));
        }

        #[test]
        fn late_narrowing_failure(values in prop::collection::vec(any::<u8>(),1..12), i in any::<usize>()) {
            let mut items: Vec<_> = values.iter().map(|&v|uint(v.into())).collect();
            items[i%values.len()]=uint(256);
            rejects("uint[] xs=(uint8[]).decode(raw);halt len(xs);",&encode(&[Token::Array(items)]));
        }

        #[test]
        fn repeated_runtime_arguments_preserve_call_order(n in 1usize..8) {
            let types = vec!["uint256";n].join(",");
            let args = vec!["tick()";n].join(",");
            let src = counter(&format!("halt ({types}).encode({args});"));
            run(&src,&[(0,encoded(&(1..=n).map(|i|uint(i as u128)).collect::<Vec<_>>()))]);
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

    fn measure(source: &str, value: u128, expected: &[u8]) -> (Cost,engine::Effects) {
        let case = Case {
            name:source.into(),source:source.into(),value,expected:expected.to_vec(),
            native:vec![],hand:vec![],revert:false,calls:0,
        };
        let code = compile(source);
        let (metrics,effects) = fixture().env.measure(&case,"Mul",Some(&code));
        (Cost::read(&metrics),effects)
    }

    #[test]
    fn benchmark_effects_and_regression_limits() {
        use mulc::{lexer::lex,parser::parse,sema::analyze,codegen::generate_typed};
        let f = fixture();
        let mut failures = vec![];
        let mut count = 0;
        for row in include_str!("fixtures/benchmark_baseline.txt").lines().skip(1) {
            let mut columns = row.split_ascii_whitespace();
            let name = columns.next().unwrap();
            let baseline = Cost(std::array::from_fn(|_| columns.next().unwrap().parse().unwrap()));
            let case = &f.cases[name];
            let ast = parse(&lex(&case.source).unwrap(),case.source.len()).unwrap();
            let typed = analyze(&ast,"main.mul",&f.imports).unwrap_or_else(|e| panic!("{name}: {e}"));
            let code = generate_typed(&typed).unwrap();
            let (_,native) = f.env.measure(case,"Solidity",None);
            let (manual,reference) = f.env.measure(case,"handwritten",Some(&case.hand));
            let (actual,effects) = f.env.measure(case,"Mul",Some(&code));
            assert_eq!(effects,reference,"{name}: V1 effects");
            assert_eq!(effects,native,"{name}: Solidity effects");
            let family = name.split('/').next().unwrap();
            let percent = match family {
                "pair" => 65,
                "array_literal" => 40,
                "reads" | "transfer" | "half" | "rollback" => 30,
                "batch" | "swap_v2" | "swap_v3" => 20,
                "grow" | "array_update" => 10,
                _ => 0,
            };
            let hand = Cost::read(&manual);
            let limit = Cost(std::array::from_fn(|i| {
                let old = baseline.0[i];
                if percent==0 { old+old.div_ceil(100) }
                else if i==5 { old }
                else { old-old.saturating_sub(hand.0[i])*percent/100 }
            }));
            let errors = Cost::read(&actual).excess(limit);
            if !errors.is_empty() { failures.push(format!("{name}: {}",errors.join(", "))); }
            count+=1;
        }
        assert_eq!(count,88);
        assert_eq!(f.cases.len(),count);
        assert!(failures.is_empty(),"{}",failures.join("\n"));
    }

    const WORD: [u64;6] = [6000,4800,96,1200,1450,192];
    const PAIR: [u64;6] = [48000,40000,700,8000,12000,768];
    const ARRAY: [u64;6] = [72000,60000,1100,12000,18000,1024];

    fn within(name: &str, actual: Cost, control: Cost, allowance: [u64;6]) {
        let cap = Cost(std::array::from_fn(|i| control.0[i]+allowance[i]));
        let issues = actual.excess(cap);
        assert!(issues.is_empty(),"{name}: {}\nactual {actual:?}, reference {control:?}",issues.join(", "));
    }

    fn equivalent(source: &str, control: &str, value: u128, expected: Vec<u8>, allowance: [u64;6]) {
        let (actual,effects) = measure(source,value,&expected);
        let (baseline,reference) = measure(control,value,&expected);
        assert_eq!(effects,reference,"{source}");
        within(source,actual,baseline,allowance);
    }

    fn handwritten(source: &str, value: u128, expected: Vec<u8>, tape: Vec<u8>, allowance: [u64;6]) {
        let case = Case { name:source.into(),source:source.into(),value,expected,
            native:vec![],hand:tape,revert:false,calls:0 };
        let env = &fixture().env;
        let (manual,reference) = env.measure(&case,"handwritten",Some(&case.hand));
        let (actual,effects) = env.measure(&case,"Mul",Some(&compile(source)));
        assert_eq!(effects,reference,"{source}");
        within(source,Cost::read(&actual),Cost::read(&manual),allowance);
    }

    fn pair_cost(data: &[u8], value: u128) {
        let src = format!("bytes b={};halt (uint256,bytes).encode(callvalue(),b);",literal(data));
        handwritten(&src,value,bytes(&encode(&[num(value),blob(data)])),hand::blob("pair",data),PAIR);
    }

    #[test]
    fn runtime_word_near_direct_multicall_return() {
        let tape = [vec![0,0,0,0,4],32u32.to_le_bytes().to_vec(),vec![22,0,0,0,0,8],
            0u32.to_be_bytes().to_vec(),36u32.to_be_bytes().to_vec(),vec![2]].concat();
        handwritten("halt (uint256).encode(callvalue());",9,bytes(&word(9)),tape,WORD);
    }

    #[test]
    fn constant_static_encoding_near_literal_cost() {
        let raw = encode(&[num(17),Token::Bool(true),Token::FixedBytes(vec![1,2,3])]);
        equivalent("halt (uint256,bool,bytes3).encode(17,true,0x010203);",
            &format!("halt {};",literal(&raw)),0,bytes(&raw),WORD);
    }

    #[test]
    fn constant_dynamic_encoding_near_literal_cost() {
        let raw = encode(&[blob(b"hello"),num(42),blob(&[])]);
        equivalent("halt (bytes,uint256,bytes).encode('hello',42,0x);",
            &format!("halt {};",literal(&raw)),0,bytes(&raw),WORD);
    }

    #[test]
    fn constant_dynamic_decode_near_literal_cost() {
        let raw = encode(&[num(99),blob(b"result")]);
        equivalent(&format!("(uint n,bytes b)=(uint256,bytes).decode({});halt b;",literal(&raw)),
            "halt 'result';",0,bytes(b"result"),WORD);
    }

    #[test]
    fn runtime_word_decode_near_identity() {
        equivalent("uint n=(uint256).decode(bytes(callvalue()));halt n;","halt callvalue();",13,word(13),WORD);
    }

    #[test]
    fn static_round_trip_near_direct_sum() {
        equivalent("bytes b=(uint256,uint256).encode(callvalue(),3);(uint x,uint y)=(uint256,uint256).decode(b);halt x+y;",
            "halt callvalue()+3;",13,word(16),WORD);
    }

    #[test]
    fn dynamic_round_trip_near_direct_payload() {
        equivalent("bytes b=(uint256,bytes).encode(42,bytes(callvalue()));(uint x,bytes y)=(uint256,bytes).decode(b);halt y;",
            "halt bytes(callvalue());",37,bytes(&word(37)),PAIR);
    }

    #[test]
    fn hash_static_arguments_near_direct_hash() {
        equivalent("halt keccak((uint256,uint256).encode(callvalue(),9));",
            "halt keccak(concat(bytes(callvalue()),bytes(uint(9))));",8,
            bytes(&Keccak256::digest(encode(&[num(8),num(9)]))),WORD);
    }

    #[test]
    fn known_encoded_length_near_constant() {
        equivalent("halt len((bytes,uint256).encode(bytes(callvalue()),callvalue()));","halt 128;",17,word(128),WORD);
    }

    #[test]
    fn static_field_extraction_near_direct_return() {
        equivalent("halt slice((uint256,uint256,bytes).encode(42,callvalue(),'abc'),32,32);",
            "halt bytes(callvalue());",77,bytes(&word(77)),WORD);
    }

    #[test]
    fn payload_size_does_not_multiply_memory_or_program_size() {
        for size in [0,1,31,32,33,63,64,65,256,1024,4096] {
            pair_cost(&vec![0xab;size],19);
        }
    }

    fn static_slots(n: usize, value: u128) {
        let types = vec!["uint256";n].join(",");
        let inputs = vec!["callvalue()";n].join(",");
        let source = format!("halt ({types}).encode({inputs});");
        let size = (32*n) as u32;
        let tape = [vec![0,0,0,0,4],size.to_le_bytes().to_vec(),vec![22;n],vec![0,0,0,0,8],
            0u32.to_be_bytes().to_vec(),(size+4).to_be_bytes().to_vec(),vec![2]].concat();
        let marginal = [1700,1400,24,300,420,64];
        let allowance = std::array::from_fn(|i| WORD[i]+marginal[i]*(n-1) as u64);
        handwritten(&source,value,bytes(&word(value).repeat(n)),tape,allowance);
    }

    #[test]
    fn marginal_static_slot_cost() {
        for n in [2,4,8,16,32] { static_slots(n,17); }
    }

    fn array_costs(n: usize, value: u128, decoding: bool) {
        let raw = encode(&[Token::Array(vec![num(value);n])]);
        let packed = sequence(&vec![word(value);n]);
        let allowance = std::array::from_fn(|i| ARRAY[i]+[1200,1000,8,144,300,96][i]*n as u64);
        if decoding {
            let prefix = format!("bytes b=concat(bytes(callvalue()),{});",literal(&raw[32..]));
            let source = format!("{prefix}uint[] xs=(uint256[]).decode(b);halt xs;");
            let (actual,effects) = measure(&source,32,&packed);
            let (control,reference) = measure(&format!("{prefix}halt b;"),32,&bytes(&raw));
            assert_eq!(effects,reference);
            within(&source,actual,control,allowance);
        } else {
            let init = if n==0 { "uint[]()".into() } else { format!("[{}]",vec!["callvalue()";n].join(",")) };
            let prefix = format!("uint[] xs={init};");
            let source = format!("{prefix}halt (uint256[]).encode(xs);");
            let (actual,effects) = measure(&source,value,&bytes(&raw));
            let (control,reference) = measure(&format!("{prefix}halt xs;"),value,&packed);
            assert_eq!(effects,reference);
            within(&source,actual,control,allowance);
        }
    }

    #[test]
    fn contiguous_array_encode_overhead() {
        for n in [0,1,4,16,32,64] { array_costs(n,9,false); }
    }

    #[test]
    fn contiguous_array_decode_overhead() {
        for n in [0,1,4,16,32,64] { array_costs(n,9,true); }
    }

    #[test]
    fn late_decode_failure_rolls_back_transaction() {
        let env = &fixture().env;
        let src = format!("address asset={:#x};
        (bool ok,bytes reply)=call(asset,0,concat(0xa9059cbb,(address,uint256).encode(caller(),7)));
        if(!ok){{revert 'transfer';}}
        bytes data=concat(bytes(uint(42)),bytes(callvalue()));
        (uint amount,bool flag)=(uint256,bool).decode(data);halt amount;",env.asset);
        let code = compile(&src);
        for (value,expected,revert) in [(1,word(42),false),(2,vec![],true)] {
            let case = Case {name:"transfer then decode".into(),source:src.clone(),value,expected,revert,
                native:vec![],hand:vec![],calls:1};
            let (metrics,_) = env.measure(&case,"Mul",Some(&code));
            assert_eq!(metrics["logs"].as_u64(),Some(if revert {0} else {1}));
            if !revert { assert!(metrics["storage_changes"].as_u64().unwrap()>0); }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases:16, max_shrink_iters:12, failure_persistence:None, ..Default::default() })]

        #[test]
        fn arbitrary_pair_vs_handwritten(data in prop::collection::vec(any::<u8>(),0..513), v in 0u128..100000) {
            pair_cost(&data,v);
        }

        #[test]
        fn arbitrary_static_arity(n in 1usize..25, v in 0u128..100000) {
            static_slots(n,v);
        }

        #[test]
        fn arbitrary_array_encode(n in 0usize..33, v in 0u128..100000) {
            array_costs(n,v,false);
        }

        #[test]
        fn arbitrary_array_decode(n in 0usize..33, v in any::<u128>()) {
            array_costs(n,v,true);
        }

        #[test]
        fn arbitrary_bytes_round_trip(data in prop::collection::vec(any::<u8>(),0..257)) {
            let prefix = format!("bytes seed={};bytes b=concat(seed,bytes(callvalue()));",literal(&data));
            equivalent(&format!("{prefix}bytes x=(bytes).decode((bytes).encode(b));halt x;"),
                &format!("{prefix}halt b;"),7,bytes(&[data,word(7)].concat()),PAIR);
        }
    }

    mod budget_checks {
        include!("common/cost.rs");
    }
}

