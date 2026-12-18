#[path = "common/runtime.rs"]
mod runtime;
#[path = "common/analysis.rs"]
mod support;

use ethabi::{ParamType as P, Token as T, decode, encode, short_signature};
use mulc::sema::ErrorKind;
use proptest::prelude::*;
use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};
use serde_json::Value;
use sha3::{Digest, Sha3_256};
use support::{literal, resolve, word};

mod sweep {
    use super::*;

    fn param(kind: &str, field: &Value) -> P {
        if let Some(inner) = kind.strip_suffix("[]") {
            return P::Array(Box::new(param(inner, field)));
        }
        match kind {
            "tuple" => P::Tuple(params(&field["components"])),
            "address" => P::Address,
            "bool" => P::Bool,
            "bytes" => P::Bytes,
            "string" => P::String,
            s if s.starts_with("bytes") => P::FixedBytes(s[5..].parse().unwrap()),
            s if s.starts_with("uint") => P::Uint(s[4..].parse().unwrap()),
            s if s.starts_with("int") => P::Int(s[3..].parse().unwrap()),
            _ => panic!("unhandled corpus type {kind}"),
        }
    }

    fn params(fields: &Value) -> Vec<P> {
        fields.as_array().unwrap().iter()
            .map(|f| param(f["type"].as_str().unwrap(), f)).collect()
    }

    struct Sample {
        ty: String,
        expr: String,
        token: T,
        exit: Vec<u8>,
    }

    fn sample(ty: &P, n: u8, defs: &mut String) -> Sample {
        let data = vec![n; 33];
        let (name, expr, token, exit) = match ty {
            P::Address => ("address", literal(&[n; 20]), addr(n), vec![n; 20]),
            P::Uint(_) => ("uint", n.to_string(), num(n.into()), word(n.into())),
            P::Int(256) => {
                let mut bytes = vec![255; 32];
                bytes[31] = 0u8.wrapping_sub(n);
                ("sint", format!("-{n}"), T::Int(ethabi::Int::from_big_endian(&bytes)), bytes)
            }
            P::Bool => ("bool", (n % 2 == 1).to_string(), T::Bool(n % 2 == 1), vec![n % 2]),
            P::Bytes => ("bytes", literal(&data), T::Bytes(data.clone()), framed(&data)),
            P::String => {
                let text = format!("Mul λ {n}");
                ("bytes", literal(text.as_bytes()), T::String(text.clone()), framed(text.as_bytes()))
            }
            P::FixedBytes(width) => {
                let raw = vec![n; *width];
                ("bytes", literal(&raw), T::FixedBytes(raw.clone()), framed(&raw))
            }
            P::Array(inner) => {
                let a = sample(inner, n, defs);
                let b = sample(inner, n + 1, defs);
                return Sample {
                    ty: format!("{}[]", a.ty),
                    expr: format!("[{},{}]", a.expr, b.expr),
                    token: T::Array(vec![a.token, b.token]),
                    exit: [2u32.to_le_bytes().to_vec(), a.exit, b.exit].concat(),
                };
            }
            P::Tuple(parts) => {
                let fields = samples(parts, n, defs);
                let name = format!("Record{}", defs.len());
                let body = fields.iter().enumerate().map(|(i,f)| format!("{} f{i};", f.ty))
                    .collect::<Vec<_>>().join("");
                defs.push_str(&format!("struct {name} {{{body}}}"));
                let raw = fields.iter().flat_map(|f| f.exit.iter().copied()).collect::<Vec<_>>();
                return Sample {
                    expr: format!("{name}({})", arguments(&fields)),
                    ty: name,
                    token: T::Tuple(fields.into_iter().map(|f| f.token).collect()),
                    exit: if ty.is_dynamic() { framed(&raw) } else { raw },
                };
            }
            _ => panic!("unhandled corpus sample {ty}"),
        };
        Sample { ty: name.to_string(), expr, token, exit }
    }

    fn samples(types: &[P], n: u8, defs: &mut String) -> Vec<Sample> {
        types.iter().enumerate().map(|(i,ty)| sample(ty, n + i as u8, defs)).collect()
    }

    fn arguments(values: &[Sample]) -> String {
        values.iter().map(|v| v.expr.as_str()).collect::<Vec<_>>().join(",")
    }

    fn tokens(values: &[Sample]) -> Vec<T> {
        values.iter().map(|s| s.token.clone()).collect()
    }

