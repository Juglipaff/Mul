use mulc::{codegen::generate_typed, compile, lexer, parser, sema};
use proptest::prelude::*;
use revm::primitives::{U256, hex};
use sha3::{Digest, Keccak256};
use std::collections::BTreeMap;

mod runtime {
    include!("common/runtime.rs");
    include!("common/observe.rs");
}

use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};

fn typed(source: &str, files: &BTreeMap<String, String>) -> sema::Analysis {
    let tokens = lexer::lex(source).unwrap();
    let ast = parser::parse(&tokens, source.len()).unwrap();
    sema::analyze(&ast, "main.mul", files).unwrap_or_else(|e| panic!("{source}\n{e}"))
}

fn emit(source: &str) -> Vec<u8> {
    let program = typed(source, &BTreeMap::new());
    let code = generate_typed(&program).unwrap_or_else(|e| panic!("{source}\n{e:#}"));
    assert_eq!(compile(source).unwrap(), code, "driver and typed emitter disagree: {source}");
    code
}

fn word(n: u128) -> Vec<u8> {
    U256::from(n).to_be_bytes::<32>().to_vec()
}

fn signed(n: i128) -> Vec<u8> {
    [vec![if n < 0 { 255 } else { 0 }; 16], n.to_be_bytes().to_vec()].concat()
}

fn frame(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(), data.to_vec()].concat()
}

fn literal(data: &[u8]) -> String {
    format!("0x{}", hex::encode(data))
}

fn expect(source: &str, value: u128, expected: Outcome) {
    let code = emit(source);
    assert_eq!(execute(&code, value), expected, "{source} at value {value}");
}

fn payloads() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        prop::sample::select(vec![0usize, 1, 19, 20, 21, 31, 32, 33, 63, 64, 65, 129]),
        0usize..96,
    ].prop_flat_map(|n| prop::collection::vec(any::<u8>(), n))
}

mod callers {
    use super::*;
    use mulc::{SourcePolicy, compile_to_file};
    use std::{fs, path::Path, process::{Command, Output}};
    use tempfile::tempdir;

