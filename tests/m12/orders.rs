use super::*;

fn source(holders: &[String], abort: bool) -> String {
    let makers = if holders.is_empty() { "address[]()".to_owned() } else { format!("[{}]",holders.join(",")) };
    let exit = if abort { "revert 'cancel';" } else { "halt result;" };
    format!("import book from 'Book.json';import payments from 'lib/payments.mul';
        struct Order {{address maker;uint amount;bytes memo;}}
        address[] makers={makers};
        Order[] orders=Order[]();
        uint i=0;
        while{{
            if(i==len(makers)){{break;}}
            uint amount=payments.available($TOKEN,makers[i]);
            bytes memo=slice(bytes(i+1),32-i,i);
            push(orders,Order(makers[i],amount,memo));
            i=i+1;
        }}
        bytes data=book.submitBatch(Order[]).encode(orders);
        (bool ok,bytes raw)=call($BOOK,0,data);
        if(!ok){{revert raw;}}
        bytes result=book.submitBatch(Order[]).decode(raw);
        {exit}")
}

fn digest(holders: &[String], amounts: &[u128]) -> Vec<u8> {
    let orders = holders.iter().zip(amounts).enumerate().map(|(i,(owner,amount))| {
        let memo = word(i as u128+1)[32-i..].to_vec();
        Token::Tuple(vec![addr(owner),num(*amount),Token::Bytes(memo)])
    }).collect();
    Keccak256::digest(encode(&[Token::Array(orders)])).to_vec()
}

fn state(c: &Chain, count: u128, total: u128, digest: &[u8], sender: &[u8]) {
    assert_eq!(c.read(&c.book,"count()",&[]),word(count));
    assert_eq!(c.read(&c.book,"total()",&[]),word(total));
    assert_eq!(c.read(&c.book,"digest()",&[]),digest);
    assert_eq!(c.read(&c.book,"sender()",&[]),sender);
}

fn batch(c: &Chain, amounts: &[u128], abort: bool) {
    let holders: Vec<_> = (0..amounts.len()).map(|i| hexdata(&[0x80+i as u8;20])).collect();
    for (holder,amount) in holders.iter().zip(amounts) {
        c.mint(&c.token,holder,*amount);
    }
    let source = source(&holders,abort);
    if amounts.contains(&0) || abort {
        let error = if amounts.contains(&0) {
            bytes(&calldata("Error(string)",&[Token::String("empty order".into())]))
        } else {bytes(b"cancel")};
        c.revert(&source,&error);
        state(c,0,0,&word(0),&word(0));
    } else {
        let expected = digest(&holders,amounts);
        c.success(&source,&bytes(&expected));
        state(c,amounts.len() as u128,amounts.iter().sum(),&expected,&encode(&[addr(&c.vm)]));
    }
    for (holder,amount) in holders.iter().zip(amounts) {
        c.balance(&c.token,holder,*amount);
    }
}

#[test]
fn empty_batch_has_canonical_empty_array_hash() {
    scenario(|c| batch(c,&[],false));
}

#[test]
fn single_order_supports_empty_memo() {
    scenario(|c| batch(c,&[13],false));
}

#[test]
fn dynamic_orders_preserve_maker_order_amount_and_memo() {
    scenario(|c| batch(c,&[5,89,3,21,55,1],false));
}

#[test]
fn rejection_of_final_order_undoes_earlier_writes() {
    scenario(|c| batch(c,&[10,20,0],false));
}

#[test]
fn outer_revert_undoes_accepted_batch() {
    scenario(|c| batch(c,&[5,8,13],true));
}

#[test]
fn repeated_maker_is_read_at_execution_time_and_not_deduplicated() {
    scenario(|c| {
        let holders = vec![c.user.clone(),c.recipient.clone(),c.user.clone()];
        let code = c.compile(&source(&holders,false));
        c.mint(&c.token,&c.user,7);
        c.mint(&c.token,&c.recipient,9);
        let first = digest(&holders,&[7,9,7]);
        c.submit(&code,Ok(&bytes(&first)));
        state(c,3,23,&first,&encode(&[addr(&c.vm)]));
        c.mint(&c.token,&c.user,1);
        let second = digest(&holders,&[8,9,8]);
        c.submit(&code,Ok(&bytes(&second)));
        state(c,6,48,&second,&encode(&[addr(&c.vm)]));
    });
}

proptest! {
    #![proptest_config(cases())]
    #[test]
    fn generated_batches_match_independent_tuple_array_encoder(
        amounts in prop::collection::vec(1u128..1_000_000,0..8)
    ) {
        scenario(|c| batch(c,&amounts,false));
    }

    #[test]
    fn invalid_order_at_any_position_reverts_whole_batch(
        mut amounts in prop::collection::vec(1u128..1_000_000,1..8), idx in any::<usize>()
    ) {
        let i = idx%amounts.len();
        amounts[i] = 0;
        scenario(|c| batch(c,&amounts,false));
    }
}
