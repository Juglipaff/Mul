use super::*;
use ethabi::{Token,encode};

fn padded(data: &[u8]) -> Vec<u8> {
    let mut out = data.to_vec();
    out.resize(32,0);
    out
}

cases! {
    unsigned_limit: "halt (uint8).encode(255);", 0 => Returned(bytes(&word(255)));
    unsigned_one_past: "halt (uint8).encode(256);", 0 => Reverted(vec![]);
    signed_max: "halt (int8).encode(sint(127));", 0 => Returned(bytes(&word(127)));
    signed_min: "halt (int8).encode(-128);", 0 => Returned(bytes(&[vec![255;31],vec![128]].concat()));
    signed_one_past: "halt (int8).encode(sint(128));", 0 => Reverted(vec![]);
    signed_below_min: "halt (int8).encode(-129);", 0 => Reverted(vec![]);
    unsigned_high_bits: "halt (uint248).encode(1<<248);", 0 => Reverted(vec![]);
    signed_positive_high_bits: "halt (int248).encode(sint(1<<247));", 0 => Reverted(vec![]);
    maximum_word: "halt (uint256).encode(~callvalue());", 0 => Returned(bytes(&[255;32]));
    typed_slots: "halt (bool,address).encode(callvalue()!=0,caller());", 1 =>
        Returned(bytes(&encode(&[Token::Bool(true),Token::Address(runtime::USER.into())])));
    fixed_bytes_exact: "halt (bytes3).encode('abc');", 0 => Returned(bytes(&padded(b"abc")));
    fixed_bytes_wrong: "halt (bytes2).encode('abc');", 0 => Reverted(vec![]);
    bytes_from_address: "halt (bytes20).encode(bytes(caller()));", 0 => Returned(bytes(&padded(&runtime::USER)));
    bytes_from_boolean: "halt (bytes1).encode(bytes(callvalue()==2));", 2 => Returned(bytes(&padded(&[1])));
    masked_negative_bits: "halt (uint8).encode((~callvalue())&255);", 2 => Returned(bytes(&word(253)));
    unsigned_wrap_not_safe: "halt (uint8).encode((callvalue()&255)-1);", 0 => Reverted(vec![]);
    decoded_signed_cannot_widen_as_unsigned: "sint n=(int8).decode(bytes(-1));halt (uint8).encode(uint(n));", 0 => Reverted(vec![]);
    wider_decoded_value_requires_narrowing: "uint x=(uint16).decode(bytes(uint(256)));halt (uint8).encode(x);", 0 => Reverted(vec![]);
    address_word_must_be_canonical: "address a=(address).decode(bytes(~callvalue()));halt a;", 0 => Reverted(vec![]);
    boolean_word_must_be_canonical: "bool b=(bool).decode(bytes(uint(2)));halt b;", 0 => Reverted(vec![]);
    same_width_different_schema: "bytes b=(uint256).encode(2);bool x=(bool).decode(b);halt x;", 0 => Reverted(vec![]);
    dynamic_encoding_not_a_word: "bytes b=(bytes).encode('x');halt uint(b);", 0 => Reverted(vec![]);
    fixed_encoding_is_a_word: "halt uint((uint8).encode(callvalue()));", 7 => Returned(word(7));
    corrupt_sign_extension: "sint x=(int8).decode(bytes(uint(255)));halt x;", 0 => Reverted(vec![]);
    decode_then_reencode: "uint n=(uint8).decode(bytes(callvalue()));halt (uint16).encode(n);", 255 => Returned(bytes(&word(255)));
    abi_array_must_check_every_element: "uint[] xs=[3,4,256];halt (uint8[]).encode(xs);", 0 => Reverted(vec![]);
    tuple_field_not_interchangeable: "struct S {uint a;uint b;}S s=S(1,256);halt ((uint8,uint8)).encode(s);", 0 => Reverted(vec![]);
}

