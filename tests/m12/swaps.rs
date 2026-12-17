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
