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
