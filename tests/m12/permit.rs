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
