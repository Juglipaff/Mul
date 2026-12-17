use super::*;

fn maker() -> [u8;20] {
    fixture().env.executor.as_slice().try_into().unwrap()
}

fn transfer() -> (Address,Vec<u8>) {
    (fixture().env.asset,abi("transfer(address,uint256)",&[address(Address::from(runtime::USER)),num(1)]))
}

const PAY: &str = "(bool sent,bytes reply)=call(token,0,t.transfer(address,uint256).encode(caller(),1));
    if(!sent || !t.transfer(address,uint256).decode(reply)){revert;}";

#[test]
fn reads_observe_intervening_transfers_in_order() {
    let code=program(&format!("Order[] orders=Order[]();uint i=0;while{{if(i==callvalue()){{break;}}
        {READ}push(orders,Order(self(),owned,bytes(i)));{PAY}i=i+1;}}{SEND}halt uint(raw);"));
    let rows=(0..5).map(|i|Order(maker(),FUNDS-i,word(i))).collect::<Vec<_>>();
    let mut calls=Calls::new();
    for _ in &rows {
        calls.extend(reads(1));
        calls.push(transfer());
    }
    calls.push((fixture().env.book,calldata(&rows)));
    let cost=measure(&code,"changing balances",5,digest(&rows),false,calls);
    assert_eq!(metric(&cost,"logs"),5);
}

#[test]
fn failed_read_stops_at_first_failure_and_rolls_back_payment() {
    let e=&fixture().env;
    let code=program(&format!("{PAY}Order[] orders=Order[]();uint i=0;while{{if(i==8){{break;}}
        bytes query=t.balanceOf(address).encode(self());if(i==callvalue()){{query=0xdeadbeef;}}
        (bool ok,bytes data)=call(token,0,query);if(!ok){{revert i;}}
        push(orders,Order(self(),t.balanceOf(address).decode(data),0x));i=i+1;}}
        {SEND}halt uint(raw);"));
    for pos in [0,1,4,7] {
        let mut calls=vec![transfer()];
        calls.extend(reads(pos));
        calls.push((e.asset,vec![0xde,0xad,0xbe,0xef]));
        measure(&code,"failed read",pos,word(pos as u128),true,calls);
    }
}

