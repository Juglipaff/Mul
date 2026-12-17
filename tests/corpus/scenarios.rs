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
