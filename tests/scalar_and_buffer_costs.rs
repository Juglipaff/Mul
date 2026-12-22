#[path = "common/runtime.rs"]
mod runtime;

use proptest::prelude::*;
use runtime::{Outcome, Outcome::{Returned, Reverted}, execute, execute_measured};
use sha3::{Digest, Keccak256};

fn compile(source: &str) -> Vec<u8> {
    mulc::compile(source).unwrap_or_else(|e| panic!("{source}: {e:#}"))
}

fn word(n: u128) -> Vec<u8> {
    [0u128.to_be_bytes(), n.to_be_bytes()].concat()
}

fn cost(code: &[u8], input: u128, expected: &Outcome) -> u64 {
    let (actual, gas) = execute_measured(code, input, 20_000_000);
    assert_eq!(&actual, expected);
    gas
}

fn equivalent(source: &str, control: &str, input: u128, expected: Outcome) {
    let code = compile(source);
    let reference = compile(control);
    let gas = cost(&code, input, &expected);
    let budget = cost(&reference, input, &expected);
    assert!(gas <= budget + 128, "{source} cost {gas} vs {budget}");
    assert!(code.len() <= reference.len() + 8, "{source} grew by {} bytes", code.len() - reference.len());
}

#[test]
fn single_use_arithmetic_has_direct_cost() {
    equivalent("uint x=callvalue()*3;uint y=x+7;halt y;", "halt callvalue()*3+7;", 9, Returned(word(34)));
}

#[test]
fn terminating_discard_has_no_loop_overhead() {
    equivalent("while{uint dead=callvalue()*2;break;}halt callvalue();", "halt callvalue();", 8, Returned(word(8)));
}

#[test]
fn reversed_guard_proves_same_array_bound() {
    let source = |guard: &str| format!("uint[] a=[10,20,30];uint i=callvalue();if({guard}){{revert 9;}}halt a[i];");
    for i in [0, 2, 3, u128::MAX] {
        equivalent(&source("len(a)<=i"), &source("i>=len(a)"), i,
            if i < 3 { Returned(word((i+1)*10)) } else { Reverted(word(9)) });
    }
}

#[test]
fn binding_storage_scales_with_live_width() {
    let source = |scoped: bool| {
        let mut body = String::from("uint total=0;");
        for i in 0..64 {
            let step = format!("uint x{i}=callvalue()+{i};total=total+x{i}*x{i};");
            if scoped { body.push_str(&format!("{{{step}}}")); } else { body.push_str(&step); }
        }
        format!("{body}halt total;")
    };
    equivalent(&source(false), &source(true), 2, Returned(word((2u128..66).map(|i| i*i).sum())));
}

mod hashing {
    use super::*;
    use revm::primitives::hex;

    fn framed(data: &[u8]) -> Vec<u8> {
        [(data.len() as u32).to_le_bytes().as_slice(), data].concat()
    }

    fn digest(data: &[u8]) -> Vec<u8> {
        Keccak256::digest(data).to_vec()
    }

    #[test]
    fn known_vectors_distinguish_keccak_from_sha3_and_exclude_length_prefixes() {
        for (input, expected) in [
            ("0x", "c5d2460186f7233c927e7db2dcc703c0e500b653ca82273b7bfad8045d85a470"),
            ("'abc'", "4e03657aea45a94fc7d47ba826c8d667c0d1e6e33a64a036ec44f58fa12d6c45"),
        ] {
            let bytes = hex::decode(expected).unwrap();
            for source in [
                format!("halt keccak({input});"),
                format!("bytes x={input}; bytes y=x; halt keccak(y);"),
                format!("halt bytes(uint(keccak({input})));"),
            ] {
                assert_eq!(execute(&compile(&source),0),Returned(framed(&bytes)), "{source}");
            }
            let raw = compile(&format!("halt uint(keccak({input}));"));
            assert_eq!(execute(&raw,0),Returned(bytes.clone()));
            let reject = compile(&format!("revert keccak({input});"));
            assert_eq!(execute(&reject,0),Reverted(framed(&bytes)));
        }
    }

