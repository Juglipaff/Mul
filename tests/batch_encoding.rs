#[allow(dead_code)]
#[path = "common/performance.rs"]
mod perf;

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

mod indexed_batches {
    use super::*;
    use proptest::prelude::*;

    fn source(shift: u8, exit: &str) -> String {
        format!("struct Item {{uint id;bytes memo;}}
            bytes pool={};uint[] starts=[0,0,31,63];uint[] widths=[0,31,32,33];
            uint n=(callvalue()>>{shift})&255;uint salt=callvalue()>>32;
            Item[] rows=Item[]();uint i=0;
            while{{if(i==n){{break;}}uint k=(i+salt)%len(widths);
                push(rows,Item(salt+i,slice(pool,starts[k],widths[k])));i=i+1;}}
            {exit}", literal(&pattern(96)))
    }

    const RETURN: &str = "halt (Item[]).encode(rows);";
    const DIGEST: &str = "halt uint(keccak((Item[]).encode(rows)));";

    #[test]
    fn empty_batches_skip_only_lookup_and_slice_work_inside_the_loop() {
        for exit in [RETURN, DIGEST] {
            let invalid = source(0, exit).replace("[0,0,31,63]", "[97,0,31,63]");
            let empty = encode(&[Token::Array(vec![])]);
            let expected = if exit == RETURN { frame(&empty) } else { Keccak256::digest(&empty).to_vec() };
            expect(&invalid, 0, Returned(expected));
            expect(&invalid, 1, Reverted(vec![]));
            let checked = source(0, exit).replace("callvalue()>>32", "17/callvalue()");
            expect(&checked, 0, Reverted(vec![]));
        }
    }

    #[test]
    fn empty_batches_retain_the_exit_kind_and_any_existing_rows() {
        let reject = source(8, "revert (Item[]).encode(rows);");
        expect(&reject, 255, Reverted(frame(&encode(&[Token::Array(vec![])]))));
        let seeded = source(0, RETURN).replace("rows=Item[]()", "rows=[Item(91,0x61)]");
        let first = Token::Tuple(vec![Token::Uint(91.into()), Token::Bytes(vec![0x61])]);
        expect(&seeded, 0, Returned(frame(&encode(&[Token::Array(vec![first])]))));
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 24, failure_persistence: None, ..Default::default() })]

        #[test]
        fn count_byte_alone_selects_empty_or_rotated_rows(
            lane in 0u8..4, n in prop_oneof![Just(0u8), 1u8..10],
            salt in any::<u64>(), noise in any::<u32>()
        ) {
            let shift = lane*8;
            let value = (salt as u128)<<32 | (noise as u128 & !(255u128<<shift)) | (n as u128)<<shift;
            let bank = pattern(96);
            let rows = (0..n).map(|i| {
                let id = u128::from(salt) + u128::from(i);
                let (start, end) = [(0,0),(0,31),(31,63),(63,96)][(id%4) as usize];
                Token::Tuple(vec![Token::Uint(id.into()), Token::Bytes(bank[start..end].to_vec())])
            }).collect();
            let wire = encode(&[Token::Array(rows)]);
            expect(&source(shift, RETURN), value, Returned(frame(&wire)));
            expect(&source(shift, DIGEST), value, Returned(Keccak256::digest(&wire).to_vec()));
        }
    }
}

mod packed_consumers {
    use super::*;
    use proptest::prelude::*;

    const PLAIN: &str = "(Order[]).encode(orders)";
    const SELECTED: &str = "b.submitBatch(Order[]).encode(orders)";