    fn cli(root: &Path) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mulc"))
            .current_dir(root)
            .args(["--import-root", ".", "main.mul", "out.bin"])
            .output().unwrap()
    }

    fn publish(source: &str, files: &[(&str, &str)]) -> Vec<u8> {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let input = root.join("main.mul");
        let output = root.join("out.bin");
        fs::write(&input, source).unwrap();
        let mut imports = BTreeMap::new();
        for &(name, text) in files {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
            imports.insert(name.to_owned(), text.to_owned());
        }
        let analysis = typed(source, &imports);
        let expected = generate_typed(&analysis).unwrap();
        if files.is_empty() { assert_eq!(compile(source).unwrap(), expected); }
        let policy = SourcePolicy {
            import_root: Some(root.to_owned()),
            max_source_files: Some(files.len()+1),
            max_source_bytes: Some((source.len()+files.iter().map(|(_,s)| s.len()).sum::<usize>()) as u64),
        };
        for mode in 0..3 {
            fs::write(&output, b"stale output").unwrap();
            match mode {
                0 => compile_to_file(&input, &output).unwrap(),
                1 => policy.compile_to_file(&input, &output).unwrap(),
                _ => {
                    let run = cli(root);
                    assert!(run.status.success(), "{run:?}");
                    assert!(run.stdout.is_empty() && run.stderr.is_empty(), "{run:?}");
                }
            }
            assert_eq!(fs::read(&output).unwrap(), expected, "publication mode {mode}");
        }
        drop(dir);
        assert_eq!(generate_typed(&analysis).unwrap(), expected);
        expected
    }

    #[test]
    fn cli_and_library_share_transitive_import_and_abi_resolution() {
        let source = "import m from 'lib/run.mul';halt m.pack(callvalue());";
        let module = "import t from '../token.json';export fn pack(uint n)->bytes{
        return t.transfer(address,uint256).encode(caller(),n);}";
        let abi = r#"[{"type":"function","name":"transfer","stateMutability":"nonpayable",
        "inputs":[{"name":"to","type":"address"},
        {"name":"amount","type":"uint256"}],"outputs":[{"name":"ok","type":"bool"}]}]"#;
        let code = publish(source, &[("lib/run.mul", module), ("token.json", abi)]);
        for n in [0, 1, 255, u128::MAX] {
            let data = [vec![0xa9,0x05,0x9c,0xbb], vec![0;12], runtime::USER.to_vec(), word(n)].concat();
            assert_eq!(execute(&code,n), Returned(frame(&data)));
        }
    }

    #[test]
    fn failures_preserve_published_output_and_allow_retry() {
        let dir = tempdir().unwrap();
        let input = dir.path().join("main.mul");
        let output = dir.path().join("out.bin");
        let policy = SourcePolicy { import_root: Some(dir.path().into()), ..Default::default() };
        let good = "halt callvalue()+1;";
        fs::write(&input, good).unwrap();
        policy.compile_to_file(&input, &output).unwrap();
        let previous = fs::read(&output).unwrap();
        for (bad, cause) in [
            ("halt @;", "unexpected token"),
            ("halt (1+);", "main.mul:1:"),
            ("halt missing;", "UnknownName"),
            ("uint[134217728] a=(uint256[134217728]).decode(bytes(callvalue()));halt a[0];", "ABI"),
        ] {
            fs::write(&input, bad).unwrap();
            let err = compile(bad).unwrap_err();
            let published = policy.compile_to_file(&input, &output).unwrap_err();
            let run = cli(dir.path());
            assert_eq!(fs::read(&output).unwrap(), previous);
            assert!(run.status.code().is_some() && !run.status.success());
            for msg in [format!("{err:#}"), format!("{published:#}"),
                String::from_utf8(run.stderr).unwrap()] {
                assert!(msg.contains(cause) && msg.contains("main.mul"), "{msg}");
                assert!(!msg.contains("panicked"), "{msg}");
            }
        }
        fs::write(&input, "revert callvalue();").unwrap();
        assert!(cli(dir.path()).status.success());
        assert_eq!(execute(&fs::read(output).unwrap(), 8), Reverted(word(8)));
    }

    #[test]
    fn concurrent_emissions_keep_analysis_and_results_independent() {
        let source = "import m from 'm.mul';halt m.f(callvalue());";
        let programs: Vec<_> = (1..=4u128).map(|k| {
            let library = format!("export fn f(uint x)->uint{{return x*{k}+1;}}");
            let a = typed(source, &BTreeMap::from([("m.mul".into(), library)]));
            let bytes = generate_typed(&a).unwrap();
            (a, bytes, k)
        }).collect();
        std::thread::scope(|scope| {
            for (analysis, expected, k) in &programs {
                for n in [0, 3, 257] {
                    scope.spawn(move || {
                        let bytes = generate_typed(analysis).unwrap();
                        assert_eq!(&bytes, expected);
                        assert_eq!(execute(&bytes, n), Returned(word(n * *k + 1)));
                    });
                }
            }
        });
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(12))]

        #[test]
        fn all_public_callers_preserve_generated_branches(data in payloads(), n in 0u128..40) {
            let src = format!("// μ\r\nbytes b={};if(callvalue()>=len(b)){{revert b;}}
            halt slice(b,callvalue(),len(b)-callvalue());",literal(&data));
            let code = publish(&src, &[]);
            let expected = if n as usize >= data.len() { Reverted(frame(&data)) }
                else { Returned(frame(&data[n as usize..])) };
            prop_assert_eq!(execute(&code,n), expected);
        }
    }
}

mod operators {
    use super::*;

    fn across_contexts(ty: &str, expr: &str, n: u128, expected: Vec<u8>) {
        let direct = format!("halt {expr};");
        let stored = format!("struct Boxed {{{ty} item;}}Boxed b=Boxed({expr});halt b.item;");
        let returned = format!("fn f()->{ty}{{return {expr};}}{ty} x=f();revert x;");
        expect(&direct, n, Returned(expected.clone()));
        expect(&stored, n, Returned(expected.clone()));
        expect(&returned, n, Reverted(expected));
    }