    #[test]
    fn literal_boundaries_keep_zero_bytes_and_hash_only_the_requested_range() {
        for n in [0usize,1,19,20,21,31,32,33,135,136,137,271,272,273,4096] {
            let mut data: Vec<_> = (0..n).map(|i| (i*37+1) as u8).collect();
            if n > 0 { data[0]=0; data[n-1]=0; }
            let code = compile(&format!("bytes b=0x{}; halt keccak(b);",hex::encode(&data)));
            let sliced = compile(&format!("halt keccak(slice(0xff{}ee,1,{n}));",hex::encode(&data)));
            let expected = Returned(framed(&digest(&data)));
            assert_eq!(execute(&code,0),expected,"literal {n}");
            assert_eq!(execute(&sliced,0),expected,"slice {n}");
        }
    }

    #[test]
    fn retained_digest_and_original_bytes_survive_reassignment() {
        let code = compile("bytes b=0x000102; bytes original=b; bytes before=keccak(b);
            if(callvalue()!=0){b=bytes(callvalue());}
            bytes after=keccak(b); halt concat(concat(before,after),original);");
        let original = vec![0,1,2];
        for value in [0,1,2,u128::MAX,0] {
            let current = if value==0 { original.clone() } else { word(value) };
            let result = [digest(&original),digest(&current),original.clone()].concat();
            assert_eq!(execute(&code,value),Returned(framed(&result)));
        }
    }

    #[test]
    fn hashed_call_input_has_no_internal_length_or_padding() {
        let code = compile(&format!("bytes h=keccak(bytes(callvalue()));
            (bool ok,bytes reply)=call(0x{},0,h); if(!ok){{revert;}} halt reply;",
            hex::encode(runtime::ECHO)));
        for value in [0,1,255,u128::MAX] {
            assert_eq!(execute(&code,value),Returned(framed(&digest(&word(value)))));
        }
    }

    #[test]
    fn equal_looking_effectful_hashes_evaluate_once_each_in_order() {
        let code = compile(&format!("fn next()->bytes {{
            (bool ok,bytes r)=call(0x{},0,0x); if(!ok){{revert;}} return r;
        }}
        bytes first=keccak(next()); bytes second=keccak(next());
        halt concat(concat(first,second),next());",hex::encode(runtime::COUNTER)));
        let expected = [digest(&word(1)),digest(&word(2)),word(3)].concat();
        assert_eq!(execute(&code,0),Returned(framed(&expected)));
    }

    #[test]
    fn failing_hash_operand_is_evaluated_only_on_the_taken_path() {
        for input in ["slice(0x0102,2,1)", "slice(0x0102,3,0)", "slice(0x0102,0,callvalue()+2)"] {
            let code = compile(&format!("if(callvalue()==0){{halt 7;}} halt len(keccak({input}));"));
            assert_eq!(execute(&code,0),Returned(word(7)));
            assert_eq!(execute(&code,1),Reverted(vec![]));
        }
        let code = compile("halt keccak(slice(0x0102,callvalue(),0));");
        assert_eq!(execute(&code,2),Returned(framed(&digest(&[]))));
        assert_eq!(execute(&code,u128::MAX),Reverted(vec![]));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn arbitrary_binary_literals_and_nested_digests_match_keccak(
            data in prop::collection::vec(any::<u8>(),0..=513),
        ) {
            let code = compile(&format!("bytes input=0x{}; bytes h=keccak(input);
                halt concat(h,keccak(h));",hex::encode(&data)));
            let first = digest(&data);
            let second = digest(&first);
            prop_assert_eq!(execute(&code,0),Returned(framed(&[first,second].concat())));
        }

        #[test]
        fn one_program_hashes_changing_contents_at_constant_length(
            prefix in prop::collection::vec(any::<u8>(),0..=137), value in any::<u64>(),
        ) {
            let code = compile(&format!("bytes head=0x{}; bytes data=concat(head,bytes(callvalue()));
                halt keccak(data);",hex::encode(&prefix)));
            for x in [value, !value, value] {
                let bytes = [prefix.clone(),word(x.into())].concat();
                prop_assert_eq!(execute(&code,x.into()),Returned(framed(&digest(&bytes))));
            }
        }

        #[test]
        fn runtime_start_and_length_preserve_exact_bounds_and_revert_payload(
            start in 0usize..=300, size in 0usize..=300,
        ) {
            let pool: Vec<_> = (0..273).map(|i| (i*71) as u8).collect();
            let code = compile(&format!("bytes b=0x{}; uint start=callvalue()>>16;
                uint n=callvalue() & 65535; revert keccak(slice(b,start,n));",hex::encode(&pool)));
            for (i,n) in [(start,size),(start%137,size%137),(273,0),(273,1)] {
                let expected = pool.get(i..i+n).map(|s| framed(&digest(s))).unwrap_or_default();
                prop_assert_eq!(execute(&code,((i<<16)|n) as u128),Reverted(expected));
            }
        }
    }
}

#[test]
fn digest_as_word_avoids_framing_round_trip() {
    let raw = compile("halt uint(keccak(bytes(callvalue())));");
    let framed = compile("halt keccak(bytes(callvalue()));");
    for input in [0, 1, u128::MAX] {
        let hash = Keccak256::digest(word(input)).to_vec();
        let scalar = cost(&raw, input, &Returned(hash.clone()));
        let bytes = cost(&framed, input, &Returned([32u32.to_le_bytes().to_vec(), hash].concat()));
        assert!(scalar <= bytes, "word {scalar} framed {bytes}");
    }
}

#[test]
fn direct_and_named_slices_share_hash_cost() {
    let direct = compile("bytes x=bytes(callvalue());halt uint(keccak(slice(x,1,callvalue())));");
    let retained = compile("bytes x=bytes(callvalue());bytes y=slice(x,1,callvalue());halt uint(keccak(y));");
    for (n, ceiling) in [(0, 37_240), (1, 37_246), (15, 37_246), (31, 37_246)] {
        let expected = Returned(Keccak256::digest(&word(n)[1..1+n as usize]).to_vec());
        let direct_gas = cost(&direct, n, &expected);
        let named_gas = cost(&retained, n, &expected);
        assert_eq!(direct_gas, named_gas, "slice length {n}");
        assert!(direct_gas <= ceiling, "slice length {n} cost {direct_gas}, limit {ceiling}");
    }
}

#[test]
fn trapping_or_reordered_values_are_observable() {
    for (source, input, expected) in [
        ("uint x=1/callvalue();halt false && x==0;", 0, Reverted(vec![])),
        ("while{uint x=1/callvalue();break;}halt 5;", 0, Reverted(vec![])),
        ("uint[] a=[1,2];uint i=callvalue();if(len(a)<=i){revert 9;}pop(a);halt a[i];", 1, Reverted(vec![])),
        ("uint[] a=[1,2];uint i=callvalue();if(len(a)<=i){revert 9;}i=i+1;halt a[i];", 1, Reverted(vec![])),
        ("uint x=callvalue();uint saved=x+1;x=7;halt saved+x;", 3, Returned(word(11))),
        ("uint i=0;while{if(i==3){break;}i=i+1;continue;}halt i;", 0, Returned(word(3))),
    ] {
        assert_eq!(execute(&compile(source), input), expected, "{source}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn nested_hash_ranges_preserve_first_failure(n in 0u128..40, start in 0usize..36, size in 0usize..36) {
        let code = compile(&format!("bytes x=bytes(callvalue());halt uint(keccak(slice(slice(x,0,callvalue()),{start},{size})));"));
        let expected = if n <= 32 && start+size <= n as usize {
            Returned(Keccak256::digest(&word(n)[start..start+size]).to_vec())
        } else { Reverted(vec![]) };
        prop_assert_eq!(execute(&code, n), expected);
    }

    #[test]
    fn hash_chunks_keep_original_order_and_lengths(n in 0u128..35) {
        let code = compile("bytes x=bytes(callvalue());halt uint(keccak(concat(slice(x,0,callvalue()),bytes(callvalue()+1))));");
        let expected = if n <= 32 {
            let mut data = word(n);
            data.truncate(n as usize);
            data.extend(word(n+1));
            Returned(Keccak256::digest(data).to_vec())
        } else { Reverted(vec![]) };
        prop_assert_eq!(execute(&code, n), expected);
    }

    #[test]
    fn loop_guards_preserve_both_accumulators(n in 0u128..48) {
        let body = |guard: &str| format!("uint i=0;uint a=0;uint b=0;while{{if({guard}){{break;}}a=a+i;b=b+a;i=i+1;}}halt a+b;");
        let expected = Returned(word((0..n).map(|i| i+i*(i+1)/2).sum()));
        equivalent(&body("callvalue()<=i"), &body("i>=callvalue()"), n, expected);
    }

    #[test]
    fn staged_arithmetic_preserves_casts(x in any::<u64>(), k in 1u64..128) {
        equivalent(&format!("uint x=callvalue()+{k};uint y=x*3;halt uint(y);"),
            &format!("halt (callvalue()+{k})*3;"), x.into(), Returned(word((x as u128+k as u128)*3)));
    }
}