guarded! {
    abi_uint_after_increment: "uint n=callvalue();bytes a=(uint8).encode(n);n=n+1;halt (uint8).encode(n);", 254 => bytes(&word(255)), 255;
    abi_uint_after_merge: "uint n=7;if(callvalue()>0){n=256;}halt (uint8).encode(n);", 0 => bytes(&word(7)), 1;
    abi_signed_after_guard: "sint n=sint(callvalue());if(n<0){revert 'negative';}halt (int8).encode(n);", 127 => bytes(&word(127)), 128;
    abi_unsigned_to_signed: "uint n=callvalue();bytes a=(uint8).encode(n);halt (int8).encode(sint(n));", 127 => bytes(&word(127)), 128;
    abi_unequal_widths: "uint n=callvalue();bytes a=(uint16).encode(n);halt (uint8).encode(n);", 255 => bytes(&word(255)), 256;
    abi_bytes_reassigned: "bytes b='abc';bytes a=(bytes3).encode(b);b=slice(b,0,callvalue());halt (bytes3).encode(b);", 3 => bytes(&padded(b"abc")), 2;
    decode_same_length_new_contents: "bytes b=bytes(uint(1));bool x=(bool).decode(b);b=bytes(callvalue());bool y=(bool).decode(b);halt x&&y;", 1 => vec![1], 2;
    decode_different_slots: "bytes b=bytes(callvalue());uint x=(uint256).decode(b);uint y=(uint8).decode(b);halt x+y;", 255 => word(510), 256;
    decode_unused_field_still_checked: "(uint n,bool flag)=(uint256,bool).decode(concat(bytes(uint(7)),bytes(callvalue())));halt n;", 0 => word(7), 2;
    array_mutated_after_validation: "uint[] a=[1,2];bytes old=(uint8[]).encode(a);a[1]=callvalue();bytes next=(uint8[]).encode(a);halt len(next);", 255 => word(128), 256;
    array_grown_after_validation: "uint[] a=[1];bytes old=(uint8[]).encode(a);push(a,callvalue());bytes next=(uint8[]).encode(a);halt len(next);", 255 => word(128), 256;
    revalidated_function_parameter: "fn narrow(uint x)->bytes{return (uint8).encode(x);}bytes b=narrow(1);halt narrow(callvalue());", 255 => bytes(&word(255)), 256;
}

#[test]
fn all_integer_slot_boundaries_follow_full_word_semantics() {
    for bits in (8..=248).step_by(8) {
        let unsigned = format!("halt (uint{bits}).encode((uint(1)<<{bits})-callvalue());");
        let mut max = vec![0;32];
        max[32-bits/8..].fill(255);
        run(&unsigned,&[(1,Returned(bytes(&max))),(0,Reverted(vec![]))]);
        let magnitude = format!("sint(uint(1)<<{})",bits-1);
        let mut top = max;
        top[32-bits/8] = 127;
        let bottom: Vec<u8> = top.iter().map(|v| !v).collect();
        run(&format!("halt (int{bits}).encode({magnitude}-sint(callvalue()));"),
            &[(1,Returned(bytes(&top))),(0,Reverted(vec![]))]);
        run(&format!("halt (int{bits}).encode(-{magnitude}-sint(callvalue()));"),
            &[(0,Returned(bytes(&bottom))),(1,Reverted(vec![]))]);
    }
}

#[test]
fn all_fixed_byte_slots_require_exact_length_and_right_padding() {
    let payload: Vec<u8> = (1..=33).collect();
    for width in 1..=32 {
        let src = format!("bytes b=slice({},0,callvalue());halt (bytes{width}).encode(b);",literal(&payload));
        let n = width as u128;
        run(&src,&[(n,Returned(bytes(&padded(&payload[..width])))),(n-1,Reverted(vec![])),(n+1,Reverted(vec![]))]);
    }
}

#[test]
fn prior_valid_decode_does_not_authorize_different_dynamic_data() {
    let valid = encode(&[Token::Bytes(vec![1]),Token::Bytes(vec![2])]);
    let mut alias = valid.clone();
    alias[32..64].copy_from_slice(&word(64));
    let mut gap = valid.clone();
    gap[32..64].copy_from_slice(&word(160));
    let mut unaligned = valid.clone();
    unaligned[..32].copy_from_slice(&word(65));
    let mut padding = valid.clone();
    *padding.last_mut().unwrap() = 3;
    let mut huge = valid.clone();
    huge[64..96].fill(255);
    let mut trailing = valid.clone();
    trailing.extend(word(0));
    for bad in [alias,gap,unaligned,padding,huge,trailing,valid[..valid.len()-1].to_vec()] {
        let src = format!("bytes b={};(bytes a,bytes x)=(bytes,bytes).decode(b);
            if(callvalue()>0){{b={};}}(bytes c,bytes y)=(bytes,bytes).decode(b);halt concat(a,y);",
            literal(&valid),literal(&bad));
        run(&src,&[(0,Returned(bytes(&[1,2]))),(1,Reverted(vec![]))]);
    }
}

#[test]
fn prior_selector_check_is_bound_to_the_error_signature() {
    let abi = r#"[{"type":"error","name":"First","inputs":[{"name":"x","type":"uint256"}]},
        {"type":"error","name":"Second","inputs":[{"name":"x","type":"uint256"}]}]"#;
    for (name,outcome) in [("First",Returned(word(14))),("Second",Reverted(vec![]))] {
        let src = format!("import e from 'e.json';bytes b=e.First(uint256).encode(7);
            uint x=e.First(uint256).decode(b);uint y=e.{name}(uint256).decode(b);halt x+y;");
        assert_eq!(execute(&linked(&src,&[("e.json",abi)]),0),outcome);
    }
}