    macro_rules! operators {
        ($($name:ident, $ty:literal, $expr:literal, $n:expr, $expected:expr;)+) => {
            $(#[test]
            fn $name() { across_contexts($ty, $expr, $n, $expected); })+
        };
    }

    operators! {
        wrap_add, "uint", "(~callvalue())+9", 8, word(0);
        wrap_sub, "uint", "3-callvalue()", 4, vec![255;32];
        high_product, "uint", "(1<<255)*callvalue()", 3, U256::from(1).wrapping_shl(255).to_be_bytes::<32>().to_vec();
        quotient, "uint", "71/callvalue()", 9, word(7);
        remainder, "uint", "71%callvalue()", 9, word(8);
        exponent_order, "uint", "3**callvalue()", 5, word(243);
        negative_quotient, "sint", "-23/sint(callvalue())", 4, signed(-5);
        negative_remainder, "sint", "-23%sint(callvalue())", 4, signed(-3);
        signed_min_division, "sint", "sint(callvalue()<<255)/-1", 1, [vec![128],vec![0;31]].concat();
        unsigned_right_shift, "uint", "(1<<255)>>callvalue()", 511, word(1);
        signed_right_shift, "sint", "-17>>sint(callvalue())", 258, signed(-5);
        signed_less, "bool", "sint(callvalue()-1)<sint(0)", 0, vec![1];
        signed_greater, "bool", "sint(callvalue())>-1", 0, vec![1];
        unsigned_less, "bool", "callvalue()-1<1", 0, vec![0];
        unsigned_greater, "bool", "callvalue()-1>1", 0, vec![1];
        inclusive_lower, "bool", "callvalue()>=13", 13, vec![1];
        inclusive_upper, "bool", "callvalue()<=13", 14, vec![0];
        byte_equality, "bool", "bytes(callvalue())==bytes(uint(1))", 1, vec![1];
        address_order, "bool", "self()<caller()", 0, vec![1];
        bool_bitwise, "bool", "~((callvalue()==2)^false)", 2, vec![0];
        boolean_not, "bool", "!(callvalue()!=1)", 1, vec![1];
        address_roundtrip, "address", "address(bytes(caller()))", 0, runtime::USER.to_vec();
        high_bit_to_bool, "bool", "bool(callvalue()<<255)", 1, vec![1];
        numeric_padding, "uint", "uint(self())", 0, [vec![0;12], runtime::VM.to_vec()].concat();
        raw_bytes, "bytes", "bytes(callvalue()>0)", 1, frame(&[1]);
    }

    #[test]
    fn eager_and_lazy_boolean_operators_keep_distinct_trap_behavior() {
        for (op, lhs, lazy) in [("&&", false, true), ("||", true, true),
            ("&", false, false), ("|", true, false), ("^", true, false)] {
            let src = format!("bool a=callvalue()=={};halt a {op} (1/callvalue()==0);",
                if lhs { 0 } else { 1 });
            expect(&src, 0, if lazy { Returned(vec![lhs as u8]) } else { Reverted(vec![]) });
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(32))]

        #[test]
        fn unsigned_full_width_arithmetic(a in any::<[u8;32]>(), n in any::<u64>(), op in 0u8..7) {
            let x = U256::from_be_bytes(a);
            let y = U256::from(n);
            let (symbol, result) = match op {
                0 => ("+", x.wrapping_add(y)),
                1 => ("-", x.wrapping_sub(y)),
                2 => ("*", x.wrapping_mul(y)),
                3 => ("&", x & y),
                4 => ("|", x | y),
                5 => ("^", x ^ y),
                _ => (">>", x >> ((n & 255) as usize)),
            };
            across_contexts("uint", &format!("{x} {symbol} callvalue()"), n.into(),
                result.to_be_bytes::<32>().to_vec());
        }

