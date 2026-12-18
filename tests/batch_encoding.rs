#[path = "common/runtime.rs"]
mod runtime;
#[path = "common/analysis.rs"]
mod support;

use ethabi::{Token, encode};
use runtime::{execute, Outcome, Outcome::{Returned, Reverted}};
use support::{checked, literal, word};
use sha3::{Digest, Keccak256};

const ORDER: &str = "struct Order {address maker;uint amount;bytes memo;}";
const BOOK: &str = r#"[{"type":"function","name":"submitBatch","stateMutability":"nonpayable",
"inputs":[{"name":"orders","type":"tuple[]","components":[{"name":"maker","type":"address"},
{"name":"amount","type":"uint256"},{"name":"memo","type":"bytes"}]}],
"outputs":[{"name":"","type":"bytes32"}]}]"#;
const SUBMIT: &str = "submitBatch((address,uint256,bytes)[])";
const BUILD: &str = "Order[] orders=Order[]();uint i=0;while{if(i==callvalue()){break;}
    push(orders,Order(self(),i+1,0x));i=i+1;}";

#[derive(Clone,Debug)]
struct Order([u8;20],u128,Vec<u8>);

fn frame(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(),data.to_vec()].concat()
}

fn wire(rows: &[Order]) -> Vec<u8> {
    encode(&[Token::Array(rows.iter().map(|Order(maker,amount,memo)| Token::Tuple(vec![
        Token::Address(ethabi::Address::from_slice(maker)),Token::Uint((*amount).into()),
        Token::Bytes(memo.clone())
    ])).collect())])
}

fn calldata(rows: &[Order]) -> Vec<u8> {
    [Keccak256::digest(SUBMIT.as_bytes())[..4].to_vec(),wire(rows)].concat()
}

fn payload(data: &[u8]) -> String {
    if data.len()==20 { format!("slice({}00,0,20)",literal(data)) } else { literal(data) }
}

fn pushes(rows: &[Order]) -> String {
    let mut src=String::from("Order[] orders=Order[]();");
    for Order(maker,amount,memo) in rows {
        src.push_str(&format!("push(orders,Order({},{amount},{}));",literal(maker),payload(memo)));
    }
    src
}

fn compile(body: &str) -> Vec<u8> {
    let src=format!("import b from 'Book.json';{ORDER}{body}");
    mulc::codegen::generate_typed(&checked(&src,&[("Book.json",BOOK)])).expect("compile batch")
}

fn expect(body: &str, n: u128, outcome: Outcome) {
    assert_eq!(execute(&compile(body),n),outcome,"value={n}: {body}");
}

fn encoded(rows: &[Order]) -> Outcome {
    Returned(frame(&wire(rows)))
}

fn series(maker: [u8;20], n: usize) -> Vec<Order> {
    (1..=n).map(|i|Order(maker,i as u128,vec![])).collect()
}

fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i|(i*73+11) as u8).collect()
}

mod batches {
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
}

mod properties {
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
}

mod performance {
    use super::*;
    use revm::primitives::{Address,hex};
    use proptest::prelude::*;
    use serde_json::{Value,json};
    use std::{collections::BTreeMap,sync::OnceLock};

    mod engine {
        include!("../benches/performance/engine.rs");

        pub(super) fn trace(effects: &Effects, sender: Address, calls: &[(Address,Vec<u8>)]) {
            let expected=calls.iter().map(|(to,data)|(sender,*to,U256::ZERO,data.clone())).collect::<Vec<_>>();
            assert_eq!(effects.calls,expected,"ordered targets, value and exact calldata");
        }
    }

    mod hand {
        include!("../benches/performance/hand.rs");
    }

    mod workloads {
        include!("../benches/performance/workloads.rs");
    }

    use engine::Env;
    use workloads::Case;

    const FUNDS: u128 = 100_001;
    const RESERVE_IN: u128 = 1_000_000;
    const RESERVE_OUT: u128 = 2_000_000;

    fn num(n: u128) -> Token {
        Token::Uint(n.into())
    }

    fn address(a: Address) -> Token {
        Token::Address(ethabi::Address::from_slice(a.as_slice()))
    }