#[test]
fn successful_short_read_reverts_before_submission() {
    let code=program(&format!("{PAY}{}(bool ok,bytes data)=call(0x0000000000000000000000000000000000000004,0,0x01);
        if(!ok){{revert 1;}}push(orders,Order(self(),t.balanceOf(address).decode(data),0x));
        {SEND}halt uint(raw);",live("0x")));
    let mut calls=vec![transfer()];
    calls.extend(reads(3));
    calls.push((Address::from_slice(&word(4)[12..]),vec![1]));
    measure(&code,"short read",3,vec![],true,calls);
}

#[test]
fn failed_read_can_be_handled_without_inserting_a_hole() {
    let e=&fixture().env;
    let code=program(&format!("Order[] orders=Order[]();uint i=0;while{{if(i==6){{break;}}
        i=i+1;bytes query=t.balanceOf(address).encode(self());if(i%2==0){{query=0xdeadbeef;}}
        (bool ok,bytes data)=call(token,0,query);if(!ok){{continue;}}
        push(orders,Order(self(),t.balanceOf(address).decode(data),bytes(i)));}}
        {SEND}halt uint(raw);"));
    let rows=[1,3,5].map(|i|Order(maker(),FUNDS,word(i)));
    let mut calls=Calls::new();
    for _ in &rows {
        calls.extend(reads(1));
        calls.push((e.asset,vec![0xde,0xad,0xbe,0xef]));
    }
    calls.push((e.book,calldata(&rows)));
    measure(&code,"skip failed reads",0,digest(&rows),false,calls);
}

#[test]
fn book_rejection_bubbles_exact_error_and_undoes_earlier_transfer() {
    let e=&fixture().env;
    let code=program(&format!("{PAY}Order[] orders=Order[]();uint i=0;while{{if(i==8){{break;}}
        uint x=i+1;if(i==callvalue()){{x=0;}}push(orders,Order(self(),x,'a'));i=i+1;}}
        {SEND}halt uint(raw);"));
    let error=abi("Error(string)",&[Token::String("empty order".into())]);
    for bad in [0,4,7] {
        let mut rows=(1..=8).map(|i|Order(maker(),i,vec![97])).collect::<Vec<_>>();
        rows[bad].1=0;
        measure(&code,"book rejection",bad,frame(&error),true,
            vec![transfer(),(e.book,calldata(&rows))]);
    }
}

#[test]
fn caller_revert_undoes_submission_storage_and_transfer_log() {
    let code=program(&format!("{}{SEND}{PAY}revert uint(raw);",live("bytes(i)")));
    let rows=(0..8).map(|i|Order(maker(),FUNDS,word(i))).collect::<Vec<_>>();
    let mut calls=reads(8);
    calls.push((fixture().env.book,calldata(&rows)));
    calls.push(transfer());
    measure(&code,"caller revert",8,digest(&rows),true,calls);
}

#[test]
fn second_submission_sees_new_values_and_preserves_first_reply() {
    let e=&fixture().env;
    let code=program(&format!("{BUILD}{SEND}orders[0].memo='updated';orders[1].amount=99;
        (bool ok,bytes data)=call(book,0,b.submitBatch(Order[]).encode(orders));
        if(!ok){{revert data;}}halt concat(raw,data);"));
    let first=series(maker(),4);
    let mut second=first.clone();
    second[0].2=b"updated".to_vec();
    second[1].1=99;
    let calls=vec![(e.book,calldata(&first)),(e.book,calldata(&second))];
    measure(&code,"two submissions",4,frame(&[digest(&first),digest(&second)].concat()),false,calls);
}

#[test]
fn handled_book_failure_leaves_no_partial_count_or_total() {
    let e=&fixture().env;
    let code=program(&format!("{BUILD}orders[2].amount=0;
        (bool done,bytes raw)=call(book,0,b.submitBatch(Order[]).encode(orders));if(done){{revert;}}
        (bool a,bytes count)=call(book,0,b.count().encode());
        (bool c,bytes total)=call(book,0,b.total().encode());
        if(!a || !c){{revert;}}halt concat(count,total);"));
    let mut rows=series(maker(),4);
    rows[2].1=0;
    let calls=vec![(e.book,calldata(&rows)),(e.book,selector("count()")),(e.book,selector("total()"))];
    let cost=measure(&code,"handled failure",4,frame(&[0;64]),false,calls);
    assert_eq!(metric(&cost,"storage_changes"),0);
}

proptest! {
    #![proptest_config(ProptestConfig {cases:12,max_shrink_iters:12,failure_persistence:None,..Default::default()})]

    #[test]
    fn variable_memos_reach_real_book_exactly(
        memos in prop::collection::vec(prop::collection::vec(any::<u8>(),0..80),0..9)
    ) {
        let rows=memos.into_iter().enumerate().map(|(i,m)|
            Order(if i%2==0 {maker()} else {runtime::USER},i as u128+1,m)).collect::<Vec<_>>();
        let code=program(&format!("{}{SEND}halt uint(raw);",pushes(&rows)));
        measure(&code,"mixed memos",rows.len(),digest(&rows),false,
            vec![(fixture().env.book,calldata(&rows))]);
    }

    #[test]
    fn arbitrary_runtime_count_and_payload_budget(n in 2usize..17, width in 0usize..98) {
        let memo=pattern(width);
        let code=program(&format!("{}{SEND}halt uint(raw);",live(&payload(&memo))));
        let table=samples(&[1,n],|count|submit(count,&memo,&code));
        let padded=width.div_ceil(32) as u64*32;
        slope("random batch",&table,"execution_gas",48_000+padded*20,2_000);
        slope("random batch",&table,"peak_frame_bytes",384+padded*2,256);
    }
}