        #[test]
        fn signed_division_and_modulo_round_toward_zero(n in 0u64..1_000_000,
            d in 0i32..100, negative in any::<bool>(), modulo in any::<bool>()) {
            let divisor = if negative { -d } else { d } as i128;
            let symbol = if modulo { "%" } else { "/" };
            let src = format!("sint d=sint({divisor});halt -sint(callvalue()) {symbol} d;");
            let dividend = -i128::from(n);
            let outcome = if divisor == 0 { Reverted(vec![]) } else {
                Returned(signed(if modulo { dividend % divisor } else { dividend / divisor }))
            };
            expect(&src, n.into(), outcome);
        }

        #[test]
        fn runtime_width_guards_preserve_canonical_casts(n in 0u128..=32, kind in 0usize..4) {
            let (ty, width) = [("bool",1), ("address",20), ("uint",32), ("sint",32)][kind];
            let src = format!("bytes b=slice(bytes(uint(0)),0,callvalue());halt {ty}(b);");
            expect(&src, n, if n == width { Returned(vec![0;width as usize]) } else { Reverted(vec![]) });
        }
    }
}

mod control {
    use super::*;

    #[test]
    fn nested_calls_keep_mixed_width_arguments_and_results_in_order() {
        let code = emit("fn split(bytes p,uint n)->(bool ok,address who,bytes prefix,uint rest){
            return (n>0,caller(),slice(p,0,n),len(p)-n);}
        fn render(bytes p,uint n)->bytes{
            (bool flag,address user,bytes first,uint left)=split(p,n);
            return concat(concat(bytes(flag),bytes(user)),concat(first,bytes(left)));}
        halt render('abc',callvalue());");
        for n in 0..=4usize {
            let expected = if n > 3 { Reverted(vec![]) } else {
                Returned(frame(&[vec![(n>0) as u8], runtime::USER.to_vec(),
                    b"abc"[..n].to_vec(), word((3-n) as u128)].concat()))
            };
            assert_eq!(execute(&code,n as u128), expected);
        }
    }

    #[test]
    fn distinct_jump_targets_survive_opcode_like_data_and_large_offsets() {
        for len in [0, 1, 31, 32, 251, 255, 256, 257, 1025] {
            let bytes: Vec<_> = (0..len).map(|i| [0,0xff,1,2,3,8,9,10][i%8]).collect();
            let src = format!("if(callvalue()==1){{halt {};}}
            if(callvalue()==2){{revert {};}}halt callvalue();",literal(&bytes),literal(&bytes));
            let code = emit(&src);
            for (n, expected) in [(0,Returned(word(0))), (1,Returned(frame(&bytes))),
                (2,Reverted(frame(&bytes))), (3,Returned(word(3)))] {
                assert_eq!(execute(&code,n),expected);
            }
        }
    }

    #[test]
    fn deep_exit_terminates_whole_program_while_return_resumes_caller() {
        let code = emit("fn down(uint depth,uint mode)->uint{
        if(depth==0){if(mode==1){halt 'done';}if(mode==2){revert 'stop';}return 5;}
        return down(depth-1,mode)+depth;}
        uint x=down(5,callvalue());halt x*2;");
        for (n, expected) in [(0,Returned(word(40))), (1,Returned(frame(b"done"))),
            (2,Reverted(frame(b"stop")))] {
            assert_eq!(execute(&code,n),expected);
        }
    }

    #[test]
    fn independent_frames_survive_two_non_tail_recursive_calls() {
        let code = emit("fn fib(uint n)->uint{if(n<2){return n;}
        uint a=fib(n-1);uint b=fib(n-2);return a+b;}halt fib(callvalue());");
        let (mut a, mut b) = (0,1);
        for n in 0..=7 {
            assert_eq!(execute(&code,n),Returned(word(a)));
            (a,b) = (b,a+b);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn nested_loop_transfers_keep_correct_frame(n in 0u128..7, skip in 0u128..6,
            stop in 1u128..7, exit in 1u128..8) {
            let src = format!("fn sum(uint n)->uint{{uint i=0;uint total=0;
            while{{if(i==n){{break;}}i=i+1;uint j=0;
                while{{if(j==i){{break;}}j=j+1;bytes tmp=bytes(i*10+j);
                    if(j=={skip}){{continue;}}if(j=={stop}){{break;}}
                    if(i=={exit}){{return total;}}total=total+uint(tmp);
                }}total=total+100;
            }}return total;}}halt sum(callvalue())+1;");
            let mut total = 0;
            'outer: for i in 1..=n {
                for j in 1..=i {
                    if j==skip {continue;}
                    if j==stop {break;}
                    if i==exit {break 'outer;}
                    total += i*10+j;
                }
                total += 100;
            }
            expect(&src,n,Returned(word(total+1)));
        }

        #[test]
        fn recursive_byte_results_survive_reentry(seed in payloads(), depth in 0u128..7) {
            let src = format!("fn wrap(bytes p,uint n)->bytes{{if(n==0){{return p;}}
            bytes saved=bytes(n);bytes rest=wrap(p,n-1);return concat(saved,concat(rest,saved));}}
            halt wrap({},callvalue());",literal(&seed));
            let mut expected = seed;
            for i in 1..=depth { expected = [word(i),expected,word(i)].concat(); }
            expect(&src,depth,Returned(frame(&expected)));
        }
    }
}