    fn check_encoding(key: &str, receiver: &str, name: &str, types: &[P], constructor: bool) {
        let mut defs = String::new();
        let values = samples(types, 17, &mut defs);
        let args = tokens(&values);
        let mut source = format!("import api from 'item.json';{defs}");
        if !constructor {
            source.push_str(&format!("if(callvalue()==1){{halt {receiver}.selector;}}"));
        }
        source.push_str(&format!("halt {receiver}.encode({});", arguments(&values)));
        let code = compile(&source, &[("item.json", abi(key))]);
        let actual = unframe(execute(&code, 0));
        if constructor {
            assert_eq!(actual, encode(&args), "{key} {receiver}");
            assert_eq!(decode(types, &actual).unwrap(), args);
        } else {
            assert_eq!(unframe(execute(&code, 1)), short_signature(name, types), "{key} {receiver}");
            check_input(&actual, name, types, &args);
        }
    }

    fn check_decoding(key: &str, receiver: &str, name: &str, types: &[P], error: bool) {
        let mut defs = String::new();
        let values = samples(types, 35, &mut defs);
        let args = tokens(&values);
        let raw = if error { calldata(name, types, &args) } else { encode(&args) };
        let decode = format!("{receiver}.decode({})", literal(&raw));
        let body = match values.as_slice() {
            [] => format!("{decode};halt;"),
            [single] => format!("{} result={decode};halt result;", single.ty),
            many => {
                assert!(types.iter().all(|t| *t == P::Uint(256)));
                let names = (0..many.len()).map(|i| format!("v{i}")).collect::<Vec<_>>();
                let bindings = names.iter().map(|x| format!("uint {x}")).collect::<Vec<_>>().join(",");
                format!("({bindings})={decode};uint[{}] results=[{}];halt results;", many.len(), names.join(","))
            }
        };
        let expected = values.into_iter().flat_map(|v| v.exit).collect();
        run(key, &format!("{defs}{body}"), 0, Returned(expected));
    }

    fn sweep(key: &str, counts: [usize; 3], encoding: bool) {
        let entries: Vec<Value> = serde_json::from_str(abi(key)).unwrap();
        let mut seen = [0; 3];
        for item in entries {
            let kind = item["type"].as_str().unwrap();
            match kind {
                "function" => seen[0] += 1,
                "error" => seen[1] += 1,
                "constructor" => seen[2] += 1,
                "event" | "fallback" | "receive" => continue,
                _ => panic!("unexpected ABI item {item}"),
            }
            let name = item["name"].as_str().unwrap_or("constructor");
            let inputs = params(&item["inputs"]);
            let signature = inputs.iter().map(ToString::to_string).collect::<Vec<_>>().join(",");
            let receiver = format!("api.{name}({signature})");
            if encoding {
                check_encoding(key, &receiver, name, &inputs, kind == "constructor");
            } else if kind == "function" {
                check_decoding(key, &receiver, name, &params(&item["outputs"]), false);
            } else if kind == "error" {
                check_decoding(key, &receiver, name, &inputs, true);
            }
        }
        assert_eq!(seen, counts, "{key} functions, errors and constructors");
    }

    macro_rules! corpus {
        ($($module:ident => $key:literal, $counts:expr;)+) => {$(
            mod $module {
                #[test]
                fn selectors_calldata_and_constructor_arguments() {
                    super::sweep($key, $counts, true);
                }

                #[test]
                fn return_values_and_error_payloads() {
                    super::sweep($key, $counts, false);
                }
            }
        )+};
    }

    corpus! {
        usdc => "USDC", [55, 0, 0];
        usdt => "USDT", [32, 0, 1];
        erc721 => "BAYC", [37, 0, 1];
        weth => "WETH", [11, 0, 0];
        v2 => "Router02", [24, 0, 1];
        v3 => "SwapRouter", [17, 0, 1];
        pool => "Pool", [69, 12, 1];
        ens => "ENS", [13, 0, 1];
    }
}

mod scenarios {
    use super::*;
    use std::path::Path;

