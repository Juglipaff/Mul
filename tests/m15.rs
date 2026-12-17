#[path = "codegen/runtime.rs"]
mod runtime;
#[path = "m11/support.rs"]
mod support;
#[path = "m15/overloads.rs"]
mod f4;
#[path = "m15/zero_width.rs"]
mod f6;
#[path = "m15/imports.rs"]
mod f7;
#[path = "m15/codegen_api.rs"]
mod f8;
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "m15/resources.rs"]
mod resources;

use proptest::prelude::*;
use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};
use support::{literal, resolve, word};

fn expect(source: &str, cases: &[(u128, Outcome)]) {
    let source = source.replace("$echo", &literal(&runtime::ECHO))
        .replace("$counter", &literal(&runtime::COUNTER))
        .replace("$fail", &literal(&runtime::FAIL));
    let program = mulc::compile(&source).unwrap_or_else(|e| panic!("{source}: {e:#}"));
    for (value, expected) in cases {
        assert_eq!(&execute(&program, *value), expected, "{source} with value {value}");
    }
}

fn returned_bytes(data: &[u8]) -> Outcome {
    let mut result = u32::try_from(data.len()).unwrap().to_le_bytes().to_vec();
    result.extend_from_slice(data);
    Returned(result)
}

mod f1 {
    use super::*;

    #[test]
    fn discarded_result_still_transfers_payload_length() {
        expect("bytes p='abc';call($echo,len(p),p);halt balance($echo);",
            &[(5, Returned(word(126))), (2, Returned(word(123)))]);
    }

    #[test]
    fn target_and_value_can_both_read_payload() {
        expect("bytes p=$echo;(bool ok,bytes reply)=call(address(p),len(p),p);
            if(!ok || balance($echo)!=143){revert;}halt reply;",
            &[(21, returned_bytes(&runtime::ECHO))]);
    }

    #[test]
    fn nested_repeated_reads_preserve_exact_payload_and_value() {
        expect("bytes p='abc';(bool ok,bytes reply)=call($echo,len(p)*2+len(p),p);
            if(!ok || balance(self())!=1){revert;}halt reply;",
            &[(10, returned_bytes(b"abc"))]);
    }

    #[test]
    fn value_side_effect_precedes_receiver_and_each_runs_once() {
        expect("fn tick()->uint{
                (bool ok,bytes r)=call($counter,0,0x);
                if(!ok){revert;}return uint(r);
            }
            bytes p='abc';(bool ok,bytes reply)=call($counter,len(p)+tick(),p);
            if(!ok || balance($counter)!=4 || uint(reply)!=2){revert;}halt tick();",
            &[(9, Returned(word(3)))]);
    }

    #[test]
    fn reverted_transfer_keeps_value_and_returns_original_payload() {
        expect("bytes p='abc';(bool ok,bytes reply)=call($fail,len(p),p);
            if(ok || balance(self())!=5){revert;}halt reply;",
            &[(5, returned_bytes(b"abc"))]);
    }

    #[test]
    fn alias_and_original_remain_readable_after_call() {
        expect("bytes p='abc';bytes q=p;(bool ok,bytes reply)=call($echo,len(q),q);
            if(!ok){revert;}halt concat(p,concat(q,reply));",
            &[(3, returned_bytes(b"abcabcabc"))]);
    }

    #[test]
    fn single_use_payload_needs_no_other_reads() {
        expect("bytes p='abc';(bool ok,bytes reply)=call($echo,1,p);
            if(!ok || balance(self())!=0){revert;}halt reply;",
            &[(1, returned_bytes(b"abc"))]);
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..Default::default() })]

        #[test]
        fn binary_payload_matches_echo_and_payment(
            data in prop::collection::vec(any::<u8>(), 0..97),
            extra in 0u128..32,
        ) {
            let cost = data.len() as u128 + extra;
            let source = format!("bytes p={};
                (bool ok,bytes reply)=call($echo,len(p)+{extra},p);
                if(!ok || balance($echo)!={} || balance(self())!=7){{revert;}}
                halt reply;", literal(&data), 123 + cost);
            expect(&source, &[(cost + 7, returned_bytes(&data))]);
        }
    }
}

mod f5 {
    use super::*;

    #[test]
    fn condition_can_compare_decoded_integer() {
        expect("bytes raw=bytes(callvalue());if((uint256).decode(raw)>0){halt 1;}halt 0;",
            &[(0, Returned(word(0))), (1, Returned(word(1)))]);
    }

    #[test]
    fn right_operand_can_decode_integer() {
        expect("bool b=7<(uint256).decode(bytes(callvalue()));halt b;",
            &[(7, Returned(vec![0])), (8, Returned(vec![1]))]);
    }

    #[test]
    fn negated_comparison_keeps_signed_operand_type() {
        expect("bool b=!((int256).decode(bytes(callvalue()))<sint(5));halt b;",
            &[(4, Returned(vec![0])), (5, Returned(vec![1]))]);
    }

    #[test]
    fn short_circuit_skips_invalid_decode_only_when_unused() {
        expect("bool b=callvalue()==0 || (uint256).decode(0x01)>0;halt b;",
            &[(0, Returned(vec![1])), (1, Reverted(vec![]))]);
    }

    #[test]
    fn comparison_still_checks_narrow_uint_padding() {
        expect("bool b=(uint8).decode(bytes(callvalue()))==255;halt b;",
            &[(254, Returned(vec![0])), (255, Returned(vec![1])), (256, Reverted(vec![]))]);
    }

    #[test]
    fn comparison_still_rejects_trailing_bytes() {
        expect("bytes raw=concat(bytes(callvalue()),0x00);bool b=(uint256).decode(raw)>0;halt b;",
            &[(1, Reverted(vec![]))]);
    }

    #[test]
    fn incompatible_destinations_and_operands_remain_errors() {
        for source in [
            "bool b=(uint256).decode(bytes(callvalue()));halt b;",
            "uint n=(bool).decode(bytes(callvalue()));halt n;",
            "bool b=(uint256).decode(bytes(callvalue()))==true;halt b;",
        ] {
            let err = resolve("main.mul", source, &[]).err().expect("expected type error");
            assert_eq!(err.kind, mulc::sema::ErrorKind::TypeMismatch, "{source}");
        }
    }

    #[test]
    fn all_comparisons_match_explicitly_typed_temporary() {
        for (op, results) in [
            ("==", [0, 1, 0]), ("!=", [1, 0, 1]), ("<", [1, 0, 0]),
            ("<=", [1, 1, 0]), (">", [0, 0, 1]), (">=", [0, 1, 1]),
        ] {
            let cases: Vec<_> = [6, 7, 8].into_iter().zip(results)
                .map(|(n, bit)| (n, Returned(vec![bit]))).collect();
            expect(&format!("uint n=(uint256).decode(bytes(callvalue()));bool b=n{op}7;halt b;"), &cases);
            expect(&format!("bool b=(uint256).decode(bytes(callvalue())){op}7;halt b;"), &cases);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..Default::default() })]

        #[test]
        fn two_runtime_decodes_match_unsigned_ordering(a in any::<u64>(), b in any::<u64>()) {
            let input = (u128::from(a) << 64) | u128::from(b);
            expect("bytes x=bytes(callvalue()>>64);bytes y=bytes(callvalue()&18446744073709551615);
                bool result=(uint64).decode(x)<=(uint64).decode(y);halt result;",
                &[(input, Returned(vec![u8::from(a <= b)]))]);
        }
    }
}