mod data {
    use super::*;
    use ethabi::{Token, encode};

    fn blobs(items: &[Vec<u8>]) -> Vec<u8> {
        let mut result = (items.len() as u32).to_le_bytes().to_vec();
        for item in items { result.extend(frame(item)); }
        result
    }

    fn batch(memos: &[Vec<u8>], amount: u128) {
        let mut setup = String::from("struct Order {address who;uint amount;bytes memo;}
        Order[] orders=Order[]();");
        let mut records = Vec::new();
        for (i, memo) in memos.iter().enumerate() {
            setup.push_str(&format!("bytes m{i}={};push(orders,Order(caller(),callvalue()+{i},m{i}));",
                literal(memo)));
            records.push(Token::Tuple(vec![Token::Address(runtime::USER.into()),
                Token::Uint((amount+i as u128).into()), Token::Bytes(memo.clone())]));
        }
        let raw = encode(&[Token::Array(records)]);
        let signature = "((address,uint256,bytes)[])";
        let direct = format!("{setup}halt {signature}.encode(orders);");
        let via_call = format!("{setup}bytes input={signature}.encode(orders);
        (bool ok,bytes output)=call({},0,input);if(!ok){{revert output;}}
        Order[] decoded={signature}.decode(output);halt {signature}.encode(decoded);",
            literal(&runtime::ECHO));
        expect(&direct, amount, Returned(frame(&raw)));
        expect(&via_call, amount, Returned(frame(&raw)));
    }

    #[test]
    fn runtime_batch_crosses_multiple_dynamic_tail_boundaries() {
        batch(&[], 0);
        batch(&[0,1,20,31,32,33,64,129].map(|n| vec![n as u8; n]), 7);
    }

    #[test]
    fn raw_exit_layout_distinguishes_counts_byte_lengths_and_fixed_fields() {
        for n in [0,1,31,32,33,65] {
            let bytes = vec![0xff; n];
            let source = format!("struct R {{bool ok;address owner;bytes[] parts;uint amount;}}
            bytes p={};bytes[] parts=[p,'z'];halt R(callvalue()>0,caller(),parts,callvalue());",
                literal(&bytes));
            let body = [vec![(n!=0) as u8], runtime::USER.to_vec(),
                blobs(&[bytes,vec![b'z']]), word(n as u128)].concat();
            expect(&source,n as u128,Returned(frame(&body)));
        }
    }

    #[test]
    fn dynamic_decode_checks_canonical_offsets_padding_and_trailing_bytes() {
        let valid = encode(&[Token::Bytes(vec![1,2,3]), Token::Bytes(vec![4])]);
        let mut variants = Vec::new();
        for (index, byte) in [(31,32),(31,65),(63,64),(63,160),(127,1),(191,1)] {
            let mut data = valid.clone();
            data[index] = byte;
            variants.push(data);
        }
        variants.push(valid[..valid.len()-1].to_vec());
        variants.push([valid.clone(), vec![0;32]].concat());
        for data in std::iter::once(&valid).chain(&variants) {
            let source = format!("(bool ok,bytes raw)=call({},0,{});
            if(!ok){{revert 'call';}}(bytes x,bytes y)=(bytes,bytes).decode(raw);halt concat(x,y);",
                literal(&runtime::ECHO), literal(data));
            expect(&source,0,if data == &valid { Returned(frame(&[1,2,3,4])) } else { Reverted(vec![]) });
        }
    }

    #[test]
    fn narrow_abi_guards_survive_mutation_and_call_boundaries() {
        let src = "fn pack(uint x)->bytes{return (uint8).encode(x);}
        uint x=callvalue();bytes a=pack(x);x=x+1;bytes b=pack(x);halt concat(a,b);";
        let code = emit(src);
        for n in [0,1,254,255,256,1024] {
            let result = if n < 255 { Returned(frame(&[word(n),word(n+1)].concat())) }
                else { Reverted(vec![]) };
            assert_eq!(execute(&code,n),result);
        }
    }

    #[test]
    fn invalid_dynamic_operations_keep_empty_trap_payloads() {
        for (source,n) in [
            ("bytes p='ab';halt slice(p,callvalue(),1);",2),
            ("bytes p='ab';halt slice(p,callvalue()-1,2);",0),
            ("uint[] a=[1];pop(a);halt a[callvalue()];",0),
            ("uint[] a=uint[]();pop(a);halt 1;",0),
            ("uint[][] a=[[1],[2]];a[callvalue()][1]=3;halt a;",1),
            ("bytes b=bytes(callvalue());halt (bool).decode(b);",2),
        ] {
            expect(source,n,Reverted(vec![]));
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20))]