    fn program(file: &str) -> Vec<u8> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus");
        let tmp = tempfile::tempdir().unwrap();
        let output = tmp.path().join("test.bin");
        mulc::compile_to_file(&root.join(file), &output).unwrap_or_else(|e| panic!("{file}: {e:#}"));
        std::fs::read(output).unwrap()
    }

    fn check_batch(file: &str, amount: u128, calls: Vec<Vec<u8>>) {
        let data = unframe(execute(&program(file), amount));
        check_input(&data, "multicall", &[P::Array(Box::new(P::Bytes))],
            &[T::Array(calls.into_iter().map(T::Bytes).collect())]);
    }

    #[test]
    fn same_transfer_calldata_with_distinct_reply_conventions() {
        let code = program("tokens.mul");
        for n in [0, 1, u128::MAX] {
            let data = unframe(execute(&code, n));
            assert_eq!(&data[..4], &[0xa9, 0x05, 0x9c, 0xbb]);
            check_input(&data, "transfer", &[P::Address, P::Uint(256)], &[addr(17), num(n)]);
        }
        run("USDC", "halt api.transfer(address,uint256).decode(bytes(callvalue()));", 0, Returned(vec![0]));
    }

    #[test]
    fn nft_transfer_overloads_have_distinct_wire_formats() {
        let code = program("nft.mul");
        let mut types = vec![P::Address, P::Address, P::Uint(256)];
        let mut args = vec![addr(17), addr(34), num(7)];
        let short = unframe(execute(&code, 0));
        assert_eq!(&short[..4], &[0x42, 0x84, 0x2e, 0x0e]);
        check_input(&short, "safeTransferFrom", &types, &args);
        types.push(P::Bytes);
        args.push(T::Bytes(vec![0xde, 0xad, 0xbe, 0xef]));
        let long = unframe(execute(&code, 1));
        assert_eq!(&long[..4], &[0xb8, 0x8d, 0x4f, 0xde]);
        check_input(&long, "safeTransferFrom", &types, &args);
    }

    #[test]
    fn weth_deposit_has_no_argument_and_withdraw_takes_one_word() {
        let code = program("weth.mul");
        assert_eq!(unframe(execute(&code, 0)), [0xd0, 0xe3, 0x0d, 0xb0]);
        check_input(&unframe(execute(&code, 91)), "withdraw", &[P::Uint(256)], &[num(91)]);
    }

    #[test]
    fn v2_quote_drives_swap_minimum_and_three_token_route() {
        let data = unframe(execute(&program("v2.mul"), 29));
        check_input(&data, "swapExactTokensForTokens",
            &[P::Uint(256), P::Uint(256), P::Array(Box::new(P::Address)), P::Address, P::Uint(256)],
            &[num(29), num(7), T::Array(vec![addr(17), addr(34), addr(51)]), addr(34), num(4_000_000_000)]);
    }

    #[test]
    fn v3_dynamic_path_inside_tuple_inside_multicall() {
        let path = [vec![17; 20], vec![0, 1, 244], vec![34; 20], vec![0, 11, 184], vec![51; 20]].concat();
        let swap = calldata("exactInput",
            &[P::Tuple(vec![P::Bytes, P::Address, P::Uint(256), P::Uint(256), P::Uint(256)])],
            &[T::Tuple(vec![T::Bytes(path), addr(34), num(4_000_000_000), num(90), num(7)])]);
        check_batch("v3.mul", 90, vec![swap, calldata("refundETH", &[], &[])]);
    }

    #[test]
    fn aave_lending_batch_preserves_order_and_parameter_widths() {
        let supply = calldata("supply", &[P::Address, P::Uint(256), P::Address, P::Uint(16)],
            &[addr(17), num(99), addr(34), num(0)]);
        let borrow = calldata("borrow", &[P::Address, P::Uint(256), P::Uint(256), P::Uint(16), P::Address],
            &[addr(17), num(49), num(2), num(0), addr(34)]);
        let withdraw = calldata("withdraw", &[P::Address, P::Uint(256), P::Address],
            &[addr(17), num(24), addr(34)]);
        check_batch("lending.mul", 99, vec![supply, borrow, withdraw]);
    }

    #[test]
    fn ens_record_uses_decoded_addresses_and_ttl() {
        let data = unframe(execute(&program("registry.mul"), 42));
        check_input(&data, "setRecord", &[P::FixedBytes(32), P::Address, P::Address, P::Uint(64)],
            &[T::FixedBytes(word(42)), T::Address(ethabi::Address::from_low_u64_be(1)),
              T::Address(ethabi::Address::from_low_u64_be(2)), num(3600)]);
    }

    #[test]
    fn all_namespaces_coexist_across_relative_module_imports() {
        let mut source = String::new();
        let mut files = Vec::new();
        for &(key, text) in ABIS {
            source.push_str(&format!("import t{key} from 'abis/{key}.json';"));
            files.push((format!("abis/{key}.json"), text));
        }
        files.push(("lib/read.mul".into(),
            "import tUSDC from '../abis/USDT.json';export fn legacy(){tUSDC.transfer(address,uint256).decode(0x);}"));
        source.push_str("import m from 'lib/read.mul';m.legacy();halt tUSDC.transfer(address,uint256).decode(bytes(callvalue()));");
        let refs: Vec<_> = files.iter().map(|(path,text)| (path.as_str(), *text)).collect();
        assert_eq!(execute(&compile(&source, &refs), 1), Returned(vec![1]));
    }
}