    fn selector(signature: &str) -> Vec<u8> {
        Keccak256::digest(signature.as_bytes())[..4].to_vec()
    }

    fn abi(signature: &str, args: &[Token]) -> Vec<u8> {
        [selector(signature),encode(args)].concat()
    }

    struct Fixture {
        env: Env,
        imports: BTreeMap<String,String>,
        cases: BTreeMap<String,Case>,
    }

    fn fixture() -> &'static Fixture {
        static FIXTURE: OnceLock<Fixture> = OnceLock::new();
        FIXTURE.get_or_init(|| {
            let (env, imports) = Env::fixture();
            let cases=workloads::all(&env).into_iter().map(|c|(c.name.clone(),c)).collect();
            Fixture {env,imports,cases}
        })
    }

    fn linked(src: &str) -> Vec<u8> {
        let files=fixture().imports.iter().map(|(k,v)|(k.as_str(),v.as_str())).collect::<Vec<_>>();
        mulc::codegen::generate_typed(&checked(src,&files)).expect("emit workload")
    }

    fn reference(name: &str) -> Value {
        let f=fixture();
        let case=&f.cases[name];
        let (_,native)=f.env.measure(case,"Solidity",None);
        let (_,manual)=f.env.measure(case,"handwritten",Some(&case.hand));
        let (cost,actual)=f.env.measure(case,"Mul",Some(&linked(&case.source)));
        assert_eq!(actual,native,"{name}: Solidity effects");
        assert_eq!(actual,manual,"{name}: handwritten effects");
        cost
    }

    type Calls=Vec<(Address,Vec<u8>)>;

    fn measure(code: &[u8], name: &str, n: usize, expected: Vec<u8>, revert: bool, calls: Calls) -> Value {
        let e=&fixture().env;
        let case=Case {name:format!("{name}/{n}"),source:String::new(),value:n as u128,expected,
            calls:calls.len(),revert,hand:vec![],native:vec![]};
        let (cost,effects)=e.measure(&case,"Mul",Some(code));
        engine::trace(&effects,e.executor,&calls);
        cost
    }

    fn program(body: &str) -> Vec<u8> {
        let e=&fixture().env;
        linked(&format!("import t from 'Asset.json';import b from 'Book.json';{ORDER}
        address token={:#x};address book={:#x};{body}",e.asset,e.book))
    }

    fn reads(n: usize) -> Calls {
        let e=&fixture().env;
        vec![(e.asset,abi("balanceOf(address)",&[address(e.executor)]));n]
    }

    fn digest(rows: &[Order]) -> Vec<u8> {
        Keccak256::digest(wire(rows)).to_vec()
    }

    const SEND: &str = "(bool done,bytes raw)=call(book,0,b.submitBatch(Order[]).encode(orders));
    if(!done){revert raw;}";
    const READ: &str = "(bool ok,bytes ret)=call(token,0,t.balanceOf(address).encode(self()));
    if(!ok){revert;}uint owned=t.balanceOf(address).decode(ret);";

    fn live(memo: &str) -> String {
        format!("Order[] orders=Order[]();uint i=0;while{{if(i==callvalue()){{break;}}
        {READ}push(orders,Order(self(),owned,{memo}));i=i+1;}}")
    }

    fn submit(n: usize, memo: &[u8], code: &[u8]) -> Value {
        let e=&fixture().env;
        let rows=vec![Order(e.executor.into_array(),FUNDS,memo.to_vec());n];
        let mut calls=reads(n);
        calls.push((e.book,calldata(&rows)));
        measure(code,"live batch",n,digest(&rows),false,calls)
    }

    fn metric(cost: &Value, key: &str) -> u64 {
        cost[key].as_u64().expect("benchmark metric")
    }

    fn ceiling(name: &str, cost: &Value, key: &str, limit: u64) {
        let actual=metric(cost,key);
        assert!(actual<=limit,"{name}: {key} {actual} exceeds {limit}");
    }

    fn slope(name: &str, samples: &[(usize,Value)], key: &str, per_order: u64, slack: u64) {
        for pair in samples.windows(2) {
            let [(lo,prev),(hi,next)]=pair else { unreachable!() };
            let growth=metric(next,key) as i128-metric(prev,key) as i128;
            let limit=per_order*(hi-lo) as u64+slack;
            assert!(growth<=limit as i128,"{name} {lo} -> {hi}: {key} grew by {growth}, limit {limit}");
        }
    }

    fn samples(counts: &[usize], mut run: impl FnMut(usize)->Value) -> Vec<(usize,Value)> {
        counts.iter().map(|&n|(n,run(n))).collect()
    }

    fn live_samples() -> &'static [(usize,Value)] {
        static TABLE: OnceLock<Vec<(usize,Value)>>=OnceLock::new();
        TABLE.get_or_init(|| {
            let code=program(&format!("{}{SEND}halt uint(raw);",live("0x")));
            samples(&[1,2,4,8,16,32],|n|submit(n,&[],&code))
        })
    }

    #[test]
    fn benchmark_eight_orders_under_half_million() {
        ceiling("batch/8",&reference("batch/8"),"tx_gas",500_000);
    }

    #[test]
    fn benchmark_smaller_batches_preserve_reference_effects_and_budgets() {
        for (n,limit) in [(1,330_000),(2,355_000),(4,405_000)] {
            let name=format!("batch/{n}");
            ceiling(&name,&reference(&name),"tx_gas",limit);
        }
    }

    #[test]
    fn benchmark_existing_targets() {
        for (name,limit) in [("reads/16",500_000),("transfer",90_000),("swap_v2",600_000),
            ("swap_v3",300_000),("recursive/32",1_000_000),("grow/32",600_000),
            ("array_update/32",700_000),("append_words/32",600_000)] {
            ceiling(name,&reference(name),"tx_gas",limit);
        }
    }

    #[test]
    fn isolated_balance_read_growth() {
        let code=program(&format!("uint i=0;uint total=0;while{{if(i==callvalue()){{break;}}
        {READ}total=total+owned;i=i+1;}}halt total;"));
        let costs=samples(&[1,2,4,8,16],|n|measure(&code,"reads",n,word(n as u128*FUNDS),false,reads(n)));
        slope("reads",&costs,"execution_gas",29_000,1_000);
        slope("reads",&costs,"peak_frame_bytes",0,64);
    }

    fn construction() -> &'static [(usize,Value)] {
        static TABLE: OnceLock<Vec<(usize,Value)>>=OnceLock::new();
        TABLE.get_or_init(|| {
            let code=program(&format!("{BUILD}if(len(orders)==0){{halt 0;}}halt orders[len(orders)-1].amount;"));
            samples(&[0,1,2,4,8,16,32],|n|measure(&code,"build",n,word(n as u128),false,vec![]))
        })
    }

    #[test]
    fn isolated_record_construction_cost() {
        slope("construction",&construction()[1..],"execution_gas",20_000,2_000);
    }

    #[test]
    fn construction_storage_scales_with_live_records() {
        slope("construction",construction(),"peak_frame_bytes",224,128);
    }

    fn encoding_case(n: usize, memo: &[u8]) -> (String,Vec<u8>,Vec<u8>) {
        let rows=(1..=n).map(|i|Order(runtime::VM,i as u128,memo.to_vec())).collect::<Vec<_>>();
        let init=pushes(&rows);
        let encoded=program(&format!("{init}halt b.submitBatch(Order[]).encode(orders);"));
        (init,encoded,calldata(&rows))
    }

    #[test]
    fn incremental_encoding_and_return_cost() {
        for n in [1,2,4,8,16] {
            let (init,encoded,raw)=encoding_case(n,&[]);
            let control=program(&format!("{init}halt orders[callvalue()-1].amount;"));
            let base=measure(&control,"prepared records",n,word(n as u128),false,vec![]);
            let full=measure(&encoded,"encode prepared records",n,frame(&raw),false,vec![]);
            let gas=metric(&full,"execution_gas").saturating_sub(metric(&base,"execution_gas"));
            let limit=65_000+15_000*n as u64;
            assert!(gas<=limit,"{n} prepared records: encoding and return added {gas} gas, limit {limit}");
        }
    }

    #[test]
    fn incremental_encoding_workspace() {
        const SCRATCH_LIMIT: u64=1024;
        for width in [0,1,32,33,129] {
            let (_,encoded,raw)=encoding_case(8,&pattern(width));
            let control=program(&format!("halt {};",literal(&raw)));
            let expected=frame(&raw);
            let base=measure(&control,"pre-encoded batch",8,expected.clone(),false,vec![]);
            let full=measure(&encoded,"encode prepared records",8,expected,false,vec![]);
            let baseline=metric(&base,"peak_frame_bytes");
            let peak=metric(&full,"peak_frame_bytes");
            assert!(peak<=baseline+SCRATCH_LIMIT,
                "memo width {width}: peak {peak} B, literal baseline {baseline} B, extra allowance {SCRATCH_LIMIT} B");
        }
    }

    #[test]
    fn full_batch_marginal_execution() {
        slope("batch",live_samples(),"execution_gas",37_500,1_000);
    }

    #[test]
    fn full_batch_interpreter_steps() {
        slope("batch",live_samples(),"steps",11_500,300);
    }

    #[test]
    fn full_batch_workspace() {
        slope("batch",live_samples(),"peak_frame_bytes",320,128);
    }

    #[test]
    fn runtime_count_does_not_expand_calldata() {
        slope("batch",live_samples(),"calldata_bytes",0,0);
        slope("batch",live_samples(),"calldata_gas",0,0);
    }

    #[test]
    fn empty_batch_still_calls_book() {
        let code=program(&format!("{}{SEND}halt uint(raw);",live("0x")));
        submit(0,&[],&code);
    }

    #[test]
    fn nonempty_memos_charge_for_padded_payload() {
        for width in [1,20,31,32,33,64,65,257] {
            let memo=pattern(width);
            let code=program(&format!("{}{SEND}halt uint(raw);",live(&payload(&memo))));
            let costs=samples(&[1,4,8],|n|submit(n,&memo,&code));
            let padded=width.div_ceil(32) as u64*32;
            slope("memo batch",&costs,"peak_frame_bytes",384+padded*2,256);
            slope("memo batch",&costs,"execution_gas",48_000+padded*20,2_000);
        }
    }

    mod settlement {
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
    }


    mod budget_checks {
        use proptest::prelude::*;
        use serde_json::json;

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(32))]

            #[test]
            fn per_workload_caps_use_the_requested_metric(
                gas in any::<u64>(), peak in any::<u64>(), cap in any::<u64>()
            ) {
                let m = json!({"execution_gas":gas,"peak_frame_bytes":peak});
                for (key, actual) in [("execution_gas",gas),("peak_frame_bytes",peak)] {
                    let result = std::panic::catch_unwind(|| super::ceiling("sample", &m, key, cap));
                    prop_assert_eq!(result.is_err(), actual > cap);
                    if let Err(err) = result {
                        let message = err.downcast_ref::<String>().unwrap();
                        prop_assert!(message.contains("sample") && message.contains(key));
                    }
                }
            }
        }

        #[test]
        fn missing_metric_does_not_satisfy_a_ceiling() {
            assert!(std::panic::catch_unwind(|| super::ceiling("sample",&json!({}),"steps",99)).is_err());
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(32))]

            #[test]
            fn marginal_budget_scales_with_count_gap_and_adds_slack_once(
                start in 0usize..50, gap in 1usize..30, rate in 1u64..1000, slack in 1u64..1000
            ) {
                let allowed = rate * gap as u64 + slack;
                for change in [0,allowed,allowed+1] {
                    let rows = [(start, json!({"steps":100})),(start+gap,json!({"steps":100+change}))];
                    let result = std::panic::catch_unwind(|| super::slope("sample",&rows,"steps",rate,slack));
                    prop_assert_eq!(result.is_ok(), change <= allowed);
                }
                let cheaper = [(start,json!({"steps":40})),(start+gap,json!({"steps":1}))];
                super::slope("sample",&cheaper,"steps",rate,slack);
            }
        }
    }
}