        #[test]
        fn runtime_records_match_independent_abi_encoder(
            memos in prop::collection::vec(payloads(), 0..5), amount in any::<u32>()
        ) {
            batch(&memos, amount.into());
        }

        #[test]
        fn nested_mutations_keep_snapshots_and_siblings_independent(
            first in payloads(), second in payloads(), replacement in payloads(), index in 0usize..2
        ) {
            let src = format!("struct Page {{bytes[] parts;}}
            bytes a={};bytes b={};bytes next={};Page p=Page([a,b]);Page[] pages=[p,p];
            Page saved=pages[callvalue()];pages[callvalue()].parts[0]=next;
            push(pages[callvalue()].parts,b);pop(pages[1-callvalue()].parts);
            halt concat(saved.parts,concat(pages[0].parts,pages[1].parts));",
                literal(&first),literal(&second),literal(&replacement));
            let old = vec![first.clone(),second.clone()];
            let mut pages = [old.clone(),old.clone()];
            pages[index][0] = replacement;
            pages[index].push(second);
            pages[1-index].pop();
            let expected = [old,pages[0].clone(),pages[1].clone()].concat();
            expect(&src,index as u128,Returned(blobs(&expected)));
        }

        #[test]
        fn hash_sees_exact_slice_after_dynamic_resize(data in payloads(), cut in any::<u8>()) {
            let index = cut as usize % (data.len()+1);
            let src = format!("bytes original={};bytes p=original;
            p=concat(slice(p,callvalue(),len(p)-callvalue()),slice(original,0,callvalue()));
            halt keccak(p);", literal(&data));
            let rotated = [&data[index..], &data[..index]].concat();
            expect(&src,index as u128,Returned(frame(&Keccak256::digest(rotated))));
        }

        #[test]
        fn malformed_scalar_padding_is_never_truncated(n in any::<u8>(), at in 0usize..31, bad in 1u8..=255) {
            let mut raw = word(n.into());
            raw[at] = bad;
            let src = format!("bytes p={};uint x=(uint8).decode(p);halt x;",literal(&raw));
            expect(&src,0,Reverted(vec![]));
        }
    }
}

