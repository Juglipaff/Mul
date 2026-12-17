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