    fn edited_batch(n: usize, index: usize, width: usize, selected: bool, reject: bool) {
        let pool = pattern(97);
        let encoding = if selected { SELECTED } else { PLAIN };
        let exit = if reject { "revert" } else { "halt" };
        let make = format!("bytes pool={};uint n=callvalue()&255;uint slot=callvalue()>>8;
            Order[] orders=Order[]();uint i=0;while{{if(i==n){{break;}}
            push(orders,Order(self(),i,slice(pool,i,{width})));i=i+1;}}", payload(&pool));
        let src = format!("{make}bytes old={encoding};orders[slot].amount=slot+100;
            {exit} concat(old,{encoding});");
        let value = (index as u128) << 8 | n as u128;
        if index >= n {
            expect(&src, value, Reverted(vec![]));
            return;
        }
        let mut rows: Vec<Order> = (0..n).map(|i| {
            Order(runtime::VM, i as u128, pool[i..i+width].to_vec())
        }).collect();
        let encode = |orders: &[Order]| if selected { calldata(orders) } else { wire(orders) };
        let before = encode(&rows);
        rows[index].1 = index as u128 + 100;
        let expected = frame(&[before.clone(), encode(&rows)].concat());
        let measure = |source: &str, expected| {
            let (outcome, gas) = runtime::execute_measured(&compile(source), value, 20_000_000);
            assert_eq!(outcome, expected, "{source}");
            gas
        };
        let single = measure(&format!("{make}halt {encoding};"), Returned(frame(&before)));
        let both = measure(&src, if reject { Reverted(expected) } else { Returned(expected) });
        assert!(both <= 2 * single + 200_000, "{src} {single} -> {both}");
    }

    #[test]
    fn edited_scalar_snapshots_preserve_offsets_and_share_packing_work() {
        for (n, index, width) in [(0,0,0), (1,0,32), (8,0,0), (8,3,31), (8,7,33), (8,8,32)] {
            for selected in [true, false] {
                edited_batch(n, index, width, selected, !selected);
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(12))]

        #[test]
        fn arbitrary_scalar_replacements_leave_original_payload_unchanged(
            n in 0usize..10, index in 0usize..10, width in 0usize..66,
            selected in any::<bool>(), reject in any::<bool>(),
        ) {
            edited_batch(n, index, width, selected, reject);
        }
    }

    #[test]
    fn narrow_replacement_is_checked_before_joining_snapshots() {
        let src = "struct Item {bytes left;uint value;bytes right;}
            bytes pool='abcdefgh';uint n=callvalue()&255;Item[] xs=Item[]();uint i=0;
            while{if(i==n){break;}i=i+1;push(xs,Item(slice(pool,0,i),i&255,slice(pool,i,1)));}
            bytes snap=((bytes,uint8,bytes)[]).encode(xs);
            xs[0].value=256;halt concat(snap,((bytes,uint8,bytes)[]).encode(xs));";
        expect(src, 2, Reverted(vec![]));
    }

    fn producer(data: &[u8], modulus: usize, skip: bool) -> String {
        let append = "push(orders,Order(self(),i,slice(pool,i%3,(i*17+callvalue())%(len(pool)-1))));";
        let action = if skip {
            format!("if(i%{modulus}==0){{continue;}}{append}")
        } else {
            format!("if(i%{modulus}!=0){{{append}}}")
        };
        format!("bytes pool={};Order[] orders=Order[]();uint i=0;
            while{{if(i==callvalue()){{break;}}i=i+1;{action}}}", payload(data))
    }

    fn model(data: &[u8], n: usize, modulus: usize) -> Vec<Order> {
        (1..=n).filter(|i| i % modulus != 0).map(|i| {
            let start = i % 3;
            let len = (17 * i + n) % (data.len() - 1);
            Order(runtime::VM, i as u128, data[start..start + len].to_vec())
        }).collect()
    }

    fn check_consumers(data: &[u8], n: usize, modulus: usize, skip: bool, selector: bool) {
        let build = producer(data, modulus, skip);
        let rows = model(data, n, modulus);
        let (expr, raw) = if selector { (SELECTED, calldata(&rows)) } else { (PLAIN, wire(&rows)) };
        let digest = Keccak256::digest(&raw).to_vec();
        let cases = [
            (format!("halt {expr};"), Returned(frame(&raw))),
            (format!("revert {expr};"), Reverted(frame(&raw))),
            (format!("halt len({expr});"), Returned(word(raw.len() as u128))),
            (format!("halt uint(keccak({expr}));"), Returned(digest)),
            (format!("bytes first={expr};halt concat(first,{expr});"),
                Returned(frame(&[raw.as_slice(), raw.as_slice()].concat()))),
        ];
        for (tail, expected) in cases {
            expect(&format!("{build}{tail}"), n as u128, expected);
        }
    }

    #[test]
    fn both_filter_forms_preserve_empty_single_and_gapped_batches() {
        for (n, modulus) in [(0, 2), (3, 1), (2, 2), (6, 3)] {
            for skip in [true, false] {
                for selector in [false, true] {
                    check_consumers(&pattern(68), n, modulus, skip, selector);
                }
            }
        }
    }

    #[test]
    fn slice_limits_follow_the_current_pool_and_start_at_each_push() {
        let pool = pattern(256);
        for (offset, init) in [
            ("start", ""),
            ("255", ""),
            ("start", "if(callvalue()>0){start=257;}"),
            ("start", "if(callvalue()>0){pool=0x010203;}"),
        ] {
            let src = format!("bytes pool={};uint start=(callvalue()>>8)&255;
                uint n=callvalue()&255;{init}Order[] orders=Order[]();uint i=0;
                while{{if(i==n){{break;}}push(orders,Order(self(),i,slice(pool,{offset},i)));
                i=i+1;}}halt {PLAIN};", payload(&pool));
            for n in 0..=3 {
                let value = 255 << 8 | n;
                if n > 2 || (!init.is_empty() && n > 0) {
                    expect(&src, value, Reverted(vec![]));
                } else {
                    let rows: Vec<_> = (0..n).map(|i| {
                        Order(runtime::VM, i, pool[255..255+i as usize].to_vec())
                    }).collect();
                    expect(&src, value, encoded(&rows));
                }
            }
        }
    }

    #[test]
    fn counted_batches_match_the_abi_across_small_and_large_offset_tables() {
        let pool = pattern(33);
        for encoding in [PLAIN, SELECTED] {
            let src = format!("bytes pool={};uint n=callvalue()&255;
                Order[] orders=Order[]();uint i=0;while{{if(i>=n){{break;}}
                push(orders,Order(self(),i,slice(pool,0,i%34)));i=i+1;}}
                halt {encoding};", payload(&pool));
            let code = compile(&src);
            for n in [0, 1, 13, 31, 32, 33, 83] {
                let expected: Vec<_> = (0..n).map(|i| {
                    Order(runtime::VM, i, pool[..(i%34) as usize].to_vec())
                }).collect();
                let bytes = if encoding == PLAIN { wire(&expected) } else { calldata(&expected) };
                assert_eq!(execute(&code,n), Returned(frame(&bytes)), "{n} {encoding}");
            }
        }
    }

    #[test]
    fn unrepresentable_batch_sizes_revert_before_reserving_offsets() {
        let src = format!("bytes pool='abc';uint n=1<<callvalue();
            Order[] orders=Order[]();uint i=0;while{{if(i==n){{break;}}
            push(orders,Order(self(),i,slice(pool,0,i%4)));i=i+1;}}
            halt {PLAIN};");
        let code = compile(&src);
        for bits in [25, 27, 40, 251, 255] {
            assert_eq!(execute(&code, bits), Reverted(vec![]), "{bits}");
        }
    }

    #[test]
    fn batches_checked_after_the_push_include_the_final_row() {
        let src = format!("bytes pool='abc';uint n=callvalue()&255;Order[] orders=Order[]();
            uint i=0;while{{push(orders,Order(self(),i,slice(pool,0,i%4)));
            if(i==n){{break;}}i=i+1;}}halt {PLAIN};");
        for n in [0, 1, 8] {
            let expected: Vec<_> = (0..=n).map(|i| {
                Order(runtime::VM, i, b"abc"[..(i%4) as usize].to_vec())
            }).collect();
            expect(&src, n, encoded(&expected));
        }
    }

    #[test]
    fn two_slice_rows_keep_padding_and_reject_overflowing_lengths() {
        let pool = pattern(256);
        let raw = format!("bytes pool={};uint n=callvalue()&255;
            uint width=(callvalue()>>8)&255;uint offset=(callvalue()>>16)&255;
            Pair[] rows=Pair[]();uint i=0;while{{if(i==n){{break;}}i=i+1;
            uint index=i;push(rows,Pair(slice(pool,index,width),index&255,
                slice(pool,offset,(width+index)-2)));}}
            halt ((bytes,uint8,bytes)[]).encode(rows);", payload(&pool));
        let src = format!("struct Pair {{bytes a;uint b;bytes c;}}{raw}");
        let code = compile(&src);
        for (n,width,offset) in [(0,0,255),(1,0,0),(5,31,222),(5,31,223),(8,32,3),
                                  (7,33,7),(2,255,0),(1,1,255)] {
            let value = n | (width<<8) | (offset<<16);
            let mut rows = Vec::new();
            for index in 1..=n {
                if width + index > 256 || width + index < 2 || offset + width + index > 258 {
                    break;
                }
                rows.push(Token::Tuple(vec![
                    Token::Bytes(pool[index as usize..(index+width) as usize].to_vec()),
                    Token::Uint(index.into()),
                    Token::Bytes(pool[offset as usize..(offset+width+index-2) as usize].to_vec()),
                ]));
            }
            let expected = if rows.len() == n as usize {
                Returned(frame(&encode(&[Token::Array(rows)])))
            } else {
                Reverted(vec![])
            };
            assert_eq!(execute(&code, value), expected, "{n} {width} {offset}");
        }
    }

    #[test]
    fn indexed_slice_descriptors_follow_runtime_selection_and_current_contents() {
        let data = pattern(161);
        for update in ["", "if(n>4){widths[1]=3;}", "if(n>4){starts[1]=159;}"] {
            let src = format!("bytes data={};uint[] starts=[4,32,0,1,40];
                uint[] widths=[0,33,32,1,65];uint n=callvalue()&255;uint salt=callvalue()>>8;
                {update} Order[] orders=Order[]();uint i=0;while{{if(i==n){{break;}}
                uint k=(salt+i)%len(widths);push(orders,Order(self(),salt+i,
                    slice(data,starts[k],widths[k])));i=i+1;}}halt {SELECTED};", payload(&data));
            let code = compile(&src);
            for (n, salt) in [(0,3),(1,1),(3,1),(5,4),(12,6),(24,7)] {
                let mut rows = Vec::new();
                for i in 0..n {
                    let key = (salt+i)%5;
                    let mut start = [4,32,0,1,40][key];
                    let mut len = [0,33,32,1,65][key];
                    if n > 4 && key == 1 {
                        if update.contains("widths") { len = 3; }
                        if update.contains("starts") { start = 159; }
                    }
                    let Some(bytes) = data.get(start..start+len) else { break };
                    rows.push(Order(runtime::VM, (salt+i) as u128, bytes.to_vec()));
                }
                let expected = if rows.len() == n { Returned(frame(&calldata(&rows))) } else { Reverted(vec![]) };
                let (out, gas) = runtime::execute_measured(&code, (salt << 8 | n) as u128, 20_000_000);
                assert_eq!(out, expected, "{n} {salt} {update}");
                if update.is_empty() && n >= 12 {
                    assert!(gas <= 280_000 + 105_000 * n as u64, "{n} {salt} gas={gas}");
                }
            }
        }
    }

    #[test]
    fn consecutive_rows_validate_last_slice_and_skip_checks_for_empty_arrays() {
        let data = pattern(137);
        for advance in [false,true] {
            let before = if advance { "i=i+1;" } else { "" };
            let after = if advance { "" } else { "i=i+1;" };
            let src = format!("struct Slice {{uint offset;bytes data;}}
                bytes pool={};uint n=callvalue()&255;uint width=(callvalue()>>8)&255;
                uint start=callvalue()>>16;Slice[] rows=Slice[]();uint i=0;
                while{{if(i==n){{break;}}{before}
                    push(rows,Slice(start+i,slice(pool,start+i,width)));{after}}}
                halt (Slice[]).encode(rows);",payload(&data));
            let code = compile(&src);
            for (n, width, start) in [(0,255,900),(1,0,137),(1,1,136),(5,0,133),
                                     (5,1,132),(6,32,100),(7,33,99),(9,31,2),(8,0,3)] {
                let mut rows = Vec::new();
                for i in 0..n {
                    let offset = start+i+usize::from(advance);
                    let Some(body) = data.get(offset..offset+width) else { break };
                    rows.push(Token::Tuple(vec![Token::Uint((offset as u64).into()), Token::Bytes(body.to_vec())]));
                }
                let expected = if rows.len()==n { Returned(frame(&encode(&[Token::Array(rows)]))) }
                    else { Reverted(vec![]) };
                let value = (n | (width<<8) | (start<<16)) as u128;
                assert_eq!(execute(&code,value), expected, "{n} {width} {start} {advance}");
            }
        }
    }

    #[test]
    fn aliasing_the_loop_index_and_limit_preserves_late_slice_failures() {
        let bytes = pattern(96);
        let source = format!("bytes data={};uint n=callvalue()&63;uint limit=n;
            uint width=callvalue()>>8;Order[] orders=Order[]();uint i=0;
            while{{if(i==limit){{break;}}i=i+1;uint j=i;
            push(orders,Order(self(),j,slice(data,j,width)));}}halt {SELECTED};", payload(&bytes));
        let code = compile(&source);
        for (n,width) in [(0,100),(1,95),(2,95),(33,63),(34,63),(63,33),(63,34)] {
            let value = ((width<<8)|n) as u128;
            let out = execute(&code,value);
            if n > 0 && n + width > bytes.len() {
                assert_eq!(out, Reverted(vec![]));
            } else {
                let rows: Vec<_> = (1..=n).map(|i| {
                    Order(runtime::VM, i as u128, bytes[i..i+width].to_vec())
                }).collect();
                assert_eq!(out, Returned(frame(&calldata(&rows))));
            }
        }
    }

    #[test]
    fn copied_limits_are_snapshots_before_and_during_record_loops() {
        for (before, inside, count) in [
            ("", "", 5), ("n=3;", "", 5), ("", "n=3;", 5),
            ("limit=3;", "", 3), ("", "limit=3;", 3),
        ] {
            let source = format!("bytes data='abcdef';uint n=callvalue();uint limit=n;
                {before}Order[] orders=Order[]();uint i=0;
                while{{if(i==limit){{break;}}{inside}i=i+1;
                push(orders,Order(self(),i,slice(data,i,1)));}}halt {PLAIN};");
            let expected: Vec<_> = (1..=count).map(|i| {
                Order(runtime::VM, i as u128, vec![b"abcdef"[i]])
            }).collect();
            expect(&source,5,encoded(&expected));
        }
    }

    #[test]
    fn rejected_rows_never_evaluate_their_invalid_slice() {
        for condition in ["i!=3", "i<3", "i%3!=0"] {
            let src = format!("bytes pool=0x0102;Order[] orders=Order[]();uint i=0;
                while{{if(i==callvalue()){{break;}}i=i+1;
                if({condition}){{push(orders,Order(self(),i,slice(pool,0,i)));}}}}
                halt {PLAIN};");
            let rows = [Order(runtime::VM, 1, vec![1]), Order(runtime::VM, 2, vec![1,2])];
            expect(&src, 3, encoded(&rows));
            if condition != "i<3" {
                expect(&src, 4, Reverted(vec![]));
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(12))]

        #[test]
        fn dynamic_offsets_match_independent_encoding_for_every_consumer(
            data in prop::collection::vec(any::<u8>(), 2..100),
            n in 0usize..9, modulus in 1usize..6, skip in any::<bool>(), selector in any::<bool>(),
        ) {
            check_consumers(&data, n, modulus, skip, selector);
        }

        #[test]
        fn mixed_layouts_and_intervening_mutation_keep_earlier_bytes(
            n in 1usize..8, width in 2usize..100, skip in any::<bool>(),
        ) {
            let data = pattern(width);
            let build = producer(&data, 2, skip);
            let mut rows = model(&data, n, 2);
            let before = wire(&rows);
            rows[0].2 = b"changed".to_vec();
            let src = format!("{build}bytes first={PLAIN};orders[0].memo='changed';
                halt concat(first,{SELECTED});");
            expect(&src, n as u128, Returned(frame(&[before, calldata(&rows)].concat())));
        }
    }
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
    use proptest::prelude::*;
    use crate::perf::{fixture, Case, Env, num, selector, abi, address, FUNDS, engine};
    use ethabi::{Token, encode};
    use sha3::{Digest, Keccak256};
    use revm::primitives::Address;
    use serde_json::Value;
    use std::sync::OnceLock;

    fn linked(src: &str) -> Vec<u8> {
        let files=fixture().imports.iter().map(|(k,v)|(k.as_str(),v.as_str())).collect::<Vec<_>>();
        mulc::codegen::generate_typed(&checked(src,&files)).expect("emit workload")
    }

    fn reference(name: &str) -> Value {
        fixture().sample(name).actual.clone()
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

    fn selected_program(filtered: bool, exit: &str) -> Vec<u8> {
        let skip = if filtered { "if(i%4==1){continue;}" } else { "" };
        linked(&format!("import b from 'Book.json';{ORDER}
            uint n=callvalue()&255;uint width=(callvalue()>>8)&255;
            uint offset=(callvalue()>>16)&255;uint scale=(callvalue()>>24)&255;
            bytes data={};Order[] rows=Order[]();uint i=0;while{{if(i==n){{break;}}
            i=i+1;uint trim=scale*i%(width+1);uint amount=i+42;{skip}
            push(rows,Order(self(),amount,slice(data,offset,width-trim)));}}{exit}",payload(&pattern(138))))
    }

    #[test]
    fn empty_selected_batches_skip_all_record_and_source_preparation() {
        let bytes = calldata(&[]);
        for (exit, expected, cap) in [
            ("halt b.submitBatch(Order[]).encode(rows);", frame(&bytes), 20_000),
            ("halt uint(keccak(b.submitBatch(Order[]).encode(rows)));", Keccak256::digest(&bytes).to_vec(), 29_000),
        ] {
            for (filtered,n) in [(false,0),(true,1)] {
                let code = selected_program(filtered, exit);
                let cost = measure(&code, "empty selection", n|0xffff00, expected.clone(), false, vec![]);
                let gas = cost["execution_gas"].as_u64().unwrap();
                assert!(gas <= cap, "{filtered} {exit} {gas} > {cap}");
            }
        }
    }

    #[test]
    fn selected_tails_include_only_valid_indices_across_large_offset_tables() {
        for (n, filtered) in [(2,true),(5,true),(41,false),(57,true)] {
            let rows = (1..=n).filter(|i| !filtered || i%4 != 1)
                .map(|i| Order(runtime::VM,i+42,pattern(33))).collect::<Vec<_>>();
            let code = selected_program(filtered,"halt b.submitBatch(Order[]).encode(rows);");
            assert_eq!(execute(&code,n|33<<8),Returned(frame(&calldata(&rows))));
        }
    }

    #[test]
    fn selected_tails_validate_full_byte_counts_and_clear_shorter_tails() {
        for filtered in [false, true] {
            let code = selected_program(filtered, "halt b.submitBatch(Order[]).encode(rows);");
            for (n, width, offset, scale) in [(71usize,128usize,10usize,129usize), (255,137,1,255)] {
                let rows = (1..=n).filter(|i| !filtered || i%4!=1).map(|i| {
                    let end = offset+width-scale*i%(width+1);
                    Order(if n<255 {runtime::VM} else {fixture().env.executor.into()}, (i+42) as u128, pattern(138)[offset..end].to_vec())
                }).collect::<Vec<_>>();
                let value = n | width<<8 | offset<<16 | scale<<24;
                let output = frame(&calldata(&rows));
                if n < 255 {
                    assert_eq!(execute(&code,value as u128),Returned(output));
                } else {
                    let cost = measure(&code,"full byte count", value, output, false, vec![]);
                    assert!(cost["tx_gas"].as_u64().unwrap() <= 20_000_000);
                }
            }
        }
    }

    #[test]
    fn empty_fallback_keeps_native_output_and_distinguishes_high_selector_bits() {
        let empty = calldata(&[]);
        let code = compile(&format!("uint mode=callvalue()>>32; if(mode!=0){{
            uint n=callvalue()&255;uint width=(callvalue()>>8)&255;
            uint start=(callvalue()>>16)&255;uint scale=(callvalue()>>24)&255;
            bytes data={};Order[] rows=Order[]();uint i=0;
            while{{if(i==n){{break;}}i=i+1;uint cut=scale*i%(width+1);
                push(rows,Order(self(),i,slice(data,start,width-cut)));}}
            if(mode==2){{halt b.submitBatch(Order[]).encode(rows);}}
            if(mode==3){{halt rows;}}}} halt {};", payload(&pattern(138)), literal(&empty)));
        for mode in [0u128,1,2,3,4,258,259] {
            let result = if mode==3 { vec![0;4] } else { frame(&empty) };
            assert_eq!(execute(&code,(mode<<32)|0xffff00),Returned(result));
            let invalid = if mode==0 { Returned(frame(&empty)) } else { Reverted(vec![]) };
            assert_eq!(execute(&code,(mode<<32)|0xffff01),invalid);
        }
        let one = vec![Order(runtime::VM,1,pattern(33))];
        assert_eq!(execute(&code,2<<32|33<<8|1),Returned(frame(&calldata(&one))));
        assert_eq!(execute(&code,258<<32|33<<8|1),Returned(frame(&empty)));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn selected_tails_respect_skipped_slices_and_abi_padding(
            n in 0usize..18, width in 0usize..137, offset in 0usize..139, scale in 0usize..129,
            filtered in any::<bool>(), mode in 0u8..3
        ) {
            let exit = ["halt b.submitBatch(Order[]).encode(rows);",
                "revert b.submitBatch(Order[]).encode(rows);",
                "halt uint(keccak(b.submitBatch(Order[]).encode(rows)));"][mode as usize];
            let data=pattern(138);
            let input=n | width<<8 | offset<<16 | scale<<24;
            let rows=(1..=n).filter(|i| !filtered || i%4!=1).map(|i| {
                let end=offset+width-scale*i%(width+1);
                Some(Order(runtime::VM,(i+42) as u128,data.get(offset..end)?.to_vec()))
            }).collect::<Option<Vec<_>>>();
            let expected=match rows {
                None => Reverted(vec![]),
                Some(rows) if mode==2 => Returned(Keccak256::digest(calldata(&rows)).to_vec()),
                Some(rows) if mode==1 => Reverted(frame(&calldata(&rows))),
                Some(rows) => Returned(frame(&calldata(&rows))),
            };
            prop_assert_eq!(execute(&selected_program(filtered,exit),input as u128),expected);
        }
    }

    #[test]
    fn empty_indexed_batches_skip_table_setup_for_return_and_hash() {
        let pool = pattern(290);
        let builder = format!("struct Item {{uint id;bytes memo;}}
            bytes data={};uint[] offsets=[0,1,2,17,53,75];uint[] widths=[0,31,32,33,65,129];
            uint n=callvalue()&255;uint salt=callvalue()>>8;Item[] rows=Item[]();uint i=0;
            while{{if(i==n){{break;}}uint k=(i+salt)%len(widths);
            push(rows,Item(salt+i,slice(data,offsets[k],widths[k])));i=i+1;}}", payload(&pool));
        let empty = encode(&[Token::Array(vec![])]);
        for (exit, expected, cap) in [
            ("halt (Item[]).encode(rows);", frame(&empty), 58_500),
            ("halt uint(keccak((Item[]).encode(rows)));", Keccak256::digest(&empty).to_vec(), 111_350)
        ] {
            let code = linked(&format!("{builder}{exit}"));
            let cost = measure(&code, "empty indexed batch", 0, expected, false, vec![]);
            let gas = cost["execution_gas"].as_u64().unwrap();
            eprintln!("{exit} {gas}");
            assert!(gas <= cap, "{exit} {gas} > {cap}");
        }
    }

    #[test]
    fn increasing_offsets_and_widths_are_bounded_by_the_last_selected_row() {
        let data = pattern(96);
        let code = linked(&format!("struct Item {{bytes left;uint id;bytes right;}}
            bytes data={};uint n=callvalue()&63;uint a=(callvalue()>>8)&255;
            uint b=(callvalue()>>16)&255;Item[] rows=Item[]();uint i=0;
            while{{if(i==n){{break;}}i=i+1;uint k=i;
                push(rows,Item(slice(data,k,a),k,slice(data,3,b+k)));}}
            halt (Item[]).encode(rows);", payload(&data)));
        for (n,a,b) in [(0,255,255),(1,95,92),(2,95,0),(2,0,92),(33,63,60),(34,62,60),(34,63,59)] {
            let expected = if n > 0 && (n+a>96 || n+b>93) {
                Reverted(vec![])
            } else {
                let rows = (1..=n).map(|i| Token::Tuple(vec![
                    Token::Bytes(data[i..i+a].to_vec()), Token::Uint((i as u64).into()),
                    Token::Bytes(data[3..3+b+i].to_vec()),
                ])).collect();
                Returned(frame(&encode(&[Token::Array(rows)])))
            };
            assert_eq!(execute(&code,(n | a<<8 | b<<16) as u128), expected, "{n} {a} {b}");
        }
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

    mod measurement_contract {
        use super::{Case, Env, fixture};

        fn context() -> (&'static Env, &'static std::collections::BTreeMap<String,String>) {
            let f = fixture();
            (&f.env,&f.imports)
        }

        include!("common/measurement_checks.rs");

        #[test]
        fn absent_batch_cost_identifies_workload_and_field() {
            for key in ["tx_gas","execution_gas","peak_frame_bytes"] {
                let error = catch_unwind(|| super::ceiling("orders/7",&serde_json::json!({}),key,u64::MAX));
                let text = diagnostic(error.unwrap_err());
                assert!(text.contains(key) && text.contains("orders/7"), "{text}");
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(32))]

            #[test]
            fn absolute_and_growth_caps_have_separate_inclusive_boundaries(
                start in 0u32..1_000_000, gap in 1usize..128, unit in 0u64..1_000, slack in 0u64..128,
            ) {
                let row = |v: u64| serde_json::json!({"execution_gas":v,"tx_gas":0,"steps":0});
                let first = u64::from(start);
                let allowed = first + unit * gap as u64 + slack;
                let slope = |v| super::slope("growth",&[(3,row(first)),(3+gap,row(v))],
                                             "execution_gas",unit,slack);
                slope(0);
                slope(allowed);
                super::ceiling("absolute",&row(allowed),"execution_gas",allowed);
                let over = catch_unwind(|| slope(allowed+1));
                prop_assert!(over.is_err());
                let absolute = catch_unwind(|| super::ceiling("absolute",&row(allowed+1),"execution_gas",allowed));
                prop_assert!(absolute.is_err());
            }
        }
    }

    use crate::perf::metrics::metric;

    fn ceiling(name: &str, cost: &Value, key: &str, limit: u64) {
        let actual = crate::perf::metrics::measured(name, cost, key);
        assert!(actual<=limit,"{name}: {key} {actual} exceeds {limit}");
    }

    fn slope(name: &str, samples: &[(usize,Value)], key: &str, per_order: u64, slack: u64) {
        for pair in samples.windows(2) {
            let [(lo,prev),(hi,next)]=pair else { unreachable!() };
            let growth=crate::perf::metrics::difference(next,prev,key);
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

    fn record_builder(memo: &[u8], field: &str) -> String {
        format!("
            uint count = callvalue() & 255;
            uint seed = (callvalue() >> 8) & 65535;
            bytes memo = {};
            Order[] orders = Order[]();
            uint i = 0;
            while {{
                if (i == count) {{ break; }}
                i = i + 1;
                uint trim = (seed * i) % (len(memo) + 1);
                push(orders, Order({}, seed + i, {field}));
            }}
        ", payload(memo), literal(&runtime::VM))
    }

    fn variable_records(memo: &[u8]) -> String {
        record_builder(memo, "slice(memo, 0, len(memo) - trim)")
    }

    fn submit_program(init: &str) -> Vec<u8> {
        program(&format!("{init}halt b.submitBatch(Order[]).encode(orders);"))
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


    mod runtime_encoding {
        use super::*;
        use ethabi::ParamType;

        const PATH_SHIFT: usize = 24;
        const RETURN_ONLY: usize = 0;
        const BUILD_ONLY: usize = 1;
        const ENCODE: usize = 2;
        const NATIVE: usize = 3;

        fn input(count: u8, seed: u16) -> usize {
            (usize::from(seed) << 8) | usize::from(count)
        }

        fn rows(count: u8, seed: u16, memo: &[u8]) -> Vec<Order> {
            (1..=count).map(|index| {
                let trim = usize::from(seed) * usize::from(index) % (memo.len() + 1);
                let amount = u128::from(seed) + u128::from(index);
                Order(runtime::VM, amount, memo[..memo.len() - trim].to_vec())
            }).collect()
        }

        fn expected(orders: &[Order]) -> Vec<u8> {
            let tuple = ParamType::Tuple(vec![
                ParamType::Address, ParamType::Uint(256), ParamType::Bytes,
            ]);
            let signature = ethabi::short_signature("submitBatch", &[ParamType::Array(Box::new(tuple))]);
            let mut bytes = signature.to_vec();
            bytes.extend(wire(orders));
            let tails: usize = orders.iter().map(|row| row.2.len().div_ceil(32) * 32).sum();
            assert_eq!(bytes.len(), 4 + 64 + 160 * orders.len() + tails);
            frame(&bytes)
        }

        fn native(orders: &[Order]) -> Vec<u8> {
            let mut result = (orders.len() as u32).to_le_bytes().to_vec();
            for Order(maker, amount, memo) in orders {
                let mut record = maker.to_vec();
                record.extend(word(*amount));
                record.extend(frame(memo));
                result.extend(frame(&record));
            }
            result
        }

        fn run(code: &[u8], label: &str, value: usize, output: Vec<u8>) -> Value {
            let cost = measure(code, label, value, output, false, vec![]);
            let tx = abi("multicall(bytes)", &[Token::Bytes(code.to_vec())]);
            crate::perf::metrics::Cost::checked_program(&cost, code, &tx);
            for key in ["direct_calls", "all_calls", "storage_changes", "logs", "refund"] {
                assert_eq!(metric(&cost, key), 0, "{label} value={value}: {key}");
            }
            cost
        }

        fn check_replay(code: &[u8], count: u8, seed: u16, memo: &[u8]) -> Value {
            run(code, "runtime batch", input(count, seed), expected(&rows(count, seed, memo)))
        }

        fn matched_program(init: &str, raw: &[u8]) -> Vec<u8> {
            program(&format!("
                uint path = callvalue() >> {PATH_SHIFT};
                if (path != 0) {{
                    {init}
                    if (path == 2) {{ halt b.submitBatch(Order[]).encode(orders); }}
                    if (path == 3) {{ halt orders; }}
                }}
                halt {};", literal(raw)))
        }

        #[derive(Debug)]
        struct Incremental {
            returned: Value,
            built: Value,
            encoded: Value,
        }

        fn delta(full: &Value, base: &Value, key: &str) -> i128 {
            crate::perf::metrics::difference(full,base,key)
        }

        proptest! {
            #[test]
            fn measurement_contract_signed_phase_costs_telescope(
                values in any::<[u64;3]>(),
                key in prop::sample::select(vec!["execution_gas","tx_gas","steps","peak_frame_bytes"]),
            ) {
                let [returned,built,encoded] = values.map(|n| serde_json::json!({(key):n}));
                let construction = delta(&built,&returned,key);
                let encoding = delta(&encoded,&built,key);
                prop_assert_eq!(construction,i128::from(values[1])-i128::from(values[0]));
                prop_assert_eq!(encoding,i128::from(values[2])-i128::from(values[1]));
                prop_assert_eq!(construction+encoding,delta(&encoded,&returned,key));
            }
        }

        impl Incremental {
            fn check_phases(&self, count: u8, seed: u16, width: usize) {
                let Self { returned, built, encoded } = self;
                for key in ["program", "calldata_bytes", "calldata_gas", "zero_bytes"] {
                    assert_eq!(returned[key], built[key], "{key}");
                    assert_eq!(built[key], encoded[key], "{key}");
                }
                for key in ["execution_gas", "steps", "peak_frame_bytes"] {
                    let construction = delta(built, returned, key);
                    let encoding = delta(encoded, built, key);
                    eprintln!("incremental orders={count} seed={seed} width={} {key}: return={} build={} full={} construction_delta={construction:+} encoding_delta={encoding:+}",
                        width, returned[key], built[key], encoded[key]);
                }
            }
        }

        fn incremental(count: u8, seed: u16, memo: &[u8]) -> Incremental {
            let init = variable_records(memo);
            let orders = rows(count, seed, memo);
            let output = expected(&orders);
            let code = matched_program(&init, &output[4..]);
            let value = |path: usize| (path << PATH_SHIFT) | input(count, seed);
            run(&code, "native records", value(NATIVE), native(&orders));
            let returned = run(&code, "return only", value(RETURN_ONLY), output.clone());
            let built = run(&code, "construct and return", value(BUILD_ONLY), output.clone());
            let encoded = run(&code, "construct and encode", value(ENCODE), output);
            let phases = Incremental { returned, built, encoded };
            phases.check_phases(count, seed, memo.len());
            phases
        }

        #[test]
        fn original_batch_inputs_preserve_exact_records_and_submit_payload() {
            for count in [1, 2, 4, 8, 16] {
                let memo = pattern(33);
                let init = variable_records(&memo);
                let code = submit_program(&init);
                let orders = rows(count, 0, &memo);
                assert_eq!(frame(&calldata(&orders)), expected(&orders));
                let constructed = program(&format!("{init}halt orders;"));
                run(&constructed, "original records", input(count, 0), native(&orders));
                check_replay(&code, count, 0, &memo);
            }
        }

        #[test]
        fn same_bytecode_handles_empty_single_and_growing_batches() {
            let memo = pattern(33);
            let code = submit_program(&variable_records(&memo));
            let first = check_replay(&code, 8, 0, &memo);
            for count in [0, 1, 2, 4, 16, 32] {
                let next = check_replay(&code, count, 0, &memo);
                assert_eq!(next["program"], first["program"]);
                assert_eq!(next["calldata_gas"], first["calldata_gas"]);
            }
            assert_eq!(check_replay(&code, 8, 0, &memo), first);
        }

        #[test]
        fn amount_changes_even_with_empty_memos() {
            let code = submit_program(&variable_records(&[]));
            for seed in [0, 1, 255, 256, u16::MAX] {
                check_replay(&code, 8, seed, &[]);
            }
        }

        #[test]
        fn same_shape_can_change_amounts_without_changing_memo_bytes() {
            let memo = pattern(32);
            let code = submit_program(&variable_records(&memo));
            let first = check_replay(&code, 4, 0, &memo);
            let second = check_replay(&code, 4, 33, &memo);
            assert_eq!(first["program"], second["program"]);
            assert_eq!(first["calldata_bytes"], second["calldata_bytes"]);
        }

        #[test]
        fn native_records_and_selector_payloads_agree_at_padding_boundaries() {
            for width in [0, 1, 19, 20, 21, 31, 32, 33, 63, 64, 65, 127, 128, 129] {
                let memo = pattern(width);
                let init = variable_records(&memo);
                let code = submit_program(&init);
                let built = program(&format!("{init}halt orders;"));
                assert_eq!(frame(&calldata(&rows(8, 0, &memo))), expected(&rows(8, 0, &memo)));
                for seed in [0, 1, width as u16] {
                    run(&built, "construction", input(8, seed), native(&rows(8, seed, &memo)));
                    check_replay(&code, 8, seed, &memo);
                }
            }
        }

        #[test]
        fn dynamically_shortened_memos_clear_prior_tail_bytes() {
            let memo = vec![0xff; 65];
            let code = submit_program(&variable_records(&memo));
            for seed in [0, 1, 32, 33, 34, 64, 65, 0] {
                check_replay(&code, 8, seed, &memo);
            }
        }

        #[test]
        fn construction_and_encoding_execute_distinct_work() {
            let empty = incremental(0, 0, &[]);
            let full = incremental(8, 1, &pattern(65));
            for key in ["execution_gas", "steps"] {
                let construction = |m: &Incremental| delta(&m.built, &m.returned, key);
                let encoding = |m: &Incremental| delta(&m.encoded, &m.built, key);
                assert!(construction(&full) > construction(&empty), "{key}: {full:?}");
                assert!(encoding(&full) > encoding(&empty), "{key}: {full:?}");
            }
        }

        #[test]
        fn incremental_encoding_and_return_cost() {
            let mut failures = Vec::new();
            for (count, seed) in [1, 2, 4, 8, 16].into_iter().flat_map(|n| [(n, 7), (n, 0)]) {
                let m = incremental(count, seed, &[]);
                let extra = delta(&m.encoded, &m.built, "execution_gas");
                let limit = 65_000 + 15_000 * i128::from(count);
                if !(1..=limit).contains(&extra) {
                    failures.push(format!("{count} orders, seed={seed}: {extra} gas, limit {limit}"));
                }
            }
            assert!(failures.is_empty(), "{}", failures.join("\n"));
        }

        #[test]
        fn incremental_encoding_workspace() {
            for (width, seed) in [0, 1, 32, 33, 129].into_iter().flat_map(|w| [(w, 1), (w, 0)]) {
                let m = incremental(8, seed, &pattern(width));
                let extra = delta(&m.encoded, &m.built, "peak_frame_bytes");
                assert!(extra <= 1024, "width={width}: encoding increased peak by {extra} bytes");
            }
        }

        fn standalone(code: &[u8], count: u8, seed: u16, memo: &[u8]) -> Value {
            let result = check_replay(code, count, seed, memo);
            eprintln!("standalone orders={count} seed={seed} width={} execution_gas={} steps={} peak_frame_bytes={} program_bytes={} calldata_gas={}",
                memo.len(), result["execution_gas"], result["steps"], result["peak_frame_bytes"],
                result["program"]["bytes"], result["calldata_gas"]);
            result
        }

        #[test]
        fn standalone_and_incremental_paths_preserve_the_same_result() {
            for width in [0, 33, 129] {
                let memo = pattern(width);
                let code = submit_program(&variable_records(&memo));
                for (count, seed) in [(0, 0), (1, 7), (8, 1), (8, 0)] {
                    let direct = standalone(&code, count, seed, &memo);
                    let controls = incremental(count, seed, &memo);
                    assert_ne!(direct["program"]["keccak"], controls.encoded["program"]["keccak"]);
                    assert_eq!(direct, check_replay(&code, count, seed, &memo));
                }
            }
        }

        fn compare_fixed(count: u8, memo: &[u8]) {
            let seed = (memo.len() + 1) as u16;
            let fixed = submit_program(&record_builder(memo, &payload(memo)));
            let variable = submit_program(&variable_records(memo));
            let orders = rows(count, seed, memo);
            assert!(orders.iter().all(|order| order.2.as_slice() == memo));
            let reference = run(&fixed, "fixed width", input(count, seed), expected(&orders));
            let actual = standalone(&variable, count, seed, memo);
            for key in ["execution_gas", "steps"] {
                let limit = 2 * metric(&reference, key);
                ceiling("runtime width vs fixed width", &actual, key, limit);
            }
            ceiling("runtime width vs fixed width", &actual, "peak_frame_bytes",
                    metric(&reference, "peak_frame_bytes") + 1024);
        }

        #[test]
        fn runtime_width_stays_within_twice_fixed_width_work_for_equal_payloads() {
            for width in [0, 1, 20, 31, 32, 33, 65, 129] {
                for count in [1, 8] {
                    compare_fixed(count, &pattern(width));
                }
            }
        }

        fn packed_budget(count: u8, seed: u16, memo: &[u8]) {
            let code = submit_program(&variable_records(memo));
            let actual = standalone(&code, count, seed, memo);
            let n = u64::from(count);
            let bytes: u64 = rows(count, seed, memo).iter()
                .map(|row| row.2.len().div_ceil(32) as u64 * 32).sum();
            ceiling("standalone variable records", &actual, "execution_gas",
                    200_000 + 300_000 * n + 20 * bytes);
            ceiling("standalone variable records", &actual, "steps",
                    65_000 + 90_000 * n + 6 * bytes);
        }

        #[test]
        fn standalone_work_is_bounded_for_mixed_lengths() {
            for count in [1, 2, 4, 8, 16, 32] {
                packed_budget(count, 17, &pattern(129));
            }
        }

        #[test]
        fn standalone_workspace_scales_with_live_records_and_padded_tails() {
            for width in [1, 33, 129] {
                let memo = pattern(width);
                let code = submit_program(&variable_records(&memo));
                let mut previous = standalone(&code, 0, 17, &memo);
                for count in 1..=16 {
                    let current = standalone(&code, count, 17, &memo);
                    let last = rows(count, 17, &memo).pop().unwrap();
                    let padded = last.2.len().div_ceil(32) as i128 * 32;
                    let growth = delta(&current, &previous, "peak_frame_bytes");
                    assert!(growth <= 384 + 2 * padded + 256,
                            "order {count}, memo {} bytes: peak grew by {growth}", last.2.len());
                    previous = current;
                }
            }
        }

        fn ragged_source(memos: &[Vec<u8>]) -> String {
            let items = memos.iter().map(|m| payload(m)).collect::<Vec<_>>().join(",");
            format!("bytes[] pool = [{items}];
                Order[] orders = Order[]();
                uint i = 0;
                while {{
                    if (i == len(pool)) {{ break; }}
                    bytes item = pool[(i + callvalue()) % len(pool)];
                    push(orders, Order(caller(), callvalue() + i + 1, item));
                    i = i + 1;
                }}")
        }

        fn ragged_orders(memos: &[Vec<u8>], shift: usize) -> Vec<Order> {
            (0..memos.len()).map(|i| {
                let memo = memos[(i + shift) % memos.len()].clone();
                Order(runtime::USER, (shift + i + 1) as u128, memo)
            }).collect()
        }

        fn ragged_round_trip(memos: &[Vec<u8>], shifts: &[usize]) {
            let init = ragged_source(memos);
            let selected = submit_program(&init);
            let plain = program(&format!("{init}halt (Order[]).encode(orders);"));
            for &shift in shifts {
                let orders = ragged_orders(memos, shift);
                run(&selected, "rotated selector payload", shift, expected(&orders));
                run(&plain, "rotated plain payload", shift, frame(&wire(&orders)));
            }
        }

        #[test]
        fn offsets_and_padding_survive_empty_repeated_and_reordered_tails() {
            let memos = [129, 0, 1, 31, 32, 33, 20, 0, 65, 64, 63, 1]
                .map(|width| vec![0xff; width]);
            ragged_round_trip(&memos, &[0, 1, 5, 11, 12]);
        }

        #[test]
        fn filtered_loop_emits_only_selected_records_in_order() {
            let memo = pattern(65);
            let code = submit_program(&format!("bytes m = {}; Order[] orders = Order[]();
                uint i = 0; while {{
                    if (i == callvalue()) {{ break; }}
                    i = i + 1;
                    if (i % 3 == 1) {{ continue; }}
                    push(orders, Order(caller(), i, slice(m, i, 65 - i)));
                }}", payload(&memo)));
            for count in [0, 1, 2, 5, 12] {
                let orders = (1..=count).filter(|i| i % 3 != 1)
                    .map(|i| Order(runtime::USER, i as u128, memo[i..].to_vec())).collect::<Vec<_>>();
                run(&code, "filtered batch", count, expected(&orders));
            }
        }

        #[test]
        fn multiple_dynamic_fields_have_independent_offsets_and_padding() {
            let memo = pattern(65);
            let code = program(&format!("struct Pair {{bytes left; uint id; bytes right;}}
                bytes m = {}; Pair[] pairs = Pair[](); uint i = 0;
                while {{
                    if (i == callvalue()) {{ break; }}
                    uint cut = (i * 33) % 66;
                    push(pairs, Pair(slice(m, 0, cut), i, slice(m, cut, 65 - cut)));
                    i = i + 1;
                }}
                halt (Pair[]).encode(pairs);", payload(&memo)));
            for count in [0, 1, 2, 5] {
                let pairs = (0..count).map(|i| {
                    let cut = i * 33 % 66;
                    Token::Tuple(vec![Token::Bytes(memo[..cut].to_vec()), num(i as u128),
                                      Token::Bytes(memo[cut..].to_vec())])
                }).collect();
                run(&code, "two tails", count, frame(&encode(&[Token::Array(pairs)])));
            }
        }

        #[test]
        fn snapshots_and_prior_encoding_survive_mutation_of_a_live_array() {
            let memo = pattern(65);
            let init = variable_records(&memo);
            let code = program(&format!("{init}
                Order[] saved = orders;
                bytes before = b.submitBatch(Order[]).encode(orders);
                orders[1].memo = 'x';
                orders[2].amount = 999;
                push(orders, Order(caller(), 42, 'end'));
                halt concat(before, concat((Order[]).encode(saved), (Order[]).encode(orders)));"));
            let original = rows(4, 17, &memo);
            let mut changed = original.clone();
            changed[1].2 = b"x".to_vec();
            changed[2].1 = 999;
            changed.push(Order(runtime::USER, 42, b"end".to_vec()));
            let result = [calldata(&original), wire(&original), wire(&changed)].concat();
            run(&code, "live aliases", input(4, 17), frame(&result));
        }

        fn submit_variable(count: u8, seed: u16, memo: &[u8]) {
            let init = variable_records(memo);
            let code = program(&format!("{init}{SEND}halt uint(raw);"));
            let orders = rows(count, seed, memo);
            let calls = vec![(fixture().env.book, calldata(&orders))];
            measure(&code, "variable submission", input(count, seed), digest(&orders), false, calls);
        }

        #[test]
        fn book_receives_one_canonical_call_even_for_empty_batches() {
            for count in [0, 1, 4, 8] {
                submit_variable(count, 33, &pattern(65));
            }
        }

        #[test]
        fn rejected_variable_batch_bubbles_the_error_and_rolls_back_prior_rows() {
            let memo = pattern(65);
            let code = program(&format!("bytes m = {}; Order[] orders = Order[]();
                uint i = 0; while {{
                    if (i == 8) {{ break; }}
                    uint amount = i + 1;
                    if (i == callvalue()) {{ amount = 0; }}
                    push(orders, Order(caller(), amount, slice(m, 0, (i * 17) % 66)));
                    i = i + 1;
                }}
                {SEND}halt uint(raw);", payload(&memo)));
            let error = abi("Error(string)", &[Token::String("empty order".into())]);
            for bad in [0, 3, 7] {
                let orders = (0..8).map(|i| {
                    let amount = if i == bad { 0 } else { i + 1 };
                    Order(runtime::USER, amount as u128, memo[..(i * 17) % 66].to_vec())
                }).collect::<Vec<_>>();
                let calls = vec![(fixture().env.book, calldata(&orders))];
                measure(&code, "book rejection", bad, frame(&error), true, calls);
            }
        }

        #[test]
        fn direct_revert_preserves_selector_and_all_variable_tails() {
            let memo = pattern(129);
            let init = variable_records(&memo);
            let code = program(&format!("{init}revert b.submitBatch(Order[]).encode(orders);"));
            for (count, seed) in [(0, 0), (1, 129), (8, 33)] {
                let output = expected(&rows(count, seed, &memo));
                measure(&code, "encoded revert", input(count, seed), output, true, vec![]);
            }
        }

        #[test]
        fn invalid_slice_reverts_before_submission_at_any_position() {
            let code = program(&format!("bytes m = {}; Order[] orders = Order[](); uint i = 0;
                while {{
                    if (i == 8) {{ break; }}
                    uint n = i;
                    if (i == callvalue()) {{ n = 34; }}
                    push(orders, Order(self(), i + 1, slice(m, 0, n)));
                    i = i + 1;
                }}
                {SEND}halt uint(raw);", payload(&pattern(33))));
            for index in 0..8 {
                measure(&code, "invalid slice", index, vec![], true, vec![]);
            }
        }

        #[test]
        fn narrow_integer_check_still_applies_to_last_variable_record() {
            let memo = pattern(33);
            let init = variable_records(&memo);
            let code = program(&format!("{init}halt ((address,uint8,bytes)[]).encode(orders);"));
            for count in [1, 4, 8] {
                let seed = 255 - u16::from(count);
                let orders = rows(count, seed, &memo);
                run(&code, "last amount fits", input(count, seed), frame(&wire(&orders)));
                measure(&code, "last amount overflows", input(count, seed + 1), vec![], true, vec![]);
            }
        }

        #[test]
        fn effectful_field_producers_execute_once_in_source_order() {
            let src = format!("fn tick()->uint {{
                    (bool ok, bytes reply) = call({}, 0, 0x);
                    if (!ok) {{ revert; }}
                    return uint(reply);
                }}
                Order[] orders = Order[](); uint i = 0;
                while {{
                    if (i == callvalue()) {{ break; }}
                    push(orders, Order(self(), tick(), slice(bytes(tick()), 31 - i, i + 1)));
                    i = i + 1;
                }}
                halt b.submitBatch(Order[]).encode(orders);", literal(&runtime::COUNTER));
            let code = compile(&src);
            for n in [1usize, 4, 8] {
                let orders = (0..n).map(|i| {
                    let amount = (2 * i + 1) as u128;
                    Order(runtime::VM, amount, word(amount + 1)[31 - i..].to_vec())
                }).collect::<Vec<_>>();
                assert_eq!(execute(&code, n as u128), Returned(expected(&orders)));
            }
        }

        fn memo_data() -> impl Strategy<Value = Vec<u8>> {
            prop_oneof![
                prop::sample::select(vec![0usize, 1, 20, 31, 32, 33, 63, 64, 65, 129]),
                0usize..=160,
            ].prop_flat_map(|width| prop::collection::vec(any::<u8>(), width))
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 12, max_shrink_iters: 12, failure_persistence: None, ..Default::default()
            })]

            #[test]
            fn arbitrary_rotations_preserve_offsets_and_memo_bytes(
                memos in prop::collection::vec(memo_data(), 1..9), shift in 1usize..256
            ) {
                ragged_round_trip(&memos, &[0, shift]);
            }

            #[test]
            fn variable_batches_preserve_exact_book_calldata_and_digest(
                count in 0u8..=12, seed in any::<u16>(), memo in memo_data()
            ) {
                submit_variable(count, seed, &memo);
            }

            #[test]
            fn equal_payloads_bound_runtime_width_overhead(
                count in 1u8..=12, memo in memo_data()
            ) {
                compare_fixed(count, &memo);
            }

            #[test]
            fn mixed_batches_stay_within_standalone_work_budget(
                count in 2u8..=16, seed in 1u16..=u16::MAX, memo in memo_data()
            ) {
                packed_budget(count, seed, &memo);
            }

            #[test]
            fn arbitrary_nonzero_slice_offsets_keep_exact_selected_bytes(
                data in prop::collection::vec(any::<u8>(), 2..130), count in 1usize..10
            ) {
                let code = submit_program(&format!("bytes m = {};
                    Order[] orders = Order[](); uint i = 0;
                    while {{
                        if (i == callvalue()) {{ break; }}
                        uint start = 1 + i % len(m);
                        push(orders, Order(caller(), i, slice(m, start, len(m) - start)));
                        i = i + 1;
                    }}", payload(&data)));
                let orders = (0..count).map(|i| {
                    Order(runtime::USER, i as u128, data[1 + i % data.len()..].to_vec())
                }).collect::<Vec<_>>();
                run(&code, "suffix slices", count, expected(&orders));
            }

            #[test]
            fn runtime_amounts_and_variable_tails_replay_on_one_binary(
                count in 1u8..=12, seed in 1u16..=u16::MAX, memo in memo_data()
            ) {
                let code = submit_program(&variable_records(&memo));
                let first = check_replay(&code, count, 0, &memo);
                let changed = check_replay(&code, count, seed, &memo);
                prop_assert_eq!(&first["program"], &changed["program"]);
                prop_assert_eq!(&first["calldata_gas"], &changed["calldata_gas"]);
                prop_assert_eq!(check_replay(&code, count, 0, &memo), first);
            }

            #[test]
            fn arbitrary_shapes_keep_control_and_encoded_outputs_identical(
                count in 0u8..=12, seed in any::<u16>(), memo in memo_data()
            ) {
                let m = incremental(count, seed, &memo);
                for key in ["execution_gas", "steps"] {
                    prop_assert!(delta(&m.built, &m.returned, key) > 0, "{}", key);
                    if count > 0 {
                        prop_assert!(delta(&m.encoded, &m.built, key) > 0, "{}", key);
                    }
                }
            }

            #[test]
            fn first_memo_can_be_empty_or_full_at_runtime(
                memo in memo_data(), count in 1u8..=8
            ) {
                let code = submit_program(&variable_records(&memo));
                check_replay(&code, count, 0, &memo);
                check_replay(&code, count, memo.len() as u16, &memo);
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