mod invalid {
    use super::*;
    use mulc::sema::ErrorKind::*;

    fn reject(text: &str, body: &str, kind: ErrorKind) -> String {
        let source = format!("import api from 'item.json';{body}");
        let error = resolve("main.mul", &source, &[("item.json", text)]).unwrap_err();
        assert_eq!(error.kind, kind, "{source}: {error}");
        assert_eq!(error.file, "main.mul");
        assert!(error.span.start < error.span.end && error.span.end <= source.len());
        error.message
    }

    #[test]
    fn overload_errors_offer_both_canonical_signatures() {
        for (key, name, left, right) in [
            ("BAYC", "safeTransferFrom", "address,address,uint256", "address,address,uint256,bytes"),
            ("USDC", "permit", "address,address,uint256,uint256,bytes", "address,address,uint256,uint256,uint8,bytes32,bytes32"),
        ] {
            let message = reject(abi(key), &format!("halt api.{name}(address).selector;"), NoMatchingOverload);
            for types in [left, right] {
                assert!(message.contains(&format!("{name}({types})")), "{message}");
            }
        }
    }

    #[test]
    fn complete_import_rejects_duplicate_matching_overloads() {
        let mut items: Vec<Value> = serde_json::from_str(abi("BAYC")).unwrap();
        let duplicate = items.iter().find(|x| x["name"] == "safeTransferFrom"
            && x["inputs"].as_array().unwrap().len() == 3).unwrap().clone();
        items.push(duplicate);
        let text = serde_json::to_string(&items).unwrap();
        reject(&text, "halt api.safeTransferFrom(address,address,uint256).selector;", AmbiguousOverload);
    }

    #[test]
    fn invalid_unreferenced_metadata_cannot_hide_in_large_imports() {
        for &(key, text) in ABIS {
            let wrapped = format!("{{\"abi\":{text}}}");
            reject(&wrapped, "halt;", InvalidAbi);
            let mut items: Vec<Value> = serde_json::from_str(text).unwrap();
            let item = items.iter_mut().rev().find(|x| x["type"] == "function").unwrap();
            item["stateMutability"] = Value::from("unknown");
            reject(&serde_json::to_string(&items).unwrap(), "halt;", InvalidAbi);
            let mut items: Vec<Value> = serde_json::from_str(abi(key)).unwrap();
            let item = items.iter_mut().find(|x| x["type"] == "function" && x["inputs"][0].is_object()).unwrap();
            item["inputs"][0]["type"] = Value::from("uint257");
            reject(&serde_json::to_string(&items).unwrap(), "halt;", InvalidAbi);
        }
    }

    #[test]
    fn missing_components_in_nested_reserve_configuration_invalidate_import() {
        let mut items: Vec<Value> = serde_json::from_str(abi("Pool")).unwrap();
        let item = items.iter_mut().find(|x| x["name"] == "getReserveData").unwrap();
        item["outputs"][0]["components"][0].as_object_mut().unwrap().remove("components");
        reject(&serde_json::to_string(&items).unwrap(), "halt api.getReservesList().selector;", InvalidAbi);
    }

    #[test]
    fn non_callable_items_and_invalid_receivers() {
        for (key, body) in [
            ("WETH", "api.fallback().encode();"),
            ("Router02", "api.receive().encode();"),
            ("BAYC", "api.Approval(address,address,uint256).selector;"),
            ("ENS", "api.constructor(address).selector;"),
            ("SwapRouter", "api.constructor(address,address).decode(0x);"),
        ] {
            reject(abi(key), body, InvalidAbiItem);
        }
        reject(abi("WETH"), "api.deposit().selector();", NotCallable);
        reject(abi("USDT"), "api.permit().selector;", UnknownName);
    }

