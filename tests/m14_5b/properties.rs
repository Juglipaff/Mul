use super::*;
use proptest::prelude::*;

fn memo() -> impl Strategy<Value=Vec<u8>> {
    prop_oneof![0usize..130,prop::sample::select(vec![0usize,1,19,20,21,31,32,33,63,64,65,128])]
        .prop_flat_map(|n|prop::collection::vec(any::<u8>(),n))
}

fn row() -> impl Strategy<Value=Order> {
    (any::<[u8;20]>(),any::<u128>(),memo()).prop_map(|(a,n,m)|Order(a,n,m))
}

proptest! {
    #![proptest_config(ProptestConfig {cases:24,max_shrink_iters:24,failure_persistence:None,..Default::default()})]

    #[test]
    fn arbitrary_orders_match_independent_abi(rows in prop::collection::vec(row(),0..10)) {
        let src=format!("{}halt b.submitBatch(Order[]).encode(orders);",pushes(&rows));
        expect(&src,0,Returned(frame(&calldata(&rows))));
    }

    #[test]
    fn runtime_filter_and_variable_memo_lengths(n in 0usize..15, modulus in 2usize..6, data in memo()) {
        let src=format!("bytes m={};Order[] orders=Order[]();uint i=0;while{{if(i==callvalue()){{break;}}
            i=i+1;if(i%{modulus}==0){{continue;}}push(orders,Order(self(),i,slice(m,0,i%(len(m)+1))));}}
            halt (Order[]).encode(orders);",payload(&data));
        let rows=(1..=n).filter(|i|i%modulus!=0)
            .map(|i|Order(runtime::VM,i as u128,data[..i%(data.len()+1)].to_vec())).collect::<Vec<_>>();
        expect(&src,n as u128,encoded(&rows));
    }

    #[test]
    fn mutation_history_keeps_independent_snapshots(
        ops in prop::collection::vec((0usize..6,any::<usize>(),row()),1..11)
    ) {
        let mut rows=series(runtime::VM,2);
        let mut saved=rows.clone();
        let mut src=format!("{}Order[] saved=orders;",pushes(&rows));
        for (op,seed,order) in ops {
            let k=seed%rows.len().max(1);
            match op {
                0 if !rows.is_empty() => {src.push_str("pop(orders);");rows.pop();}
                1 if !rows.is_empty() => {
                    src.push_str(&format!("orders[{k}].memo={};",payload(&order.2)));
                    rows[k].2=order.2;
                }
                2 if !rows.is_empty() => {
                    src.push_str(&format!("orders[{k}].amount={};",order.1));
                    rows[k].1=order.1;
                }
                3 => {src.push_str("saved=orders;");saved=rows.clone();}
                4 => {src.push_str("orders=saved;");rows=saved.clone();}
                _ => {
                    src.push_str(&format!("push(orders,Order({},{},{}));",
                        literal(&order.0),order.1,payload(&order.2)));
                    rows.push(order);
                }
            }
        }
        src.push_str("halt concat((Order[]).encode(saved),(Order[]).encode(orders));");
        expect(&src,0,Returned(frame(&[wire(&saved),wire(&rows)].concat())));
    }

    #[test]
    fn decoded_slice_uses_its_own_offset_base(rows in prop::collection::vec(row(),1..9),
        start in 0usize..12, width in 0usize..12) {
        let start=start%(rows.len()+1);
        let len=width%(rows.len()-start+1);
        let src=format!("Order[] all=(Order[]).decode({});Order[] orders=slice(all,callvalue(),{len});
            halt b.submitBatch(Order[]).encode(orders);",literal(&wire(&rows)));
        expect(&src,start as u128,Returned(frame(&calldata(&rows[start..start+len]))));
    }

    #[test]
    fn dynamic_failure_at_any_element(n in 1usize..10, index in 0usize..10) {
        let src=format!("Order[] orders=Order[]();uint i=0;while{{if(i=={n}){{break;}}
            uint x=i;if(i==callvalue()){{x=256;}}push(orders,Order(self(),x,0x));i=i+1;}}
            halt ((address,uint8,bytes)[]).encode(orders);");
        let code=compile(&src);
        let rows=(0..n).map(|i|Order(runtime::VM,i as u128,vec![])).collect::<Vec<_>>();
        prop_assert_eq!(execute(&code,n as u128),encoded(&rows));
        prop_assert_eq!(execute(&code,(index%n) as u128),Reverted(vec![]));
    }

    #[test]
    fn each_reused_external_reply_is_snapshotted(n in 0usize..12) {
        let src=format!("Order[] orders=Order[]();uint i=0;while{{if(i==callvalue()){{break;}}
            (bool ok,bytes r)=call({},0,0x);if(!ok){{revert;}}
            push(orders,Order(self(),uint(r),r));i=i+1;}}halt (Order[]).encode(orders);",literal(&runtime::COUNTER));
        let rows=(1..=n as u128).map(|i|Order(runtime::VM,i,word(i))).collect::<Vec<_>>();
        expect(&src,n as u128,encoded(&rows));
    }
}
