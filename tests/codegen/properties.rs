use super::*;
use ethabi::{Token, encode};
use proptest::prelude::*;
use std::sync::OnceLock;

fn cached(cache: &'static OnceLock<Vec<u8>>, source: &str, value: u128, expected: Outcome) {
    let program = cache.get_or_init(|| emit(source));
    assert_eq!(execute(program, value), expected, "{source} with callvalue={value}");
}

fn payload() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        prop::collection::vec(any::<u8>(),0..100),
        prop::sample::select(vec![0usize,1,19,20,21,31,32,33,63,64,65,255,256])
            .prop_flat_map(|n| prop::collection::vec(any::<u8>(),n)),
    ]
}

fn arithmetic() -> impl Strategy<Value = (String, u128)> {
    (0u32..1000).prop_map(|n| (n.to_string(),u128::from(n)))
        .prop_recursive(4,32,2,|inner| {
            (inner.clone(),inner,prop::sample::select(vec!["+", "^", "|", "&"]))
                .prop_map(|((a,x),(b,y),op)| {
                    let result = match op {
                        "+" => x+y,
                        "^" => x^y,
                        "|" => x|y,
                        "&" => x&y,
                        _ => unreachable!(),
                    };
                    (format!("({a}{op}{b})"),result)
                })
        })
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 64,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn generated_expression_with_runtime_operand((expr,n) in arithmetic(), x in any::<u64>()) {
        expect(&format!("halt callvalue()+{expr};"), x.into(), Returned(word(n+u128::from(x))));
    }

    #[test]
    fn runtime_multiplication_preserves_high_bits(x in any::<u64>(), y in any::<u64>()) {
        expect(&format!("halt callvalue()*{y};"),x.into(),Returned(word(u128::from(x)*u128::from(y))));
    }

    #[test]
    fn division_and_modulo_match_integer_arithmetic(x in any::<u64>(), d in 1u32..=u32::MAX) {
        let d = u64::from(d);
        let source = format!("halt concat(bytes(callvalue()/{d}),bytes(callvalue()%{d}));");
        let expected = [word((x/d).into()),word((x%d).into())].concat();
        expect(&source,x.into(),Returned(bytes(&expected)));
    }

    #[test]
    fn signed_remainders_keep_dividend_sign(x in any::<u32>(), d in 1u32..=u32::MAX) {
        expect(&format!("halt -sint(callvalue())%sint({d});"),x.into(),Returned(signed(-i128::from(x%d))));
    }

    #[test]
    fn shifts_keep_only_low_byte(n in any::<u16>()) {
        static PROGRAM: OnceLock<Vec<u8>> = OnceLock::new();
        let bit = usize::from(n & 255);
        let mut result = vec![0u8;32];
        result[31-bit/8] = 1 << (bit%8);
        cached(&PROGRAM,"halt 1<<callvalue();",n.into(),Returned(result));
    }

    #[test]
    fn arbitrary_branch_targets_do_not_execute_dead_code(n in any::<u16>(), size in 0usize..300) {
        let source = format!("if(callvalue()%2==0){{halt callvalue();}}else{{revert '{}';}}","x".repeat(size));
        let expected = if n%2 == 0 { Returned(word(n.into())) } else { Reverted(bytes(&vec![b'x';size])) };
        expect(&source,n.into(),expected);
    }

    #[test]
    fn fibonacci_matches_iterative_model(n in 0u32..=30) {
        static PROGRAM: OnceLock<Vec<u8>> = OnceLock::new();
        let mut a = 0u128;
        let mut b = 1u128;
        for _ in 0..n {
            (a,b) = (b,a+b);
        }
        cached(&PROGRAM,"uint a=0; uint b=1; uint i=0; while{if(i==callvalue()){break;}
            uint c=a+b; a=b; b=c; i=i+1;} halt a;",n.into(),Returned(word(a)));
    }

    #[test]
    fn recursive_frames_preserve_caller_locals(n in 0u32..15) {
        static PROGRAM: OnceLock<Vec<u8>> = OnceLock::new();
        let sum: u128 = (0..=n).map(u128::from).sum();
        cached(&PROGRAM,"fn sum(uint n)->uint{if(n==0){return 0;} uint k=n;
            uint rest=sum(n-1); return rest+k;} halt sum(callvalue());",n.into(),Returned(word(sum)));
    }

    #[test]
    fn byte_literals_preserve_lengths_and_contents(data in payload()) {
        expect(&format!("bytes b={}; halt b;",literal(&data)),0,Returned(bytes(&data)));
    }

    #[test]
    fn dynamic_splice_preserves_adjacent_values(a in payload(), b in payload(), tail in payload()) {
        let source = format!("bytes a={}; uint n=callvalue(); bytes tail={}; a={};
            halt concat(concat(a,bytes(n)),tail);",literal(&a),literal(&tail),literal(&b));
        expect(&source,37,Returned(bytes(&[b,word(37),tail].concat())));
    }

    #[test]
    fn runtime_slice_obeys_half_open_bounds(data in payload(), start in 0usize..110, len in 0usize..40) {
        let source = format!("bytes raw={}; halt slice(raw,callvalue(),{len});",literal(&data));
        let expected = match data.get(start..start+len) {
            Some(slice) => Returned(bytes(slice)),
            None => Reverted(vec![]),
        };
        expect(&source,start as u128,expected);
    }

    #[test]
    fn dynamic_array_updates_preserve_other_elements(values in prop::collection::vec(any::<u16>(),1..12), offset in any::<u8>()) {
        let index = usize::from(offset)%values.len();
        let items = values.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
        let source = format!("uint[] xs=[{items}]; xs[callvalue()]=99; halt xs;");
        let raw: Vec<u8> = values.iter().enumerate().flat_map(|(i,n)| {
            word(if i==index {99} else {u128::from(*n)})
        }).collect();
        expect(&source,index as u128,Returned(prefixed(values.len(),&raw)));
    }

    #[test]
    fn keccak_of_runtime_bytes_matches_rust(n in any::<u64>()) {
        static PROGRAM: OnceLock<Vec<u8>> = OnceLock::new();
        let hash = Keccak256::digest(word(n.into()));
        cached(&PROGRAM,"halt keccak(bytes(callvalue()));",n.into(),Returned(bytes(&hash)));
    }

    #[test]
    fn echo_returns_arbitrary_binary_data(data in payload()) {
        let source = format!("bytes x={}; (bool ok,bytes ret)=call({},0,x); if(!ok){{revert;}} halt ret;",
            literal(&data),literal(&runtime::ECHO));
        expect(&source,0,Returned(bytes(&data)));
    }

    #[test]
    fn failed_calls_keep_revert_bytes(data in payload()) {
        let source = format!("bytes x={}; (bool ok,bytes ret)=call({},0,x); if(ok){{revert;}} halt ret;",
            literal(&data),literal(&runtime::FAIL));
        expect(&source,0,Returned(bytes(&data)));
    }

    #[test]
    fn dynamic_abi_encoding_matches_ethabi(data in payload(), n in any::<u64>()) {
        let source = format!("bytes b={}; halt (bytes,uint256).encode(b,callvalue());",literal(&data));
        let expected = encode(&[Token::Bytes(data),Token::Uint(n.into())]);
        expect(&source,n.into(),Returned(bytes(&expected)));
    }

    #[test]
    fn decode_independent_abi_payload(data in payload(), flag in any::<bool>()) {
        let raw = encode(&[Token::Bool(flag),Token::Bytes(data.clone())]);
        let source = format!("(bool flag,bytes b)=(bool,bytes).decode({}); halt concat(bytes(flag),b);",literal(&raw));
        expect(&source,0,Returned(bytes(&[vec![u8::from(flag)],data].concat())));
    }

    #[test]
    fn narrow_abi_boundary(n in 0u16..512) {
        static PROGRAM: OnceLock<Vec<u8>> = OnceLock::new();
        let expected = if n<=255 { Returned(bytes(&word(n.into()))) } else { Reverted(vec![]) };
        cached(&PROGRAM,"halt (uint8).encode(callvalue());",n.into(),expected);
    }

    #[test]
    fn semantically_equivalent_programs_produce_identical_results(x in any::<u64>()) {
        static A: OnceLock<Vec<u8>> = OnceLock::new();
        static B: OnceLock<Vec<u8>> = OnceLock::new();
        let expected = u128::from(x)*3+2;
        cached(&A,"halt callvalue()*3+2;",x.into(),Returned(word(expected)));
        cached(&B,"fn f(uint a)->uint{return a+a+a;} uint y=callvalue(); halt 2+f(y);",x.into(),Returned(word(expected)));
    }
}
