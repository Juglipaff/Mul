mod common;
#[path = "common/chain.rs"]
mod chain;
mod transfers {
    use super::*;

    fn transfer(amount: u128) -> String {
        format!("import t from 'Asset.json';
        (bool ok,bytes ret)=call($TOKEN,0,t.transfer(address,uint256).encode($TO,{amount}));
        if(!ok){{revert ret;}}halt ret;")
    }

    fn check_transfer(c: &Chain, balance: u128, amount: u128) {
        c.mint(&c.token,&c.vm,balance);
        c.mint(&c.token,&c.user,500);
        c.mint(&c.token,&c.recipient,7);
        if amount <= balance {
            let receipt = c.success(&transfer(amount),&bytes(&word(1)));
            let logs = receipt["logs"].as_array().unwrap();
            assert_eq!(logs.len(),1);
            assert_eq!(logs[0]["address"],c.token);
            let signature = hexdata(&Keccak256::digest(b"Transfer(address,address,uint256)"));
            assert_eq!(logs[0]["topics"],serde_json::json!([
                signature,hexdata(&encode(&[addr(&c.vm)])),hexdata(&encode(&[addr(&c.recipient)]))
            ]));
            assert_eq!(logs[0]["data"],hexdata(&word(amount)));
            c.balance(&c.token,&c.vm,balance-amount);
            c.balance(&c.token,&c.recipient,7+amount);
        } else {
            let failure = calldata("ERC20InsufficientBalance(address,uint256,uint256)",
                &[addr(&c.vm),num(balance),num(amount)]);
            c.revert(&transfer(amount),&bytes(&failure));
            c.balance(&c.token,&c.vm,balance);
            c.balance(&c.token,&c.recipient,7);
        }
        c.balance(&c.token,&c.user,500);
        assert_eq!(c.read(&c.token,"totalSupply()",&[]),word(balance+507));
    }

    #[test]
    fn transfer_returns_raw_success_and_emits_vm_as_sender() {
        scenario(|c| check_transfer(c,100,37));
    }

    #[test]
    fn zero_transfer_still_calls_token() {
        scenario(|c| check_transfer(c,0,0));
    }

    #[test]
    fn user_funds_do_not_implicitly_fund_vm() {
        scenario(|c| check_transfer(c,0,1));
    }

    #[test]
    fn full_balance_is_spendable() {
        scenario(|c| check_transfer(c,99,99));
    }

    const HALF: &str = "import t from 'Asset.json';
    (bool readOk,bytes data)=call($TOKEN,0,t.balanceOf(address).encode(caller()));
    if(!readOk){revert data;}
    uint owned=t.balanceOf(address).decode(data);
    (bool ok,bytes result)=call($TOKEN,0,t.transfer(address,uint256).encode($TO,owned/2));
    if(!ok){revert result;}
    bool sent=t.transfer(address,uint256).decode(result);halt sent;";

    fn half(c: &Chain, owned: u128) {
        c.mint(&c.token,&c.user,owned);
        c.mint(&c.token,&c.vm,owned+17);
        let code = c.compile(HALF);
        for iteration in 1..=2 {
            c.submit(&code,Ok(&[1]));
            let paid = iteration*(owned/2);
            c.balance(&c.token,&c.user,owned);
            c.balance(&c.token,&c.vm,owned+17-paid);
            c.balance(&c.token,&c.recipient,paid);
        }
    }

    #[test]
    fn half_user_balance_rounds_down_and_charges_vm() {
        scenario(|c| half(c,101));
    }

    #[test]
    fn same_binary_reads_fresh_balances_after_each_transaction() {
        scenario(|c| {
            c.mint(&c.token,&c.vm,101);
            let code = c.compile(&HALF.replace("caller()","self()"));
            for remaining in [51,26,13,7] {
                c.submit(&code,Ok(&[1]));
                c.balance(&c.token,&c.vm,remaining);
                c.balance(&c.token,&c.recipient,101-remaining);
            }
        });
    }

    fn module_payment(c: &Chain, initial: u128, amount: u128, abort: bool) {
        c.mint(&c.token,&c.vm,initial);
        let exit = if abort { "revert 'cancel';" } else { "halt left;" };
        let source = format!("import pay from 'lib/payments.mul';import m from './lib/safe.mul';
        pay.Payment p=pay.Payment($TO,{amount});
        uint left=pay.pay($TOKEN,p);
        if(m.safeAdd(left,p.amount)!={initial}){{revert 'sum';}}
        if(pay.available($TOKEN,self())!=left){{revert 'stale';}}{exit}");
        if abort {
            c.revert(&source,&bytes(b"cancel"));
        } else {
            c.success(&source,&word(initial-amount));
        }
        let paid = if abort {0} else {amount};
        c.balance(&c.token,&c.vm,initial-paid);
        c.balance(&c.token,&c.recipient,paid);
    }

    #[test]
    fn multi_module_payment_links_relative_abi_and_math_imports() {
        scenario(|c| module_payment(c,55,13,false));
    }

    #[test]
    fn outer_revert_cancels_completed_library_payment() {
        scenario(|c| module_payment(c,55,13,true));
    }

    #[test]
    fn caught_subcall_failure_does_not_cancel_previous_transfer() {
        scenario(|c| {
            c.mint(&c.token,&c.vm,10);
            c.success("import p from 'lib/payments.mul';import t from 'Asset.json';
            p.pay($TOKEN,p.Payment($TO,6));
            (bool ok,bytes data)=call($TOKEN,0,t.transfer(address,uint256).encode($TO,5));
            if(ok){revert;}halt p.available($TOKEN,self());",&word(4));
            c.balance(&c.token,&c.recipient,6);
            c.balance(&c.token,&c.vm,4);
        });
    }

    #[test]
    fn late_runtime_guard_cancels_two_successful_transfers() {
        scenario(|c| {
            c.mint(&c.token,&c.vm,20);
            c.revert("import p from 'lib/payments.mul';
            p.pay($TOKEN,p.Payment($TO,6));p.pay($TOKEN,p.Payment(caller(),7));
            halt 1/callvalue();",&[]);
            c.balance(&c.token,&c.user,0);
            c.balance(&c.token,&c.recipient,0);
            c.balance(&c.token,&c.vm,20);
        });
    }

    proptest! {
        #![proptest_config(cases())]
        #[test]
        fn transfer_conserves_supply_and_obeys_sender_balance(balance in any::<u32>(), amount in any::<u32>()) {
            scenario(|c| check_transfer(c,balance.into(),amount.into()));
        }

        #[test]
        fn half_balance_matches_integer_division(owned in any::<u64>()) {
            scenario(|c| half(c,owned.into()));
        }

        #[test]
        fn module_payment_commits_or_rolls_back(amount in 1u64..1000000, extra in any::<u32>(), abort in any::<bool>()) {
            scenario(|c| module_payment(c,u128::from(amount)+u128::from(extra),amount.into(),abort));
        }
    }
}

mod swaps {
    use super::*;

    const DEADLINE: u128 = 4_000_000_000;
    const V2: &str = "swapExactTokensForTokens(uint256,uint256,address[],address,uint256)";
    const V3: &str = "exactInputSingle((address,address,uint24,address,uint256,uint256,uint256,uint160))";

    fn setup(c: &Chain, x: u128, y: u128, n: u128) {
        c.mint(&c.token,&c.router,x);
        c.mint(&c.output,&c.router,y);
        c.mint(&c.token,&c.vm,n);
    }

    fn settlement(c: &Chain, x: u128, y: u128, n: u128, out: u128, data: Option<Vec<u8>>) {
        let paid = if data.is_some() {n} else {0};
        let received = if data.is_some() {out} else {0};
        c.balance(&c.token,&c.vm,n-paid);
        c.balance(&c.token,&c.router,x+paid);
        c.balance(&c.output,&c.router,y-received);
        c.balance(&c.output,&c.recipient,received);
        c.balance(&c.output,&c.vm,0);
        c.balance(&c.token,&c.user,0);
        c.allowance(&c.vm,&c.router,0);
        c.allowance(&c.user,&c.router,0);
        let (payer,digest) = match data {
            Some(input) => (encode(&[addr(&c.vm)]),Keccak256::digest(input).to_vec()),
            None => (word(0),word(0)),
        };
        assert_eq!(c.read(&c.router,"payer()",&[]),payer);
        assert_eq!(c.read(&c.router,"lastData()",&[]),digest);
    }

    fn approve(n: u128) -> String {
        format!("import t from 'Asset.json'; import r from 'Router.json';
        (bool allowed,bytes ret)=call($TOKEN,0,t.approve(address,uint256).encode($ROUTER,{n}));
        if(!allowed){{revert ret;}} bool granted=t.approve(address,uint256).decode(ret);
        if(!granted){{revert 'approval';}}")
    }

    fn reason(text: &str) -> Vec<u8> {
        bytes(&calldata("Error(string)",&[Token::String(text.to_owned())]))
    }

    fn v2(c: &Chain, x: u128, y: u128, n: u128, strict: bool, deadline: u128) {
        setup(c,x,y,n);
        let out = n*997*y/(x*1000+n*997);
        let extra = u128::from(strict);
        let source = format!("{}
        address[] path=[$TOKEN,$OUT];
        (bool quoted,bytes quote)=call($ROUTER,0,r.getAmountsOut(uint256,address[]).encode({n},path));
        if(!quoted){{revert quote;}}
        uint[] amounts=r.getAmountsOut(uint256,address[]).decode(quote);
        if(len(amounts)!=2 || amounts[0]!={n}){{revert 'quote';}}
        bytes request=r.swapExactTokensForTokens(uint256,uint256,address[],address,uint256)
            .encode(amounts[0],amounts[1]+{extra},path,$TO,{deadline});
        (bool ok,bytes reply)=call($ROUTER,0,request);
        if(!ok){{revert reply;}}
        uint[] actual=r.swapExactTokensForTokens(uint256,uint256,address[],address,uint256).decode(reply);
        if(actual!=amounts){{revert 'mismatch';}}halt actual[1];",approve(n));
        if deadline==0 || strict || out==0 {
            let error = if deadline==0 {"expired"} else if strict {"minimum"} else {"zero"};
            c.revert(&source,&reason(error));
            settlement(c,x,y,n,out,None);
        } else {
            c.success(&source,&word(out));
            let data = calldata(V2,&[num(n),num(out),Token::Array(vec![addr(&c.token),addr(&c.output)]),
                addr(&c.recipient),num(deadline)]);
            settlement(c,x,y,n,out,Some(data));
        }
    }

    #[test]
    fn v2_decoded_quote_becomes_minimum_output() {
        scenario(|c| v2(c,100000,200000,1000,false,DEADLINE));
    }

    #[test]
    fn v2_minimum_one_unit_above_quote_rolls_back_approval() {
        scenario(|c| v2(c,100000,200000,1000,true,DEADLINE));
    }

    #[test]
    fn v2_expired_swap_reverts_after_quote() {
        scenario(|c| v2(c,100000,200000,1000,false,0));
    }

    #[test]
    fn v2_dust_quote_cannot_spend_input() {
        scenario(|c| v2(c,100000,1,1,false,DEADLINE));
    }

    fn v3(c: &Chain, n: u128, fee: u128, minimum: u128, limit: Uint, deadline: u128, error: Option<&str>) {
        let liquidity = 2*n;
        setup(c,0,liquidity,n);
        let source = format!("{}
        struct Params {{address tokenIn;address tokenOut;uint fee;address recipient;uint deadline;
            uint amountIn;uint amountOutMinimum;uint sqrtPriceLimitX96;}}
        Params p=Params($TOKEN,$OUT,{fee},$TO,{deadline},{n},{minimum},{limit});
        bytes data=r.exactInputSingle((address,address,uint24,address,uint256,uint256,uint256,uint160)).encode(p);
        (bool ok,bytes reply)=call($ROUTER,0,data);if(!ok){{revert reply;}}
        uint result=r.exactInputSingle((address,address,uint24,address,uint256,uint256,uint256,uint160)).decode(reply);
        halt result;",approve(n));
        if let Some(message) = error {
            let payload = if message.is_empty() {vec![]} else {reason(message)};
            c.revert(&source,&payload);
            settlement(c,0,liquidity,n,0,None);
        } else {
            let out = n*(1_000_000-fee)/1_000_000;
            c.success(&source,&word(out));
            let data = calldata(V3,&[Token::Tuple(vec![addr(&c.token),addr(&c.output),num(fee),
                addr(&c.recipient),num(deadline),num(n),num(minimum),Token::Uint(limit)])]);
            settlement(c,0,liquidity,n,out,Some(data));
        }
    }

    #[test]
    fn v3_tuple_matches_original_swap_router_signature() {
        scenario(|c| v3(c,10000,3000,9970,Uint::zero(),DEADLINE,None));
    }

    #[test]
    fn v3_minimum_rejects_unacceptable_execution() {
        scenario(|c| v3(c,10000,3000,9971,Uint::zero(),DEADLINE,Some("minimum")));
    }

    #[test]
    fn v3_fee_tier_reaches_router_when_in_range() {
        scenario(|c| v3(c,10000,42,0,Uint::zero(),DEADLINE,Some("tier")));
    }

    #[test]
    fn v3_fee_outside_uint24_reverts_before_router_call() {
        scenario(|c| v3(c,10000,1<<24,0,Uint::zero(),DEADLINE,Some("")));
    }

    #[test]
    fn v3_limit_outside_uint160_reverts_before_router_call() {
        scenario(|c| v3(c,10000,500,0,Uint::one()<<160,DEADLINE,Some("")));
    }

    #[test]
    fn v3_limit_at_uint160_max_reaches_router() {
        scenario(|c| v3(c,10000,500,0,(Uint::one()<<160)-Uint::one(),DEADLINE,Some("limit")));
    }

    #[test]
    fn v3_expiry_rolls_back_approval() {
        scenario(|c| v3(c,10000,500,0,Uint::zero(),0,Some("expired")));
    }

    proptest! {
        #![proptest_config(cases())]
        #[test]
        fn v2_quotes_match_constant_product_and_preserve_reserves(
            x in 1000u128..1_000_000, y in 1000u128..1_000_000, n in 1u128..100000, strict in any::<bool>()
        ) {
            scenario(|c| v2(c,x,y,n,strict,DEADLINE));
        }

        #[test]
        fn v3_fee_and_slippage_boundaries(
            n in 10u128..1_000_000, fee in prop::sample::select(vec![500u128,3000,10000]), strict in any::<bool>()
        ) {
            let minimum = n*(1_000_000-fee)/1_000_000+u128::from(strict);
            scenario(|c| v3(c,n,fee,minimum,Uint::zero(),DEADLINE,strict.then_some("minimum")));
        }
    }
}

mod permit {
    use super::*;
    use serde_json::json;

    const DEADLINE: u128 = 4_000_000_000;
    const TYPE: &str = "Permit(address owner,address spender,uint256 value,uint256 nonce,uint256 deadline)";

    fn hash(data: &[u8]) -> Vec<u8> {
        Keccak256::digest(data).to_vec()
    }

    fn domain(c: &Chain) -> Vec<u8> {
        hash(&encode(&[
            Token::FixedBytes(hash(b"EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)")),
            Token::FixedBytes(hash(b"Mul Asset")),Token::FixedBytes(hash(b"1")),num(31337),addr(&c.token)
        ]))
    }

    fn digest(c: &Chain, amount: u128, nonce: u128, deadline: u128) -> Vec<u8> {
        let separator = domain(c);
        assert_eq!(c.read(&c.token,"DOMAIN_SEPARATOR()",&[]),separator);
        let message = hash(&encode(&[Token::FixedBytes(hash(TYPE.as_bytes())),addr(&c.user),
            addr(&c.vm),num(amount),num(nonce),num(deadline)]));
        hash(&[vec![0x19,0x01],separator,message].concat())
    }

    fn signed(c: &Chain, amount: u128, nonce: u128, deadline: u128, token: &str) -> Vec<u8> {
        c.sign(json!({
            "types":{
                "EIP712Domain":[{"name":"name","type":"string"},{"name":"version","type":"string"},
                    {"name":"chainId","type":"uint256"},{"name":"verifyingContract","type":"address"}],
                "Permit":[{"name":"owner","type":"address"},{"name":"spender","type":"address"},
                    {"name":"value","type":"uint256"},{"name":"nonce","type":"uint256"},{"name":"deadline","type":"uint256"}]
            },
            "primaryType":"Permit",
            "domain":{"name":"Mul Asset","version":"1","chainId":31337,"verifyingContract":token},
            "message":{"owner":c.user,"spender":c.vm,"value":amount.to_string(),
                "nonce":nonce.to_string(),"deadline":deadline.to_string()}
        }))
    }

    fn program(amount: u128, deadline: u128, signature: &[u8], after: &str) -> String {
        assert_eq!(signature.len(),65);
        let v = match signature[64] { n @ 0..=1 => n+27, n @ 27..=28 => n, n => panic!("unexpected v {n}") };
        let r = hexdata(&signature[..32]);
        let s = hexdata(&signature[32..64]);
        format!("import t from 'Asset.json';
        struct Permit {{address owner;address spender;uint value;uint nonce;uint deadline;}}
        (bool d,bytes ds)=call($TOKEN,0,t.DOMAIN_SEPARATOR().encode());
        (bool n,bytes ns)=call($TOKEN,0,t.nonces(address).encode(caller()));
        if(!d || !n){{revert 'read';}}
        bytes domain=t.DOMAIN_SEPARATOR().decode(ds);
        uint nonce=t.nonces(address).decode(ns);
        Permit p=Permit(caller(),self(),{amount},nonce,{deadline});
        bytes body=keccak((bytes32,address,address,uint256,uint256,uint256).encode(
            keccak('{TYPE}'),p.owner,p.spender,p.value,p.nonce,p.deadline));
        bytes digest=keccak(concat(0x1901,concat(domain,body)));
        bytes request=t.permit(address,address,uint256,uint256,uint8,bytes32,bytes32)
            .encode(p.owner,p.spender,p.value,p.deadline,{v},{r},{s});
        (bool ok,bytes reply)=call($TOKEN,0,request);
        if(!ok){{revert 'permit';}}if(len(reply)!=0){{revert 'unexpected';}}
        {after} halt digest;")
    }

    fn state(c: &Chain, nonce: u128, allowance: u128) {
        assert_eq!(c.read(&c.token,"nonces(address)",&[addr(&c.user)]),word(nonce));
        c.allowance(&c.user,&c.vm,allowance);
        c.allowance(&c.user,&c.recipient,0);
    }

    #[test]
    fn typed_digest_matches_domain_and_signature_cannot_be_replayed() {
        scenario(|c| {
            let sig = signed(c,97,0,DEADLINE,&c.token);
            let code = c.compile(&program(97,DEADLINE,&sig,""));
            c.submit(&code,Ok(&bytes(&digest(c,97,0,DEADLINE))));
            state(c,1,97);
            c.submit(&code,Err(&bytes(b"permit")));
            state(c,1,97);
            let next = signed(c,11,1,DEADLINE,&c.token);
            c.success(&program(11,DEADLINE,&next,""),&bytes(&digest(c,11,1,DEADLINE)));
            state(c,2,11);
        });
    }

    #[test]
    fn signature_cannot_cross_verifying_contracts() {
        scenario(|c| {
            let sig = signed(c,7,0,DEADLINE,&c.output);
            c.revert(&program(7,DEADLINE,&sig,""),&bytes(b"permit"));
            state(c,0,0);
        });
    }

    #[test]
    fn changed_amount_invalidates_signature() {
        scenario(|c| {
            let sig = signed(c,7,0,DEADLINE,&c.token);
            c.revert(&program(8,DEADLINE,&sig,""),&bytes(b"permit"));
            state(c,0,0);
        });
    }

    #[test]
    fn expired_permit_does_not_consume_nonce() {
        scenario(|c| {
            let sig = signed(c,7,0,1,&c.token);
            c.revert(&program(7,1,&sig,""),&bytes(b"permit"));
            state(c,0,0);
        });
    }

    fn spend(c: &Chain, amount: u128, payment: u128) {
        c.mint(&c.token,&c.user,amount+1);
        let sig = signed(c,amount,0,DEADLINE,&c.token);
        let after = format!("(bool paid,bytes result)=call($TOKEN,0,
        t.transferFrom(address,address,uint256).encode(caller(),$TO,{payment}));
        if(!paid){{revert 'payment';}}bool sent=t.transferFrom(address,address,uint256).decode(result);
        if(!sent){{revert 'false';}}");
        let source = program(amount,DEADLINE,&sig,&after);
        if payment>amount {
            c.revert(&source,&bytes(b"payment"));
            state(c,0,0);
            c.balance(&c.token,&c.user,amount+1);
            c.balance(&c.token,&c.recipient,0);
        } else {
            c.success(&source,&bytes(&digest(c,amount,0,DEADLINE)));
            state(c,1,amount-payment);
            c.balance(&c.token,&c.user,amount+1-payment);
            c.balance(&c.token,&c.recipient,payment);
        }
        c.balance(&c.token,&c.vm,0);
    }

    #[test]
    fn permit_and_transfer_from_share_one_transaction() {
        scenario(|c| spend(c,100,67));
    }

    #[test]
    fn failed_transfer_from_rolls_back_nonce_and_approval() {
        scenario(|c| spend(c,100,101));
    }

    proptest! {
        #![proptest_config(cases())]
        #[test]
        fn signed_allowance_is_consumed_only_by_successful_payments(
            amount in 1u128..1_000_000, partial in any::<u32>(), excess in any::<bool>()
        ) {
            let payment = if excess {amount+1} else {u128::from(partial)%(amount+1)};
            scenario(|c| spend(c,amount,payment));
        }
    }
}

mod orders {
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
}

mod math {
    use super::*;

    #[derive(Clone,Copy,Debug)]
    enum Op { Add, Sub, Mul }

    fn arithmetic(c: &Chain, op: Op, x: Uint, y: Uint) {
        let (name,reason,(result,overflow)) = match op {
            Op::Add => ("safeAdd","add",x.overflowing_add(y)),
            Op::Sub => ("safeSub","sub",x.overflowing_sub(y)),
            Op::Mul => ("safeMul","mul",x.overflowing_mul(y)),
        };
        let source = format!("import math from 'lib/safe.mul';halt math.{name}({x},{y});");
        if overflow {
            c.revert(&source,&bytes(reason.as_bytes()));
        } else {
            c.success(&source,&encode(&[Token::Uint(result)]));
        }
    }

    #[test]
    fn checked_add_accepts_max_and_rejects_next_value() {
        scenario(|c| {
            arithmetic(c,Op::Add,Uint::MAX-Uint::one(),Uint::one());
            arithmetic(c,Op::Add,Uint::MAX,Uint::one());
        });
    }

    #[test]
    fn checked_sub_accepts_equality_and_rejects_underflow() {
        scenario(|c| {
            arithmetic(c,Op::Sub,Uint::MAX,Uint::MAX);
            arithmetic(c,Op::Sub,Uint::zero(),Uint::one());
        });
    }

    #[test]
    fn checked_mul_handles_zero_high_bit_and_wrap_to_zero() {
        scenario(|c| {
            arithmetic(c,Op::Mul,Uint::zero(),Uint::MAX);
            arithmetic(c,Op::Mul,Uint::MAX,Uint::zero());
            arithmetic(c,Op::Mul,Uint::one()<<255,Uint::one());
            arithmetic(c,Op::Mul,Uint::one()<<128,Uint::one()<<128);
        });
    }

    #[test]
    fn arithmetic_failure_reverts_preceding_module_side_effect() {
        scenario(|c| {
            c.mint(&c.token,&c.vm,8);
            let source = format!("import p from 'lib/payments.mul';import m from 'lib/safe.mul';
            uint left=p.pay($TOKEN,p.Payment($TO,3));halt m.safeAdd(left,{});",Uint::MAX);
            c.revert(&source,&bytes(b"add"));
            c.balance(&c.token,&c.vm,8);
            c.balance(&c.token,&c.recipient,0);
        });
    }

    fn operand() -> impl Strategy<Value=Uint> {
        prop_oneof![
            any::<[u8;32]>().prop_map(|n| Uint::from_big_endian(&n)),
            any::<u128>().prop_map(Uint::from),
            prop::sample::select(vec![Uint::zero(),Uint::one(),Uint::MAX,Uint::one()<<255]),
        ]
    }

    proptest! {
        #![proptest_config(cases())]
        #[test]
        fn generated_additions_match_checked_uint256(a in operand(), b in operand()) {
            scenario(|c| arithmetic(c,Op::Add,a,b));
        }
        #[test]
        fn generated_subtractions_match_checked_uint256(a in operand(), b in operand()) {
            scenario(|c| arithmetic(c,Op::Sub,a,b));
        }
        #[test]
        fn generated_products_match_checked_uint256(a in operand(), b in operand()) {
            scenario(|c| arithmetic(c,Op::Mul,a,b));
        }
    }
}


use chain::*;
use ethabi::{Token, Uint, encode};
use proptest::prelude::*;
use sha3::{Digest, Keccak256};

fn cases() -> ProptestConfig {
    ProptestConfig { cases: 12, max_shrink_iters: 24, failure_persistence: None, ..Default::default() }
}

#[test]
fn caller_origin_and_execution_address_are_distinct_roles() {
    scenario(|c| {
        let expected = encode(&[addr(&c.vm), addr(&c.user), addr(&c.user), num(31337)]);
        c.success("halt (address,address,address,uint256).encode(self(),caller(),origin(),chainid());",
            &bytes(&expected));
    });
}

#[test]
fn empty_program_returns_no_payload() {
    scenario(|c| { c.success("halt;", &[]); });
}

#[test]
fn fibonacci_gate_on_deployed_interpreter() {
    scenario(|c| {
        let code = c.compile("uint a=0;uint b=1;uint i=0;while{if(i==callvalue()){break;}
            uint next=a+b;a=b;b=next;i=i+1;}halt a;");
        let (mut a,mut b) = (0,1);
        for n in 0..=30 {
            assert_eq!(c.simulate(&code,n), Ok(word(a)), "fib({n})");
            (a,b) = (b,a+b);
        }
    });
}
