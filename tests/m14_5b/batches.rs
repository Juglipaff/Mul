use super::*;

macro_rules! counts {
    ($($name:ident: $n:expr),+) => {$(
        #[test]
        fn $name() {
            let rows=series(runtime::VM,$n);
            let src=format!("{BUILD}halt b.submitBatch(Order[]).encode(orders);");
            expect(&src,$n as u128,Returned(frame(&calldata(&rows))));
        }
    )+};
}

counts!(empty:0,single:1,pair:2,three:3,seven:7,eight:8,nine:9,sixteen:16,thirty_two:32);

#[test]
fn one_program_handles_all_counts() {
    let code=compile(&format!("{BUILD}halt (Order[]).encode(orders);"));
    for n in [8,0,1,9,3,16] {
        assert_eq!(execute(&code,n as u128),encoded(&series(runtime::VM,n)));
    }
}

#[test]
fn mixed_offsets_padding_and_order() {
    let rows=[0,1,20,31,32,33,63,64,65,257].into_iter().enumerate()
        .map(|(i,len)| Order([i as u8;20],u128::MAX-i as u128,pattern(len))).collect::<Vec<_>>();
    expect(&format!("{}halt (Order[]).encode(orders);",pushes(&rows)),0,encoded(&rows));
}

#[test]
fn full_width_uint_and_high_address() {
    let src=format!("Order[] orders=[Order({},callvalue()-1,0x)];halt (Order[]).encode(orders);",literal(&[255;20]));
    let mut expected=wire(&[Order([255;20],0,vec![])]);
    expected[128..160].fill(255);
    expect(&src,0,Returned(frame(&expected)));
}

#[test]
fn filtered_loop_preserves_insertion_order() {
    let src="Order[] orders=Order[]();uint i=0;while{if(i==callvalue()){break;}i=i+1;
        if(i%2==0){continue;}push(orders,Order(caller(),i,bytes(i)));if(i==7){break;}}
        halt (Order[]).encode(orders);";
    let rows=[1,3,5,7].map(|i|Order(runtime::USER,i,word(i)));
    expect(src,12,encoded(&rows));
    expect(src,0,encoded(&[]));
}

#[test]
fn duplicate_rows_are_independent_values() {
    let src="Order x=Order(self(),1,'a');Order[] orders=Order[]();push(orders,x);push(orders,x);
        x.memo='later';orders[0].maker=caller();orders[1].amount=7;halt (Order[]).encode(orders);";
    expect(src,0,encoded(&[Order(runtime::USER,1,b"a".to_vec()),Order(runtime::VM,7,b"a".to_vec())]));
}

#[test]
fn previous_encoding_and_shared_array_survive_mutation() {
    let src=format!("{BUILD}Order[] saved=orders;bytes before=(Order[]).encode(orders);
        orders[1].memo='longer';pop(orders);push(orders,Order(caller(),7,'end'));
        saved[0].amount=99;halt concat(before,concat((Order[]).encode(saved),(Order[]).encode(orders)));");
    let original=series(runtime::VM,3);
    let mut saved=original.clone();
    saved[0].1=99;
    let mut changed=original.clone();
    changed[1].2=b"longer".to_vec();
    changed[2]=Order(runtime::USER,7,b"end".to_vec());
    expect(&src,3,Returned(frame(&[wire(&original),wire(&saved),wire(&changed)].concat())));
}

#[test]
fn helper_receives_snapshot() {
    let src=format!("fn add(Order[] xs,uint x)->Order[]{{push(xs,Order(caller(),x,'a'));return xs;}}
        {BUILD}Order[] other=add(orders,9);halt concat((Order[]).encode(orders),(Order[]).encode(other));");
    let rows=series(runtime::VM,3);
    let mut more=rows.clone();
    more.push(Order(runtime::USER,9,vec![97]));
    expect(&src,3,Returned(frame(&[wire(&rows),wire(&more)].concat())));
}

#[test]
fn shrinking_memo_has_clean_padding() {
    let src=format!("bytes memo={};Order[] orders=Order[]();uint i=callvalue();
        while{{if(i==0){{break;}}memo=slice(memo,0,i);push(orders,Order(self(),i,memo));i=i-1;}}
        halt (Order[]).encode(orders);",literal(&[255;64]));
    let rows=(1..=9).rev().map(|i|Order(runtime::VM,i,vec![255;i as usize])).collect::<Vec<_>>();
    expect(&src,9,encoded(&rows));
}

#[test]
fn value_producers_run_once_left_to_right() {
    let src=format!("fn tick()->uint{{(bool ok,bytes r)=call({},0,0x);if(!ok){{revert;}}return uint(r);}}
        Order[] orders=Order[]();uint i=0;while{{if(i==callvalue()){{break;}}
        push(orders,Order(self(),tick(),bytes(tick())));i=i+1;}}
        halt concat((Order[]).encode(orders),bytes(tick()));",literal(&runtime::COUNTER));
    let rows=(0..4).map(|i|Order(runtime::VM,2*i+1,word(2*i+2))).collect::<Vec<_>>();
    expect(&src,4,Returned(frame(&[wire(&rows),word(9)].concat())));
}

#[test]
fn late_width_violation_even_when_only_length_used() {
    let src="Order[] orders=[Order(self(),1,'a'),Order(caller(),callvalue(),'b')];
        halt len(((address,uint8,bytes)[]).encode(orders));";
    let rows=[Order(runtime::VM,1,vec![97]),Order(runtime::USER,255,vec![98])];
    expect(src,255,Returned(word(wire(&rows).len() as u128)));
    expect(src,256,Reverted(vec![]));
}

#[test]
fn late_bad_index_cannot_reach_submission() {
    let src=format!("{BUILD}orders[callvalue()].memo='x';halt b.submitBatch(Order[]).encode(orders);");
    for n in [0,1,8] { expect(&src,n,Reverted(vec![])); }
}

#[test]
fn selector_and_plain_encoding_use_same_tuple_offsets() {
    let src=format!("{BUILD}bytes raw=b.submitBatch(Order[]).encode(orders);
        halt concat(raw,(Order[]).encode(orders));");
    let rows=series(runtime::VM,5);
    expect(&src,5,Returned(frame(&[calldata(&rows),wire(&rows)].concat())));
}

#[test]
fn malformed_batch_cannot_be_forwarded_by_reencoding() {
    let rows=[Order(runtime::VM,1,vec![1]),Order(runtime::USER,2,vec![2])];
    let raw=wire(&rows);
    let check=|data:&[u8],expected| expect(&format!("Order[] orders=(Order[]).decode({});
        halt b.submitBatch(Order[]).encode(orders);",literal(data)),0,expected);
    check(&raw,Returned(frame(&calldata(&rows))));
    let mut duplicate=raw.clone();
    duplicate[96..128].copy_from_slice(&raw[64..96]);
    let mut dirty=raw.clone();
    *dirty.last_mut().unwrap()=1;
    let mut maker=raw.clone();
    maker[128]=1;
    for invalid in [duplicate,dirty,maker,raw[..raw.len()-1].to_vec(),[raw,word(0)].concat()] {
        check(&invalid,Reverted(vec![]));
    }
}

#[test]
fn rejected_submission_preserves_exact_payload() {
    let src=format!("{BUILD}(bool ok,bytes raw)=call({},0,b.submitBatch(Order[]).encode(orders));
        if(!ok){{revert raw;}}halt 1;",literal(&runtime::FAIL));
    expect(&src,4,Reverted(frame(&calldata(&series(runtime::VM,4)))));
}