    #[test]
    fn signatures_and_mul_destinations_must_match() {
        for (key, body, kind) in [
            ("ENS", "api.owner(bytes).selector;", NoMatchingOverload),
            ("Pool", "api.supply(address,uint256,address,uint256).selector;", NoMatchingOverload),
            ("SwapRouter", "api.exactInput((bytes,address,uint256,uint256)).selector;", NoMatchingOverload),
            ("Router02", "api.getAmountsOut(uint256,address[]).encode(1,[1,2]);", TypeMismatch),
            ("BAYC", "api.ownerOf(uint256).encode();", ArityMismatch),
            ("USDC", "uint ok=api.transfer(address,uint256).decode(0x);", TypeMismatch),
            ("USDT", "bool ok=api.transfer(address,uint256).decode(0x);", ArityMismatch),
            ("Pool", "(uint a,uint b)=api.getUserAccountData(address).decode(0x);", ArityMismatch),
            ("Pool", "struct Bad {uint n;} Bad r=api.getReserveData(address).decode(0x);", TypeMismatch),
            ("ENS", "bytes a=api.resolver(bytes32).decode(0x);", TypeMismatch),
        ] {
            reject(abi(key), body, kind);
        }
    }

    fn malformed(key: &str, receiver: &str, raw: &[u8]) {
        run(key, &format!("api.{receiver}.decode({});halt 1;", literal(raw)), 0, Reverted(vec![]));
    }

    #[test]
    fn strict_return_conventions_distinguish_void_bool_and_address() {
        malformed("USDC", "transfer(address,uint256)", &[]);
        malformed("USDC", "transfer(address,uint256)", &word(2));
        malformed("USDT", "transfer(address,uint256)", &word(1));
        malformed("WETH", "deposit()", &[0]);
        malformed("BAYC", "ownerOf(uint256)", &[255; 32]);
        malformed("ENS", "ttl(bytes32)", &word(1u128 << 64));
        malformed("ENS", "owner(bytes32)", &[1; 20]);
    }

    #[test]
    fn pool_errors_require_exact_selector_argument_width_and_length() {
        let valid = calldata("AddressEmptyCode", &[P::Address], &[addr(19)]);
        let receiver = "AddressEmptyCode(address)";
        for end in [0, 1, 3, 4, 35] {
            malformed("Pool", receiver, &valid[..end]);
        }
        let mut dirty = valid.clone();
        dirty[4] = 1;
        malformed("Pool", receiver, &dirty);
        malformed("Pool", receiver, &[valid, vec![0]].concat());
        malformed("Pool", "AssetNotListed()", &short_signature("CallerNotPoolAdmin", &[]));
    }

    #[test]
    fn dynamic_replies_reject_missing_reordered_or_shared_tails() {
        let valid = encode(&[T::Array(vec![T::Bytes(vec![1]), T::Bytes(vec![2])])]);
        let receiver = "multicall(bytes[])";
        for key in ["SwapRouter", "Pool"] {
            run(key, &format!("api.{receiver}.decode({});halt 1;", literal(&valid)), 0, Returned(word(1)));
            for (first, second) in [(0,128), (64,64), (128,64), (96,128), (64,160)] {
                let mut dirty = valid.clone();
                dirty[64..96].copy_from_slice(&word(first));
                dirty[96..128].copy_from_slice(&word(second));
                malformed(key, receiver, &dirty);
            }
            let mut dirty = valid.clone();
            *dirty.last_mut().unwrap() = 1;
            malformed(key, receiver, &dirty);
            malformed(key, receiver, &valid[..valid.len()-1]);
            malformed(key, receiver, &[valid.clone(), word(0)].concat());
        }
    }

    #[test]
    fn unused_nested_reserve_fields_still_require_canonical_words() {
        let prefix = "struct Config {uint data;}
        struct Reserve {Config config;uint a;uint b;uint c;uint d;uint e;uint stamp;uint id;
        address t;address u;address v;address w;uint x;uint y;uint z;}";
        let raw = (1..=15).flat_map(word).collect::<Vec<_>>();
        let source = |data: &[u8]| format!("{prefix} Reserve r=api.getReserveData(address).decode({});halt r.config.data;", literal(data));
        run("Pool", &source(&raw), 0, Returned(word(1)));
        for field in [1, 6, 7, 8, 11, 14] {
            let mut dirty = raw.clone();
            dirty[32 * field] = 1;
            run("Pool", &source(&dirty), 0, Reverted(vec![]));
        }
    }
}

