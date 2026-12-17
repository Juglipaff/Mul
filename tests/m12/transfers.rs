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