mod effects {
    use super::*;
    use runtime::{COUNTER, ECHO, FAIL, REJECT, USER, VM};
    use serde_json::json;

    type Call = ([u8;20], u64, Vec<u8>);

    fn transaction(src: &str, value: u64, calls: &[Call], outcome: Outcome) {
        let revert = matches!(&outcome, Reverted(_));
        let data = match outcome { Returned(b) | Reverted(b) => b };
        let trace: Vec<_> = calls.iter().map(|(target, amount, payload)|
            json!([hex::encode(target), amount, hex::encode(payload)])).collect();
        let case = json!({"value":value, "payload":hex::encode(data), "revert":revert, "calls":trace});
        let (observed, _) = runtime::observe(&emit(src),value);
        assert_eq!(observed, runtime::model(&case), "{src}");
    }

    #[test]
    fn environmental_reads_preserve_width_and_order_in_one_program() {
        let source = "struct Info {address here;address sender;address originator;address miner;
        uint network;uint height;uint time;uint limit;uint base;uint price;uint random;uint funds;}
        halt Info(self(),caller(),origin(),coinbase(),chainid(),number(),timestamp(),
            gaslimit(),basefee(),gasprice(),prevrandao(),balance(self()));";
        let data = [VM.to_vec(),USER.to_vec(),USER.to_vec(),runtime::MINER.to_vec(),
            word(31337),word(1000),word(1_700_000_000),word(30_000_000),word(7),word(11),
            vec![0x88;32],word(99)].concat();
        expect(source,99,Returned(data));
    }

    #[test]
    fn blockhash_and_gas_are_read_at_execution_time() {
        let src = "uint before=gas();bytes prev=blockhash(number()-1);bytes now=blockhash(number());
        if(gas()>=before){revert;}halt concat(prev,now);";
        expect(src,0,Returned(frame(&[vec![0x77;32],vec![0;32]].concat())));
    }

    #[test]
    fn side_effecting_target_amount_and_payload_are_evaluated_left_to_right() {
        let src = format!("fn tick()->uint{{(bool ok,bytes raw)=call({},0,0x);return uint(raw);}}
        fn target(uint n)->address{{if(n!=1){{revert 'order';}}return {};}}
        (bool ok,bytes reply)=call(target(tick()),tick(),bytes(tick()));
        if(!ok){{revert reply;}}halt concat(reply,bytes(balance(self())));",
            literal(&COUNTER), literal(&ECHO));
        let mut calls = vec![(COUNTER,0,vec![]);3];
        calls.push((ECHO,2,word(3)));
        transaction(&src,8,&calls,Returned(frame(&[word(3),word(6)].concat())));
    }

    #[test]
    fn eager_function_arguments_and_lazy_logical_rhs_have_distinct_call_traces() {
        let src = format!("fn tick()->bool{{(bool ok,bytes r)=call({},0,0x);return uint(r)>0;}}
        fn both(bool x,bool y)->bool{{return x&&y;}}
        bool lhs=callvalue()>0;bool eager=both(lhs,tick());bool lazy=lhs&&tick();
        halt concat(bytes(eager),bytes(lazy));",literal(&COUNTER));
        for value in 0..=1u64 {
            let calls = vec![(COUNTER,0,vec![]);1+value as usize];
            transaction(&src,value,&calls,Returned(frame(&[value as u8;2])));
        }
    }

    #[test]
    fn failing_decode_rolls_back_prior_call_and_skips_next_call() {
        let src = format!("call({},1,'first');(bool ok,bytes data)=call({},2,bytes(callvalue()));
        bool b=(bool).decode(data);call({},1,'last');halt b;",
            literal(&COUNTER),literal(&ECHO),literal(&COUNTER));
        transaction(&src,5,&[(COUNTER,1,b"first".to_vec()),(ECHO,2,word(5))],Reverted(vec![]));
    }

    #[test]
    fn loop_local_counters_and_aliased_replies_survive_intervening_reverts() {
        let src = format!("bytes[] saved=bytes[]();uint i=0;while{{if(i==callvalue()){{break;}}
        (bool ok,bytes data)=call({},0,bytes(i));if(!ok){{revert;}}bytes alias=data;
        (bool bad,bytes reason)=call({},0,alias);if(bad){{revert;}}
        push(saved,concat(alias,reason));i=i+1;}}halt saved;",
            literal(&COUNTER),literal(&REJECT));
        let mut calls = Vec::new();
        let mut result = 4u32.to_le_bytes().to_vec();
        for i in 0..4 {
            calls.push((COUNTER,0,word(i)));
            calls.push((REJECT,0,word(i+1)));
            result.extend(frame(&[word(i+1),word(1)].concat()));
        }
        transaction(&src,4,&calls,Returned(result));
    }

    #[test]
    fn failed_creation_restores_funds_and_successful_creation_installs_code() {
        for create in ["create(callvalue(),", "create2(bytes(callvalue()),callvalue(),"] {
            let src = format!("(bool bad,address a)={create}0x5f5ffd);
            if(bad||uint(a)!=0||balance(self())!=callvalue()){{revert 'failure';}}
            (bool ok,address b)={create}0x60015ff3);
            halt ok&&balance(b)==callvalue()&&extcodesize(b)==1&&balance(self())==0;");
            expect(&src,17,Returned(vec![1]));
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn dependent_calls_preserve_exact_replies_balances_and_outer_rollback(
            data in payloads(), amount in 0u64..12, success in any::<bool>(), rollback in any::<bool>()
        ) {
            let target = if success { ECHO } else { FAIL };
            let exit = if rollback { "revert" } else { "halt" };
            let src = format!("fn relay(address to,uint n,bytes p)->(bool status,bytes output){{
                (bool ok,bytes r)=call(to,n,p);return (ok,r);}}
            bytes input={};(bool ok,bytes first)=relay({},{amount},input);
            bytes request=concat(bytes(ok),first);(bool next,bytes reply)=relay({},1,request);
            call({},0,reply);{exit} concat(first,concat(reply,bytes(balance(self()))));",
                literal(&data),literal(&target),literal(&ECHO),literal(&COUNTER));
            let request = [vec![success as u8],data.clone()].concat();
            let calls = [(target,amount,data.clone()),(ECHO,1,request.clone()),(COUNTER,0,request.clone())];
            let remaining = 15 - if success { amount } else { 0 };
            let bytes = frame(&[data,request,word(remaining.into())].concat());
            transaction(&src,16,&calls,if rollback {Reverted(bytes)} else {Returned(bytes)});
        }

        #[test]
        fn code_copy_and_hash_use_exact_lengths(offset in 0usize..12, size in 0usize..40) {
            let src = format!("address a={};bytes p=extcodecopy(a,callvalue(),{size});
            halt concat(p,concat(extcodehash(a),bytes(extcodesize(a))));",literal(&ECHO));
            let code = hex::decode(runtime::ECHO_CODE).unwrap();
            let mut copied = code.iter().skip(offset).take(size).copied().collect::<Vec<_>>();
            copied.resize(size,0);
            copied.extend(Keccak256::digest(&code));
            copied.extend(word(code.len() as u128));
            expect(&src,offset as u128,Returned(frame(&copied)));
        }

        #[test]
        fn deterministic_creation_uses_full_salt_and_rejects_collision(salt in any::<[u8;32]>()) {
            let src = format!("bytes salt={};(bool ok,address a)=create2(salt,0,0x60015ff3);
            (bool again,address b)=create2(salt,0,0x60015ff3);
            if(!ok||again||uint(b)!=0){{revert;}}halt a;", literal(&salt));
            let mut input = vec![0xff];
            input.extend(VM);
            input.extend(salt);
            input.extend(Keccak256::digest([0x60,1,0x5f,0xf3]));
            expect(&src,0,Returned(Keccak256::digest(input)[12..].to_vec()));
        }
    }
}