mod properties {
    use super::*;
    use proptest::collection::vec;

    fn payload() -> impl Strategy<Value = Vec<u8>> {
        prop_oneof![
            3 => (prop::sample::select(vec![0usize, 1, 4, 20, 31, 32, 33, 63, 64, 65, 96]), any::<u8>())
                .prop_map(|(n, b)| vec![b; n]),
            2 => vec(any::<u8>(), 0..130),
        ]
    }

    fn reply(raw: &[u8], body: &str) -> String {
        format!("(bool ok,bytes raw)=call({},0,{});if(!ok){{revert 'echo';}}{body}",
            literal(&runtime::ECHO), literal(raw))
    }

    fn input(key: &str, body: &str, n: u128, name: &str, types: &[P], args: &[T]) {
        let source = format!("import api from 'item.json';{body}");
        let actual = unframe(execute(&compile(&source, &[("item.json", abi(key))]), n));
        check_input(&actual, name, types, args);
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 32, max_shrink_iters: 24, failure_persistence: None, ..Default::default()
        })]

        #[test]
        fn transfer_amounts_span_full_uint256(to in any::<[u8;20]>(), value in any::<[u8;32]>()) {
            let amount = ethabi::Uint::from_big_endian(&value);
            let body = format!("halt api.transfer(address,uint256).encode({},{amount});", literal(&to));
            for key in ["USDT", "USDC", "WETH"] {
                input(key, &body, 0, "transfer", &[P::Address, P::Uint(256)], &[T::Address(to.into()), T::Uint(amount)]);
            }
        }

        #[test]
        fn usdc_permit_overloads_remain_stable_under_abi_reordering(
            sig in payload(), v in any::<u8>(), n in any::<u128>(), rotate in 0usize..72,
        ) {
            let mut items: Vec<Value> = serde_json::from_str(abi("USDC")).unwrap();
            items.rotate_left(rotate);
            let text = serde_json::to_string(&items).unwrap();
            let source = format!("import a from 'token.json';address x={};address y={};
            if(callvalue()==0){{halt a.permit(address,address,uint256,uint256,bytes).encode(x,y,{n},9,{});}}
            halt a.permit(address,address,uint256,uint256,uint8,bytes32,bytes32)
              .encode(x,y,{n},9,{v},bytes(uint(1)),bytes(uint(2)));",
                literal(&[1;20]), literal(&[2;20]), literal(&sig));
            let code = compile(&source, &[("token.json", &text)]);
            let mut types = vec![P::Address, P::Address, P::Uint(256), P::Uint(256)];
            let mut args = vec![addr(1), addr(2), num(n), num(9)];
            types.push(P::Bytes);
            args.push(T::Bytes(sig));
            check_input(&unframe(execute(&code, 0)), "permit", &types, &args);
            types.pop();
            args.pop();
            types.extend([P::Uint(8), P::FixedBytes(32), P::FixedBytes(32)]);
            args.extend([num(v.into()), T::FixedBytes(word(1)), T::FixedBytes(word(2))]);
            check_input(&unframe(execute(&code, 1)), "permit", &types, &args);
        }

        #[test]
        fn safe_transfer_data_remains_a_fourth_argument_even_when_empty(data in payload(), n in any::<u128>()) {
            let body = format!("halt api.safeTransferFrom(address,address,uint256,bytes).encode({},{},callvalue(),{});",
                literal(&[1;20]), literal(&[2;20]), literal(&data));
            input("BAYC", &body, n, "safeTransferFrom", &[P::Address, P::Address, P::Uint(256), P::Bytes],
                &[addr(1), addr(2), num(n), T::Bytes(data)]);
        }

        #[test]
        fn weth_withdraw_and_balance_use_runtime_amounts(n in any::<u128>()) {
            input("WETH", "uint amount=api.balanceOf(address).decode(bytes(callvalue()));
            halt api.withdraw(uint256).encode(amount);", n, "withdraw", &[P::Uint(256)], &[num(n)]);
        }

        #[test]
        fn v2_variable_length_routes_and_amounts(path in vec(any::<[u8;20]>(), 0..8), n in any::<u128>()) {
            let mut body = String::from("address[] path=address[]();");
            for a in &path {
                body.push_str(&format!("push(path,{});", literal(a)));
            }
            body.push_str("halt api.getAmountsOut(uint256,address[]).encode(callvalue(),path);");
            let addresses = T::Array(path.iter().map(|a| T::Address((*a).into())).collect());
            input("Router02", &body, n, "getAmountsOut", &[P::Uint(256), P::Array(Box::new(P::Address))],
                &[num(n), addresses]);
            let amounts: Vec<_> = (0..path.len()).map(|i| n.wrapping_add(i as u128)).collect();
            let raw = encode(&[T::Array(amounts.iter().copied().map(num).collect())]);
            let expected = [(amounts.len() as u32).to_le_bytes().to_vec(), amounts.into_iter().flat_map(word).collect()].concat();
            run("Router02", &reply(&raw, "halt api.getAmountsOut(uint256,address[]).decode(raw);"), 0, Returned(expected));
        }

        #[test]
        fn v3_fee_range_checked_inside_tuple(fee in prop_oneof![0u128..(1<<25), Just(16777215u128), Just(16777216u128)]) {
            let body = format!("struct Swap {{address a;address b;uint fee;address to;uint d;uint n;uint m;uint limit;}}
            Swap s=Swap({},{},callvalue(),{},10,20,3,1);
            halt api.exactInputSingle((address,address,uint24,address,uint256,uint256,uint256,uint160)).encode(s);",
                literal(&[1;20]), literal(&[2;20]), literal(&[3;20]));
            if fee >= 1<<24 {
                run("SwapRouter", &body, fee, Reverted(vec![]));
            } else {
                let types = P::Tuple(vec![P::Address, P::Address, P::Uint(24), P::Address,
                    P::Uint(256), P::Uint(256), P::Uint(256), P::Uint(160)]);
                let arg = T::Tuple(vec![addr(1), addr(2), num(fee), addr(3), num(10), num(20), num(3), num(1)]);
                input("SwapRouter", &body, fee, "exactInputSingle", &[types], &[arg]);
            }
        }

        #[test]
        fn nested_multicall_replies_preserve_empty_and_unaligned_elements(items in vec(payload(), 0..6)) {
            let raw = encode(&[T::Array(items.iter().cloned().map(T::Bytes).collect())]);
            let mut expected = (items.len() as u32).to_le_bytes().to_vec();
            for item in &items { expected.extend(framed(item)); }
            let body = reply(&raw, "bytes[] results=api.multicall(bytes[]).decode(raw);halt results;");
            for key in ["SwapRouter", "Pool"] {
                run(key, &body, 0, Returned(expected.clone()));
            }
        }

        #[test]
        fn pool_dynamic_struct_decodes_each_field(
            ltv in any::<u16>(), threshold in any::<u16>(), bonus in any::<u16>(),
            oracle in any::<[u8;20]>(), label in "[a-zA-Z0-9 ]{0,70}",
        ) {
            let raw = encode(&[T::Tuple(vec![num(ltv.into()), num(threshold.into()), num(bonus.into()),
                T::Address(oracle.into()), T::String(label.clone())])]);
            let payload = [word(ltv.into()), word(threshold.into()), word(bonus.into()), oracle.to_vec(),
                framed(label.as_bytes())].concat();
            let body = reply(&raw, "struct Category {uint a;uint b;uint c;address source;bytes label;}
            Category category=api.getEModeCategoryData(uint8).decode(raw);halt category;");
            run("Pool", &body, 0, Returned(framed(&payload)));
        }

        #[test]
        fn pool_custom_errors_reject_any_single_selector_bit_flip(target in any::<[u8;20]>(), bit in 0usize..32) {
            let mut raw = calldata("AddressEmptyCode", &[P::Address], &[T::Address(target.into())]);
            let body = "halt api.AddressEmptyCode(address).decode(raw);";
            run("Pool", &reply(&raw, body), 0, Returned(target.to_vec()));
            raw[bit / 8] ^= 1 << (bit % 8);
            run("Pool", &reply(&raw, body), 0, Reverted(vec![]));
        }

        #[test]
        fn ens_node_requires_exactly_32_bytes(node in prop_oneof![vec(any::<u8>(), 30..35), payload()]) {
            let body = reply(&node, "halt api.resolver(bytes32).encode(raw);");
            if node.len() == 32 {
                input("ENS", &body, 0, "resolver", &[P::FixedBytes(32)], &[T::FixedBytes(node)]);
            } else {
                run("ENS", &body, 0, Reverted(vec![]));
            }
        }

        #[test]
        fn ens_address_words_require_zero_extension(a in any::<[u8;20]>(), byte in 0usize..12, dirty in 1u8..=255) {
            let mut raw = encode(&[T::Address(a.into())]);
            let body = "halt api.owner(bytes32).decode(raw);";
            run("ENS", &reply(&raw, body), 0, Returned(a.to_vec()));
            raw[byte] = dirty;
            run("ENS", &reply(&raw, body), 0, Reverted(vec![]));
        }

        #[test]
        fn token_uri_rejects_truncation_and_trailing_data(text in "[a-z0-9]{0,96}", index in any::<usize>(), extra in 1usize..34) {
            let mut raw = encode(&[T::String(text.clone())]);
            let body = "halt api.tokenURI(uint256).decode(raw);";
            run("BAYC", &reply(&raw, body), 0, Returned(framed(text.as_bytes())));
            let end = index % raw.len();
            run("BAYC", &reply(&raw[..end], body), 0, Reverted(vec![]));
            raw.resize(raw.len()+extra, 0);
            run("BAYC", &reply(&raw, body), 0, Reverted(vec![]));
        }
    }
}


macro_rules! fixtures {
    ($($key:literal),+) => {
        const ABIS: &[(&str, &str)] = &[$(
            ($key, include_str!(concat!("corpus/abis/", $key, ".json")))
        ),+];
    };
}

fixtures!("USDC", "USDT", "BAYC", "WETH", "Router02", "SwapRouter", "Pool", "ENS");

fn abi(key: &str) -> &'static str {
    ABIS.iter().find(|(name, _)| *name == key).unwrap().1
}

fn compile(source: &str, files: &[(&str, &str)]) -> Vec<u8> {
    let analysis = resolve("main.mul", source, files)
        .unwrap_or_else(|e| panic!("{source}\n{e}"));
    mulc::codegen::generate_typed(&analysis).unwrap_or_else(|e| panic!("{source}\n{e:#}"))
}

fn run(key: &str, body: &str, value: u128, expected: Outcome) {
    let source = format!("import api from 'item.json';{body}");
    let code = compile(&source, &[("item.json", abi(key))]);
    assert_eq!(execute(&code, value), expected, "{key}: {body}");
}

fn num(n: u128) -> T {
    T::Uint(n.into())
}

fn addr(byte: u8) -> T {
    T::Address([byte; 20].into())
}

fn framed(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(), data.to_vec()].concat()
}

fn calldata(name: &str, types: &[P], args: &[T]) -> Vec<u8> {
    let mut result = short_signature(name, types).to_vec();
    result.extend(encode(args));
    result
}

fn check_input(data: &[u8], name: &str, types: &[P], args: &[T]) {
    assert_eq!(data, calldata(name, types, args), "{name}");
    assert_eq!(decode(types, &data[4..]).unwrap(), args, "{name}");
}

fn unframe(result: Outcome) -> Vec<u8> {
    let Returned(raw) = result else { panic!("expected bytes, got {result:?}") };
    assert_eq!(raw[..4], ((raw.len() - 4) as u32).to_le_bytes());
    raw[4..].to_vec()
}

#[test]
fn pinned_mainnet_abi_files_match_manifest() {
    let entries: Value = serde_json::from_str(include_str!("corpus/manifest.json")).unwrap();
    assert_eq!(entries.as_object().unwrap().len(), ABIS.len());
    for &(key, text) in ABIS {
        let m = &entries[key];
        assert_eq!(m["chain_id"], 1);
        assert!(m["deployment_block"].as_u64().unwrap() > 0);
        for field in ["contract", "compiler", "source", "license"] {
            assert!(!m[field].as_str().unwrap().is_empty(), "{key}: {field}");
        }
        for (field, size) in [("endpoint", 20), ("abi_address", 20), ("deployment_tx", 32)] {
            let hex = m[field].as_str().unwrap().strip_prefix("0x").unwrap();
            assert_eq!(revm::primitives::hex::decode(hex).unwrap().len(), size);
        }
        assert!(m["source"].as_str().unwrap().ends_with(m["abi_address"].as_str().unwrap()));
        assert_eq!(m["abi_sha3_256"], format!("{:x}", Sha3_256::digest(text.as_bytes())), "{key}");
    }
}
