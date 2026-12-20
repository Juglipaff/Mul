mod runtime {
    include!("common/runtime.rs");
    include!("common/observe.rs");

    pub const RESPONDER: [u8; 20] = [0x88;20];

    pub fn execute_reply(program: &[u8], value: u64, reply: &[u8], success: bool) -> Outcome {
        let mut db = snapshot();
        let [hi,lo] = u16::try_from(reply.len()).unwrap().to_be_bytes();
        let mut status = vec![0x61,hi,lo,0x80,0x60,10,0x5f,0x39,0x5f,if success {0xf3} else {0xfd}];
        status.extend_from_slice(reply);
        install_bytes(&mut db,RESPONDER,status,0);
        let mut data = ethabi::short_signature("multicall", &[ParamType::Bytes]).to_vec();
        data.extend(ethabi::encode(&[Token::Bytes(program.to_vec())]));
        let result = Evm::builder().with_db(db).with_spec_id(SpecId::PRAGUE)
            .modify_tx_env(|tx| {
                tx.caller = Address::from(USER);
                tx.transact_to = TxKind::Call(Address::from(VM));
                tx.value = U256::from(value);
                tx.data = data.into();
                tx.gas_limit = 20_000_000;
            }).build().transact().unwrap().result;
        match result {
            ExecutionResult::Success { output: Output::Call(raw), .. } => {
                let result = ethabi::decode(&[ParamType::Bytes], &raw).unwrap();
                assert_eq!(ethabi::encode(&result), raw.as_ref());
                Outcome::Returned(result[0].clone().into_bytes().unwrap())
            }
            ExecutionResult::Revert { output, .. } => Outcome::Reverted(output.to_vec()),
            _ => panic!("abnormal exit {result:?}"),
        }
    }
}

use ethabi::Token;
use proptest::prelude::*;
use runtime::{Outcome, Outcome::{Returned, Reverted}, execute, execute_measured};
use revm::primitives::{SpecId, hex};

const ROW: &str = "struct Row { bytes first; uint id; bytes last; }";
const ENCODE: &str = "((bytes,uint8,bytes)[]).encode(rows)";

fn pool() -> Vec<u8> {
    (0..192).map(|i| (i * 37 + 19) as u8).collect()
}

fn wire(n: usize, width: usize) -> Vec<u8> {
    let data = pool();
    ethabi::encode(&[Token::Array((1..=n).map(|i| Token::Tuple(vec![
        Token::Bytes(data[i..i+width].to_vec()),
        Token::Uint(((i & 255) as u64).into()),
        Token::Bytes(data[7..7+width+i].to_vec()),
    ])).collect())])
}

fn frame(raw: &[u8]) -> Vec<u8> {
    [(raw.len() as u32).to_le_bytes().to_vec(), raw.to_vec()].concat()
}

mod consecutive_frames {
    use super::*;

    #[allow(dead_code)]
    mod support {
        include!("common/analysis.rs");
    }

    const BOOK: &str = r#"[{"type":"function","name":"submit","stateMutability":"nonpayable",
        "inputs":[{"name":"items","type":"tuple[]","components":[{"name":"id","type":"uint256"},
        {"name":"memo","type":"bytes"}]}],"outputs":[]}]"#;

    fn build(advance_first: bool, selector: bool, revert: bool) -> Vec<u8> {
        let push = "push(items,Item(i+seed,slice(data,seed+i,width)));";
        let update = if advance_first { format!("i=i+1;{push}") } else { format!("{push}i=i+1;") };
        let exit = if revert { "revert" } else { "halt" };
        let request = if selector { "book.submit(Item[]).encode(items)" } else { REQUEST };
        let source = format!("import book from 'Book.json';{ITEMS}
            bytes data=0x{};uint n=callvalue() & 255;
            uint width=(callvalue() >> 8) & 255;uint seed=callvalue() >> 16;
            Item[] items=Item[]();uint i=0;
            while{{if(i==n){{break;}}{update}}}{exit} {request};", hex::encode(pool()));
        mulc::codegen::generate_typed(&support::checked(&source, &[("Book.json",BOOK)])).unwrap()
    }

    fn expected(n: usize, width: usize, seed: u128, advance: bool, selector: bool, revert: bool) -> Outcome {
        let data = pool();
        let mut rows = Vec::new();
        for i in 0..n {
            let Ok(id) = usize::try_from(seed + i as u128 + u128::from(advance)) else {
                return Reverted(vec![]);
            };
            let Some(payload) = data.get(id..id.saturating_add(width)) else { return Reverted(vec![]) };
            rows.push(Token::Tuple(vec![Token::Uint(id.into()),Token::Bytes(payload.to_vec())]));
        }
        let mut raw = Vec::new();
        if selector {
            use ethabi::ParamType::{Array,Bytes,Tuple,Uint};
            raw.extend(ethabi::short_signature("submit",&[Array(Box::new(Tuple(vec![Uint(256),Bytes])))]));
        }
        raw.extend(ethabi::encode(&[Token::Array(rows)]));
        if revert { Reverted(frame(&raw)) } else { Returned(frame(&raw)) }
    }

    #[test]
    fn empty_rows_keep_the_last_inclusive_slice_position_and_skip_unused_bounds() {
        for advance in [false,true] {
            for (selector, revert) in [(false,false),(true,true)] {
                let program = build(advance,selector,revert);
                for (n,width,seed) in [(0,255,1u128<<80),(1,0,192),(1,0,193),(4,0,189),
                    (4,0,190),(1,1,191),(4,31,158),(4,32,157),(4,33,156),(2,0,1u128<<80)] {
                    let actual = execute(&program,value(n,width) | (seed<<16));
                    assert_eq!(actual,expected(n,width,seed,advance,selector,revert),
                        "n={n}, width={width}, seed={seed}, advance={advance}, selector={selector}");
                }
            }
        }
    }

    #[test]
    fn skipped_exits_preconditions_and_narrow_fields_keep_their_checks() {
        let data = (0..320).map(|i| i as u8).collect::<Vec<_>>();
        let build = |before: &str, exit: &str| {
            mulc::compile(&format!("{ITEMS}{before} bytes data=0x{};uint n=callvalue() & 255;
                uint width=(callvalue() >> 8) & 255;uint seed=callvalue() >> 16;
                Item[] items=Item[]();uint i=0;
                while{{if(i==n){{break;}}push(items,Item(i+seed,slice(data,seed+i,width)));i=i+1;}}
                {exit}",hex::encode(&data))).unwrap()
        };
        let conditional = build("",&format!("if(n==1){{halt {REQUEST};}}"));
        assert_eq!(execute(&conditional,0),Returned(vec![]));
        assert_eq!(execute(&conditional,4),Returned(vec![]));
        assert_eq!(execute(&conditional,1),expected(1,0,0,false,false,false));
        let checked = build("uint x=1/callvalue();",&format!("halt {REQUEST};"));
        assert_eq!(execute(&checked,0),Reverted(vec![]));
        let narrow = build("","halt ((uint8,bytes)[]).encode(items);");
        assert_eq!(execute(&narrow,2 | (255 << 16)),Reverted(vec![]));
        let full = build("",&format!("halt {REQUEST};"));
        let rows = (64u64..319).map(|id| Token::Tuple(vec![
            Token::Uint(id.into()),Token::Bytes(vec![]),
        ])).collect();
        let raw = ethabi::encode(&[Token::Array(rows)]);
        assert_eq!(execute(&full,255 | (64 << 16)),Returned(frame(&raw)));
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 24, failure_persistence: None, ..Default::default() })]
        #[test]
        fn consecutive_slice_frames_keep_row_offsets_and_padding(
            n in 0usize..17, width in prop_oneof![Just(0usize),0usize..=129],
            seed in 0u128..=200, advance in any::<bool>(), selector in any::<bool>(), revert in any::<bool>()
        ) {
            let program = build(advance,selector,revert);
            let actual = execute(&program,value(n,width) | (seed<<16));
            prop_assert_eq!(actual,expected(n,width,seed,advance,selector,revert));
        }
    }
}

fn build(exit: &str) -> Vec<u8> {
    mulc::compile(&format!("{ROW} bytes pool=0x{};
        uint n=callvalue() & 255; uint width=callvalue() >> 8;
        Row[] rows=Row[](); uint i=0;
        while {{ if(i==n){{break;}} i=i+1;
            push(rows,Row(slice(pool,i,width),i & 255,slice(pool,7,width+i)));
        }} {exit}", hex::encode(pool()))).unwrap()
}

fn filtered(branch: bool, exit: &str) -> Vec<u8> {
    let append = "push(rows,Row(slice(pool,k,width),k & 255,slice(pool,7,width+k)));";
    let body = if branch {
        format!("if((i & 1)==0){{{append}}}")
    } else {
        format!("if((i & 1)!=0){{continue;}}{append}")
    };
    mulc::compile(&format!("{ROW} bytes pool=0x{};
        uint n=callvalue() & 255; uint width=callvalue() >> 8;
        Row[] rows=Row[](); uint i=0;
        while {{ if(i==n){{break;}} i=i+1; uint k=i/2; {body} }} {exit}",
        hex::encode(pool()))).unwrap()
}

fn reader(raw: &[u8], exit: &str) -> Vec<u8> {
    mulc::compile(&format!("{ROW}
        (bool ok,bytes raw)=call(0x{},0,0x{}); if(!ok){{revert 'echo';}}
        Row[] rows=((bytes,uint8,bytes)[]).decode(raw); {exit}",
        hex::encode(runtime::ECHO), hex::encode(raw))).unwrap()
}

fn cost(code: &[u8], value: u128, expected: Outcome) -> u64 {
    assert_eq!(execute(code, value), expected, "Prague outcome");
    let (outcome, gas) = runtime::execute_measured_on(SpecId::CANCUN, code, value, 20_000_000);
    assert_eq!(outcome, expected, "Cancun outcome");
    gas
}

fn value(n: usize, width: usize) -> u128 {
    (width * 256 + n) as u128
}

#[test]
fn repeated_consumers_share_one_encoding_and_preserve_revert_data() {
    let stored = build(&format!("bytes packed={ENCODE}; if(len(packed)>0){{halt packed;}} revert;"));
    let repeated = build(&format!("bytes packed={ENCODE}; if(len(packed)>0){{halt {ENCODE};}} revert;"));
    let reject = build(&format!("revert {ENCODE};"));
    for (n, width) in [(0,0),(1,32),(8,31),(12,65)] {
        let expected = frame(&wire(n,width));
        let arg = value(n,width);
        let base = cost(&stored,arg,Returned(expected.clone()));
        let actual = cost(&repeated,arg,Returned(expected.clone()));
        let reverted = cost(&reject,arg,Reverted(expected));
        eprintln!("rows={n} stored={base} repeated={actual} revert={reverted}");
        assert!(actual <= base + 100_000);
        assert!(reverted <= base + 100_000);
    }
}

#[test]
fn packing_two_slices_scales_with_the_number_of_tails() {
    let code = build(&format!("halt {ENCODE};"));
    for width in [0,31,32,65] {
        let measure = |n| cost(&code,value(n,width),Returned(frame(&wire(n,width))));
        let empty = measure(0);
        let full = measure(12);
        eprintln!("width={width} empty={empty} full={full}");
        assert!(full <= empty + 12 * 300_000);
    }
}

#[test]
fn validation_and_forwarding_share_work_without_materializing_rows() {
    for n in [0,1,12] {
        let raw = wire(n,33);
        let measure = |exit: &str| cost(&reader(&raw,exit),0,Returned(frame(&raw)));
        let validate = measure("halt raw;");
        let forward = measure(&format!("halt {ENCODE};"));
        eprintln!("rows={n} validate={validate} forward={forward}");
        assert!(forward <= validate + 100_000);
        assert!(validate <= 250_000 + n as u64 * 260_000);
    }
}

#[test]
fn invalid_unselected_tail_and_narrow_field_revert_before_projection() {
    let raw = wire(2,1);
    let second = 64 + 64 + 96 + 64 + 64;
    for byte in [second+31,second+62,second+95,second+159,second+223] {
        let mut bad = raw.clone();
        bad[byte] ^= 1;
        assert_eq!(execute(&reader(&bad,"halt rows[0].id;"),0),Reverted(vec![]));
    }
}

#[test]
fn bounds_failures_and_narrow_overflow_are_preserved() {
    assert_eq!(execute(&build(&format!("halt {ENCODE};")),value(2,184)),Reverted(vec![]));
    let code = mulc::compile(&format!("{ROW} bytes b=0x1234; uint n=2; Row[] rows=Row[](); uint i=0;
        while {{ if(i==n){{break;}} i=i+1; push(rows,Row(slice(b,0,i),callvalue()+i,slice(b,0,i))); }}
        halt {ENCODE};")).unwrap();
    assert_eq!(execute(&code,254),Reverted(vec![]));
}

#[test]
fn nested_and_fixed_arrays_preserve_tail_bases_and_reject_late_corruption() {
    let row = |id: u64| Token::Tuple(vec![
        Token::Bytes(vec![1;33]), Token::Uint(id.into()), Token::Bytes(vec![id as u8;7]),
    ]);
    let rows = vec![row(3),row(7)];
    for (shape, token, access) in [
        ("[2]",Token::FixedArray(rows.clone()),"xs[callvalue()]"),
        ("[][]",Token::Array(vec![Token::Array(vec![]),Token::Array(rows)]),"xs[1][callvalue()]"),
    ] {
        let mut raw = ethabi::encode(&[token]);
        let source = |data: &[u8]| mulc::compile(&format!("{ROW}
            (bool ok,bytes input)=call(0x{},0,0x{}); if(!ok){{revert 'echo';}}
            Row{shape} xs=((bytes,uint8,bytes){shape}).decode(input);
            halt {access}.last;",hex::encode(runtime::ECHO),hex::encode(data))).unwrap();
        let code = source(&raw);
        assert_eq!(execute(&code,0),Returned(frame(&[3;7])));
        assert_eq!(execute(&code,1),Returned(frame(&[7;7])));
        assert_eq!(execute(&code,2),Reverted(vec![]));
        *raw.last_mut().unwrap() = 1;
        assert_eq!(execute(&source(&raw),0),Reverted(vec![]));
    }
}

#[test]
fn mutation_between_encodes_never_reuses_stale_bytes() {
    let code = build(&format!("bytes snapshot={ENCODE}; rows[0].id=250;
        if(callvalue()==1){{halt snapshot;}} halt {ENCODE};"));
    assert_eq!(execute(&code,1),Returned(frame(&wire(1,0))));
    let mut changed = wire(1,1);
    changed[96+63] = 250;
    assert_eq!(execute(&code,value(1,1)),Returned(frame(&changed)));
}

#[test]
fn filtered_rows_pay_for_selection_and_offsets_only_once() {
    let exit = format!("halt {ENCODE};");
    let counted = build(&exit);
    let branch = filtered(true,&exit);
    let skip = filtered(false,&exit);
    for width in [0,1,30,31,32,33,63,64,65] {
        for scanned in [0,1,2,5,16,25] {
            let kept = scanned/2;
            let expected = frame(&wire(kept,width));
            let direct = cost(&counted,value(kept,width),Returned(expected.clone()));
            let left = cost(&branch,value(scanned,width),Returned(expected.clone()));
            let right = cost(&skip,value(scanned,width),Returned(expected));
            eprintln!("width={width} scanned={scanned} kept={kept} counted={direct} branch={left} continue={right}");
            let overhead = 150_000 + scanned as u64 * 60_000 + kept as u64 * 60_000;
            assert!(left <= direct + overhead && right <= direct + overhead);
            assert!(left.abs_diff(right) <= 100_000 + scanned as u64 * 20_000);
        }
    }
}

#[test]
fn skipped_rows_do_not_evaluate_invalid_slices_but_late_selected_failures_revert() {
    for branch in [false,true] {
        let code = filtered(branch,&format!("bytes packed={ENCODE}; halt packed;"));
        assert_eq!(execute(&code,value(1,255)),Returned(frame(&wire(0,0))));
        assert_eq!(execute(&code,value(3,184)),Returned(frame(&wire(1,184))));
        assert_eq!(execute(&code,value(4,184)),Reverted(vec![]));
        assert_eq!(execute(&code,value(16,178)),Reverted(vec![]));
    }
}

fn late_decode(raw: &[u8], shape: &str, index: &str, revert: bool) {
    let counter = hex::encode(runtime::COUNTER);
    let echo = hex::encode(runtime::ECHO);
    let input = hex::encode(raw);
    let code = mulc::compile(&format!("{ROW}
        (bool paid,bytes note)=call(0x{counter},1,0xab); if(!paid){{revert 'pay';}}
        (bool ok,bytes reply)=call(0x{echo},0,0x{input}); if(!ok){{revert 'echo';}}
        Row{shape} rows=((bytes,uint8,bytes){shape}).decode(reply);
        halt {index}.id;")).unwrap();
    let case = serde_json::json!({
        "value": 7, "calls": [[counter,1,"ab"],[echo,0,input]], "revert":revert,
        "payload": if revert { String::new() } else { hex::encode(ethabi::encode(&[Token::Uint(1u64.into())])) }
    });
    assert_eq!(runtime::observe(&code,7).0,runtime::model(&case));
}

#[test]
fn malformed_final_record_rolls_back_prior_transfer_write_and_log() {
    let pair = vec![Token::Tuple(vec![Token::Bytes(vec![]),Token::Uint(1u64.into()),Token::Bytes(vec![1])]),
        Token::Tuple(vec![Token::Bytes(vec![2;33]),Token::Uint(2u64.into()),Token::Bytes(vec![3;31])])];
    for (shape,token,index) in [
        ("[]",Token::Array(pair.clone()),"rows[0]"),
        ("[2]",Token::FixedArray(pair.clone()),"rows[0]"),
        ("[][]",Token::Array(vec![Token::Array(vec![]),Token::Array(pair)]),"rows[1][0]"),
    ] {
        let raw = ethabi::encode(&[token]);
        late_decode(&raw,shape,index,false);
        let mut dirty = raw.clone();
        *dirty.last_mut().unwrap() = 7;
        late_decode(&dirty,shape,index,true);
        late_decode(&raw[..raw.len()-1],shape,index,true);
        late_decode(&[raw,vec![0;32]].concat(),shape,index,true);
    }
}

#[test]
fn unselected_tail_growth_does_not_require_materializing_projected_payloads() {
    let mut inputs = Vec::new();
    for width in [0,31,32,33,1025] {
        let rows = (1..=5u64).map(|id| Token::Tuple(vec![
            Token::Bytes(vec![0xab;width]),Token::Uint(id.into()),Token::Bytes(vec![id as u8;7]),
        ])).collect();
        inputs.push(ethabi::encode(&[Token::Array(rows)]));
    }
    let mut init = format!("{ROW}bytes input=0x{};",hex::encode(&inputs[0]));
    for (i,raw) in inputs.iter().enumerate().skip(1) {
        init.push_str(&format!("if((callvalue() & 255)=={i}){{input=0x{};}}",hex::encode(raw)));
    }
    let code = |exit: &str| mulc::compile(&format!("{init}
        (bool ok,bytes reply)=call(0x{},0,input);if(!ok){{revert;}}
        Row[] rows=((bytes,uint8,bytes)[]).decode(reply);{exit}",hex::encode(runtime::ECHO))).unwrap();
    let project = code("halt rows[callvalue() >> 8].id;");
    let control = code("halt (callvalue() >> 8)+1;");
    for pick in [0u128,2,4] {
        for variant in 0..inputs.len() {
            let arg = (pick << 8) + variant as u128;
            let expected = ethabi::encode(&[Token::Uint((pick+1).into())]);
            let base = cost(&control,arg,Returned(expected.clone()));
            let actual = cost(&project,arg,Returned(expected));
            assert!(actual <= base + 100_000,"pick={pick} variant={variant} {actual} vs {base}");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(20))]

    #[test]
    fn signed_narrow_fields_keep_canonical_extension_across_dynamic_tails(
        amount in any::<i8>(), width in 0usize..=65, corrupt in 0usize..31,
    ) {
        let mut signed = [if amount < 0 { 255 } else { 0 }; 32];
        signed[31] = amount as u8;
        let id = ethabi::ethereum_types::U256::from_big_endian(&signed);
        let raw = ethabi::encode(&[Token::Array(vec![Token::Tuple(vec![
            Token::Bytes(vec![0x31; width]), Token::Int(id), Token::Bytes(vec![0xaa; 33])
        ])])]);
        let mut dirty = raw.clone();
        dirty[96 + 32 + corrupt] ^= 1;
        let src = format!("struct Item {{bytes before;sint amount;bytes after;}}
            bytes data=0x{};if(callvalue()!=0){{data=0x{};}}
            (bool ok,bytes reply)=call(0x{},0,data);if(!ok){{revert 'call';}}
            Item[] items=((bytes,int8,bytes)[]).decode(reply);
            halt ((bytes,int8,bytes)[]).encode(items);",
            hex::encode(&raw),hex::encode(dirty),hex::encode(runtime::ECHO));
        let code = mulc::compile(&src).unwrap();
        prop_assert_eq!(execute(&code,0),Returned(frame(&raw)));
        prop_assert_eq!(execute(&code,1),Reverted(vec![]));
    }

    #[test]
    fn snapshot_and_repacked_rows_diverge_only_at_the_edited_word(
        count in 1usize..=8, width in 0usize..=65, pick in any::<usize>(),
    ) {
        let i = pick % count;
        let code = build(&format!("bytes saved={ENCODE}; rows[{i}].id=250; halt concat(saved,{ENCODE});"));
        let raw = wire(count,width);
        let offset = 64 + i*32;
        let relative = u32::from_be_bytes(raw[offset+28..offset+32].try_into().unwrap()) as usize;
        let mut edited = raw.clone();
        edited[64+relative+63] = 250;
        let expected = frame(&[raw,edited].concat());
        prop_assert_eq!(execute(&code,value(count,width)),Returned(expected));
    }

    #[test]
    fn direct_and_stored_two_tail_requests_deliver_identical_exact_calldata(
        n in 0usize..=10, width in 0usize..=96,
    ) {
        let echo = hex::encode(runtime::ECHO);
        let raw = wire(n,width);
        let arg = value(n,width) as u64;
        let case = serde_json::json!({
            "value":arg, "calls":[[echo,0,hex::encode(&raw)]],
            "revert":false,"payload":hex::encode(frame(&raw)),
        });
        let invoke = |data: &str| format!("(bool ok,bytes reply)=call(0x{echo},0,{data});
            if(!ok){{revert;}}halt reply;");
        let direct = build(&invoke(ENCODE));
        let stored = build(&format!("bytes payload={ENCODE};{}",invoke("payload")));
        let (a,gas) = runtime::observe(&direct,arg);
        let (b,other) = runtime::observe(&stored,arg);
        prop_assert_eq!(a,runtime::model(&case));
        prop_assert_eq!(b,runtime::model(&case));
        prop_assert!(gas.abs_diff(other) <= 100_000);
    }

    #[test]
    fn independently_varying_tails_validate_unselected_offsets(
        left in 0usize..=97, right in 0usize..=129, field in 0usize..=2, bit in 0u8..8,
    ) {
        let first = Token::Tuple(vec![Token::Bytes(vec![7;left]),Token::Uint(1u64.into()),Token::Bytes(vec![3;right])]);
        let second = Token::Tuple(vec![Token::Bytes(vec![5;right]),Token::Uint(2u64.into()),Token::Bytes(vec![9;left])]);
        let mut raw = ethabi::encode(&[Token::Array(vec![first,second])]);
        let selected = "halt rows[0].last;";
        prop_assert_eq!(execute(&reader(&raw,selected),0),Returned(frame(&vec![3;right])));
        let second_head = 128 + 96 + 64 + left.next_multiple_of(32) + right.next_multiple_of(32);
        raw[second_head + field*32 + 30] ^= 1 << bit;
        prop_assert_eq!(execute(&reader(&raw,selected),0),Reverted(vec![]));
    }

    #[test]
    fn filtered_nonterminal_encodings_preserve_exact_tail_offsets(
        scanned in 0usize..=25, width in 0usize..=129, branch in any::<bool>(),
    ) {
        let code = filtered(branch,&format!("bytes packed={ENCODE}; revert packed;"));
        let expected = frame(&wire(scanned/2,width));
        prop_assert_eq!(execute(&code,value(scanned,width)),Reverted(expected));
    }

    #[test]
    fn independent_lengths_aliases_and_round_trips(n in 1usize..=12, width in 0usize..=96, pick in any::<usize>()) {
        let raw = wire(n,width);
        let code = build(&format!("halt {ENCODE};"));
        prop_assert_eq!(execute(&code,value(n,width)),Returned(frame(&raw)));
        let index = pick % n;
        let view = reader(&raw,"Row[] alias=rows; halt alias[callvalue()].last;");
        prop_assert_eq!(execute(&view,index as u128),Returned(frame(&pool()[7..8+width+index])));
        let forward = reader(&raw,&format!("halt {ENCODE};"));
        prop_assert_eq!(execute(&forward,0),Returned(frame(&raw)));
    }
}

fn calldata_tokens(code: &[u8]) -> u64 {
    let mut input = ethabi::short_signature("multicall", &[ethabi::ParamType::Bytes]).to_vec();
    input.extend(ethabi::encode(&[Token::Bytes(code.to_vec())]));
    input.iter().map(|&byte| if byte == 0 { 1 } else { 4 }).sum()
}

fn execution(code: &[u8], cancun_gas: u64) -> i128 {
    let intrinsic = 21_000 + 4 * calldata_tokens(code);
    i128::from(cancun_gas.checked_sub(intrinsic).expect("gas below Cancun intrinsic cost"))
}

fn measured(code: &[u8], arg: u128, output: Outcome) -> i128 {
    execution(code,cost(code,arg,output))
}

#[test]
fn execution_is_measurable_below_the_prague_calldata_floor() {
    let data = vec![0xff; 4096];
    let code = mulc::compile(&format!("halt 0x{};", hex::encode(&data))).unwrap();
    let expected = Returned(frame(&data));
    let (outcome, prague) = execute_measured(&code, 0, 20_000_000);
    assert_eq!(outcome, expected);
    let tokens = calldata_tokens(&code);
    assert_eq!(prague, 21_000 + 10 * tokens);
    let gas = measured(&code, 0, expected);
    assert!(gas > 0 && gas < i128::from(6 * tokens));
}

#[derive(Clone,Copy,Debug)]
struct Replay {
    count: usize,
    width: usize,
    seed: usize,
    trim: usize,
}

impl Replay {
    fn value(self) -> u64 {
        (self.count | (self.width << 8) | (self.seed << 24) | (self.trim << 32)) as u64
    }

    fn wire(self) -> Vec<u8> {
        let pool = replay_pool();
        let rows = (1..=self.count).map(|i| {
            let start = self.seed+i;
            let len = self.width - (self.trim*i)%(self.width+1);
            Token::Tuple(vec![Token::Uint((start as u64).into()),Token::Bytes(pool[start..start+len].to_vec())])
        }).collect();
        ethabi::encode(&[Token::Array(rows)])
    }
}

fn replay_pool() -> Vec<u8> {
    (0..576).map(|i| (i*73+19) as u8).collect()
}

const ITEMS: &str = "struct Item {uint id; bytes memo;}";
const REQUEST: &str = "(Item[]).encode(items)";

fn replay_builder(exit: &str) -> Vec<u8> {
    builder_with_cut(exit, "(trim*i)%(width+1)")
}

fn builder_with_cut(exit: &str, cut: &str) -> Vec<u8> {
    mulc::compile(&format!("{ITEMS}
        bytes data=0x{}; uint n=callvalue() & 255; uint width=(callvalue() >> 8) & 65535;
        uint seed=(callvalue() >> 24) & 255; uint trim=callvalue() >> 32;
        Item[] items=Item[](); uint i=0;
        while {{ if(i==n){{break;}} i=i+1;
            uint cut={cut};
            push(items,Item(seed+i,slice(data,seed+i,width-cut)));
        }} {exit}",hex::encode(replay_pool()))).unwrap()
}

fn uniform_builder() -> Vec<u8> {
    mulc::compile(&format!("{ITEMS}
        bytes data=0x{}; uint n=callvalue() & 255; uint width=(callvalue() >> 8) & 65535;
        uint seed=(callvalue() >> 24) & 255;
        Item[] items=Item[](); uint i=0;
        while {{ if(i==n){{break;}} i=i+1;
            push(items,Item(seed+i,slice(data,seed+i,width)));
        }} halt {REQUEST};",hex::encode(replay_pool()))).unwrap()
}

fn independent_start_builder(with_cut: bool) -> Vec<u8> {
    let (prepare, length) = if with_cut {
        ("uint cut=trim;", "width-cut")
    } else {
        ("", "width")
    };
    mulc::compile(&format!("{ITEMS}
        bytes data=0x{}; uint n=callvalue() & 255; uint width=(callvalue() >> 8) & 65535;
        uint seed=(callvalue() >> 24) & 255; uint start=(callvalue() >> 24)%256;
        uint trim=callvalue() >> 32;
        Item[] items=Item[](); uint i=0;
        while {{ if(i==n){{break;}} i=i+1;
            {prepare}
            push(items,Item(seed+i,slice(data,start+i,{length})));
        }} halt {REQUEST};",hex::encode(replay_pool()))).unwrap()
}

struct Encoder {
    ragged: Vec<u8>,
    uniform: Vec<u8>,
    constant_cut: Vec<u8>,
    prepared: Vec<u8>,
    direct: Vec<u8>,
}

impl Encoder {
    fn new() -> Self {
        let exit = format!("halt {REQUEST};");
        Self {
            ragged: replay_builder(&exit),
            uniform: uniform_builder(),
            constant_cut: builder_with_cut(&exit, "trim"),
            prepared: independent_start_builder(true),
            direct: independent_start_builder(false),
        }
    }

    fn measure(&self, s: Replay) -> (i128,i128) {
        let run = |code: &[u8], input: Replay| {
            measured(code,input.value().into(),Returned(frame(&input.wire())))
        };
        let fixed = Replay { trim:0, ..s };
        let empty = Replay { count:0, ..fixed };
        let marginal = |code: &[u8]| run(code,fixed) - run(code,empty);
        let uniform = marginal(&self.uniform);
        let constant = marginal(&self.constant_cut);
        let prepared = marginal(&self.prepared);
        let direct = marginal(&self.direct);
        let setup = run(&self.ragged,Replay { count:0, ..s });
        let total = run(&self.ragged,s);
        let zero_trim = if s.trim == 0 { total - setup } else { marginal(&self.ragged) };
        let trim_work = zero_trim - constant;
        let width_work = prepared - direct;
        let packing = total - setup - trim_work - width_work;
        let strategy_delta = direct - uniform;
        eprintln!("{s:?} execution={total} setup={setup} trim_work={trim_work} width_work={width_work} strategy_delta={strategy_delta} uniform={uniform} packing={packing}");
        (total,packing)
    }
}

fn tail_encoder(left: &str, selection: &str, exit: &str) -> Vec<u8> {
    mulc::compile(&format!("{ROW} bytes data=0x{};
        uint n=callvalue() & 255; uint a=(callvalue() >> 8) & 255;
        uint b=(callvalue() >> 16) & 255;
        Row[] rows=Row[](); uint i=0;
        while {{ if(i==n){{break;}} i=i+1; {selection}
            push(rows,Row(slice(data,i,{left}),i & 255,slice(data,7,b+i)));
        }} {exit}",hex::encode(pool()))).unwrap()
}

fn tail_argument(n: usize, a: usize, b: usize) -> u128 {
    (n | (a << 8) | (b << 16)) as u128
}

fn tail_result(n: usize, b: usize, left: impl Fn(usize) -> usize, even: bool) -> Outcome {
    let data = pool();
    let mut rows = Vec::new();
    for i in 1..=n {
        if even && i % 2 != 0 { continue; }
        let Some(first) = data.get(i..i+left(i)) else { return Reverted(vec![]) };
        let Some(last) = data.get(7..7+b+i) else { return Reverted(vec![]) };
        rows.push(Token::Tuple(vec![
            Token::Bytes(first.to_vec()), Token::Uint((i as u64).into()), Token::Bytes(last.to_vec()),
        ]));
    }
    Returned(frame(&ethabi::encode(&[Token::Array(rows)])))
}

#[test]
fn independent_tail_widths_preserve_padding_and_late_bounds_checks() {
    let code = tail_encoder("a", "", &format!("halt {ENCODE};"));
    let reject = tail_encoder("a", "", &format!("revert {ENCODE};"));
    for (n,a,b) in [(0,255,255),(1,191,184),(2,191,0),(2,0,184),(8,184,177),
                    (8,185,0),(8,0,178),(8,0,0),(8,31,32),(8,32,63),(8,33,64),(8,65,31)] {
        let arg = tail_argument(n,a,b);
        let expected = tail_result(n,b,|_| a,false);
        assert_eq!(execute(&code,arg),expected,"n={n} a={a} b={b}");
        let payload = match expected { Returned(bytes) | Reverted(bytes) => bytes };
        assert_eq!(execute(&reject,arg),Reverted(payload),"n={n} a={a} b={b}");
    }
}

#[test]
fn changing_first_tail_recomputes_offsets_only_for_selected_rows() {
    let code = tail_encoder("a", "a=a+1; if((i & 1)!=0){continue;}", &format!("halt {ENCODE};"));
    for (n,a,b) in [(1,255,255),(3,188,183),(4,188,183),(4,31,0),(8,61,32),(8,0,64)] {
        assert_eq!(execute(&code,tail_argument(n,a,b)),tail_result(n,b,|i| a+i,true));
    }
}

fn cut_program(declaration: &str, length: &str) -> Vec<u8> {
    mulc::compile(&format!("{ITEMS} bytes data=0x{};
        uint n=callvalue() & 255; uint width=(callvalue() >> 8) & 65535;
        uint seed=(callvalue() >> 24) & 255; uint trim=callvalue() >> 32;
        Item[] items=Item[](); uint i=0;
        while {{ if(i==n){{break;}} i=i+1; {declaration}
            push(items,Item(seed+i,slice(data,seed+i,{length})));
        }} halt {REQUEST};",hex::encode(replay_pool()))).unwrap()
}

fn cut_costs(named: &[u8], inline: &[u8], s: Replay, expected: &[u8]) -> (i128,i128) {
    let run = |code: &[u8]| measured(code,s.value().into(),Returned(frame(expected)));
    (run(named),run(inline))
}

#[test]
fn single_use_width_has_no_recurring_temporary_charge() {
    let mut excess = Vec::new();
    for (cut, length, varying) in [
        ("trim","width-trim",false),
        ("(trim*i)%(width+1)","width-((trim*i)%(width+1))",true),
    ] {
        let named = builder_with_cut(&format!("halt {REQUEST};"),cut);
        let inline = cut_program("",length);
        for (width,trim) in [(0,0),(31,1),(32,0),(33,1),(65,33),(129,7)] {
            let base = Replay {count:0,width,seed:7,trim};
            let (setup,control) = cut_costs(&named,&inline,base,&base.wire());
            assert!(setup <= control + 5_000, "{cut} {base:?} setup={setup} control={control}");
            for count in [1,4,8,16] {
                let s = Replay {count,..base};
                let expected = if varying { s } else { Replay {width:width-trim,trim:0,..s} };
                let (actual,direct) = cut_costs(&named,&inline,s,&expected.wire());
                let premium = (actual-setup)-(direct-control);
                eprintln!("{cut} {s:?} named={actual} inline={direct} marginal_extra={premium}");
                if premium > 1_000 * count as i128 {
                    excess.push((cut,s,premium));
                }
            }
        }
    }
    assert!(excess.is_empty(),"single-use width exceeds 1,000 extra gas per row: {excess:?}");
}

#[test]
fn width_capture_precedes_reassignment_and_preserves_other_uses() {
    let captured = cut_program("uint cut=trim; trim=trim+1;","width-cut");
    let shared = cut_program("uint cut=trim; if(cut>width){revert;}","width-cut");
    for (count,width,trim) in [(0,0,1),(1,0,0),(2,0,0),(4,33,30),(5,33,30),(8,65,0),(1,1,2)] {
        let s = Replay {count,width,seed:3,trim};
        let data = replay_pool();
        let expected = |step: usize| {
            let mut items = Vec::new();
            for j in 0..count {
                let Some(len) = width.checked_sub(trim+j*step) else { return Reverted(vec![]) };
                let start = s.seed+j+1;
                items.push(Token::Tuple(vec![
                    Token::Uint((start as u64).into()),Token::Bytes(data[start..start+len].to_vec()),
                ]));
            }
            Returned(frame(&ethabi::encode(&[Token::Array(items)])))
        };
        assert_eq!(execute(&captured,s.value().into()),expected(1),"{s:?}");
        assert_eq!(execute(&shared,s.value().into()),expected(0),"{s:?}");
    }
}

#[test]
fn failing_temporary_cannot_move_past_an_early_exit() {
    let code = cut_program("uint cut=1%trim; if(i==1){halt i;}","width-cut");
    for (count,trim) in [(0,0),(1,0),(2,1)] {
        let s = Replay {count,width:1,seed:1,trim};
        let expected = if count == 0 { Returned(frame(&s.wire())) }
            else if trim == 0 { Reverted(vec![]) }
            else { Returned(ethabi::encode(&[Token::Uint(1u64.into())])) };
        assert_eq!(execute(&code,s.value().into()),expected);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn runtime_offsets_follow_each_width_and_each_selected_row(
        n in 0usize..=16, a in 0usize..=200, b in 0usize..=192,
    ) {
        let exit = format!("halt {ENCODE};");
        let fixed = tail_encoder("a","",&exit);
        let varying = tail_encoder("a+i","",&exit);
        let selected = tail_encoder("a","if((i & 1)!=0){continue;}",&exit);
        for (x,y) in [(a,b),(b%96,a%96)] {
            let arg = tail_argument(n,x,y);
            prop_assert_eq!(execute(&fixed,arg),tail_result(n,y,|_| x,false));
            prop_assert_eq!(execute(&varying,arg),tail_result(n,y,|i| x+i,false));
            prop_assert_eq!(execute(&selected,arg),tail_result(n,y,|_| x,true));
        }
    }

    #[test]
    fn temporary_and_inline_cuts_match_independent_runtime_rows(
        count in 1usize..=12, width in 0usize..=192, seed in 0usize..=255, trim in 0usize..=255,
    ) {
        let named = replay_builder(&format!("halt {REQUEST};"));
        let direct = cut_program("","width-((trim*i)%(width+1))");
        for t in [trim,trim ^ 255] {
            let s = Replay {count,width,seed,trim:t};
            let (actual,inline) = cut_costs(&named,&direct,s,&s.wire());
            prop_assert!(actual <= inline + 5_000 + 1_000 * count as i128,
                "{:?} named={} inline={}",s,actual,inline);
        }
    }
}

#[test]
fn non_wrapping_trim_matches_linear_lengths_at_padding_boundaries() {
    let exit = format!("halt {REQUEST};");
    let full = replay_builder(&exit);
    let linear = builder_with_cut(&exit, "trim*i");
    for width in [31,32,33,65,129] {
        for count in [0,1,4,8] {
            for trim in [0,1,3] {
                let input = Replay { count, width, seed: 7, trim };
                let empty = Replay { count: 0, ..input };
                let marginal = |code: &[u8]| {
                    let run = |s: Replay| measured(code,s.value().into(),Returned(frame(&s.wire())));
                    run(input) - run(empty)
                };
                let wrapped = marginal(&full);
                let simple = marginal(&linear);
                eprintln!("{input:?} marginal={wrapped} linear={simple} modulo_delta={}",wrapped-simple);
                if count == 0 {
                    assert_eq!((wrapped,simple),(0,0));
                } else {
                    assert!(wrapped > 0 && simple > 0, "{input:?}");
                }
            }
        }
    }
}

fn runtime_frames(cases: &[Replay]) -> String {
    let mut init = format!("{ITEMS}bytes data=0x{};",hex::encode(cases[0].wire()));
    for (i,s) in cases.iter().enumerate().skip(1) {
        init.push_str(&format!("if((callvalue() & 255)=={i}){{data=0x{};}}",hex::encode(s.wire())));
    }
    init
}

#[test]
fn empty_tails_and_padding_edges_use_one_runtime_encoder() {
    let encoder = Encoder::new();
    let mut cases = vec![];
    for n in [0,1,2,4,8,16] { cases.push((n,0)); }
    for width in [1,31,32,33,63,64,65,257] { cases.push((4,width)); }
    for (count,width) in cases {
        let s = Replay {count,width,seed:count+width%7,trim:0};
        let (_,packing) = encoder.measure(s);
        assert!(packing <= 180_000 * count as i128 + 20 * s.wire().len() as i128,"{s:?} packing={packing}");
    }
}

#[test]
fn runtime_hash_and_both_call_forms_match_prebuilt_inputs() {
    use sha3::{Digest,Keccak256};
    let cases = [
        Replay {count:0,width:0,seed:1,trim:0},Replay {count:4,width:33,seed:3,trim:0},
        Replay {count:5,width:31,seed:8,trim:0},Replay {count:5,width:31,seed:9,trim:0},
        Replay {count:8,width:65,seed:13,trim:7},
    ];
    let mut init = format!("bytes data=0x{};",hex::encode(cases[0].wire()));
    for s in cases.iter().skip(1) {
        init.push_str(&format!("if(callvalue()=={}){{data=0x{};}}",s.value(),hex::encode(s.wire())));
    }
    let echo = hex::encode(runtime::ECHO);
    let call = |input: &str| format!("(bool ok,bytes reply)=call(0x{echo},0,{input});if(!ok){{revert;}}halt reply;");
    let direct = replay_builder(&call(REQUEST));
    let local = replay_builder(&format!("bytes packed={REQUEST};{}",call("packed")));
    let hashed = replay_builder(&format!("halt uint(keccak({REQUEST}));"));
    let encoder = Encoder::new();
    let pre_return = mulc::compile(&format!("{init}halt data;")).unwrap();
    let pre_hash = mulc::compile(&format!("{init}halt uint(keccak(data));")).unwrap();
    let pre_call = mulc::compile(&format!("{init}{}",call("data"))).unwrap();
    for s in cases {
        let raw = s.wire();
        let digest = Keccak256::digest(&raw).to_vec();
        let arg = s.value();
        let cap = 160_000 + 180_000*s.count as i128 + 20*raw.len() as i128;
        let (plain,packing) = encoder.measure(s);
        let ready = measured(&pre_return,arg.into(),Returned(frame(&raw)));
        let control = measured(&pre_hash,arg.into(),Returned(digest.clone()))-ready;
        let hash = measured(&hashed,arg.into(),Returned(digest))-plain;
        assert!(packing+hash-control <= cap,"{s:?} packing={packing} hash={hash} prebuilt={control} cap={cap}");
        let observed = |code: &[u8]| {
            let expected = serde_json::json!({
                "calls":[[echo,0,hex::encode(&raw)]],"revert":false,"value":arg,
                "payload":hex::encode(frame(&raw)),
            });
            let expected = runtime::model(&expected);
            assert_eq!(runtime::observe(code, arg).0, expected, "Prague effects");
            let (result, gas) = runtime::observe_on(SpecId::CANCUN, code, arg);
            assert_eq!(result, expected, "Cancun effects");
            execution(code,gas)
        };
        let call_control = observed(&pre_call)-ready;
        for (label,code) in [("direct",&direct),("local",&local)] {
            let call = observed(code)-plain;
            assert!(packing+call-call_control <= cap,
                "{s:?} {label} packing={packing} call={call} prebuilt={call_control} cap={cap}");
        }
    }
}

fn replay_projection(cases: &[Replay]) {
    let init = format!("{}(bool ok,bytes reply)=call(0x{},0,data);if(!ok){{revert;}}",
        runtime_frames(cases),hex::encode(runtime::ECHO));
    let read = format!("{init}Item[] items=(Item[]).decode(reply);");
    let control = mulc::compile(&format!("{init}halt reply;")).unwrap();
    let validate = mulc::compile(&format!("{read}halt reply;")).unwrap();
    let encode = mulc::compile(&format!("{read}halt {REQUEST};")).unwrap();
    let pick = mulc::compile(&format!("{read}halt items[(callvalue() >> 8) & 255].id;")).unwrap();
    let base = mulc::compile(&format!("{read}halt (callvalue() >> 16)+((callvalue() >> 8) & 255)+1;")).unwrap();
    for (i,s) in cases.iter().copied().enumerate() {
        let raw = s.wire();
        let output = || Returned(frame(&raw));
        let forwarded = measured(&control,i as u128,output());
        let validated = measured(&validate,i as u128,output());
        let encoded = measured(&encode,i as u128,output());
        let cap = 130_000 + 120_000*s.count as i128 + 20*raw.len() as i128;
        assert!(validated-forwarded <= cap,"{s:?} validate={validated} forward={forwarded} cap={cap}");
        assert!(encoded-validated <= 100_000,"{s:?} reencode={encoded} validate={validated}");
        for index in [0,s.count/2,s.count-1] {
            let arg = ((s.seed<<16) | (index<<8) | i) as u128;
            let id = ethabi::encode(&[Token::Uint(((s.seed+index+1) as u64).into())]);
            let overhead = measured(&pick,arg,Returned(id.clone()))-measured(&base,arg,Returned(id));
            assert!(overhead <= 100_000,"index={index} overhead={overhead}");
        }
    }
}

#[test]
fn reencoding_and_projection_replay_changed_replies_without_recompilation() {
    replay_projection(&[
        Replay {count:1,width:0,seed:2,trim:0},Replay {count:6,width:65,seed:3,trim:0},
        Replay {count:6,width:65,seed:4,trim:0},Replay {count:8,width:257,seed:7,trim:17},
    ]);
}

#[test]
fn noncanonical_offsets_across_container_levels_never_reach_field_access() {
    let pair = vec![Token::Tuple(vec![Token::Bytes(vec![42;3]),Token::Uint(1u64.into()),Token::Bytes(vec![65;33])]),
        Token::Tuple(vec![Token::Bytes(vec![52;3]),Token::Uint(2u64.into()),Token::Bytes(vec![66;33])])];
    for (shape,token,table,index) in [
        ("[]",Token::Array(pair.clone()),64,"rows[0]"),
        ("[2]",Token::FixedArray(pair.clone()),32,"rows[0]"),
        ("[][]",Token::Array(vec![Token::Array(vec![]),Token::Array(pair)]),192,"rows[1][0]"),
    ] {
        let raw = ethabi::encode(&[token]);
        let row = table+64+256;
        let mut positions = vec![31,table+31,table+63,row+31,row+95,row+159,row+255];
        if shape == "[][]" { positions.extend([95,127,159,191]); }
        for pos in positions {
            let mut bad = raw.clone();
            bad[pos] ^= 1;
            late_decode(&bad,shape,index,true);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn ragged_rows_replay_varying_runtime_payloads(
        count in 1usize..=8, width in 0usize..=160, seed in 0usize..=254, trim in 1usize..=255,
    ) {
        static CODE: std::sync::OnceLock<Encoder> = std::sync::OnceLock::new();
        let encoder = CODE.get_or_init(Encoder::new);
        let s = Replay {count,width,seed,trim};
        let other = Replay {count:count+1,width:width+1,seed:seed+1,trim};
        for input in [s,other] {
            let (total,packing) = encoder.measure(input);
            let cap = 200_000 + input.count as i128*180_000 + input.wire().len() as i128*20;
            prop_assert!(packing <= cap,"{:?} execution={} packing={} cap={}",input,total,packing,cap);
        }
        replay_projection(&[s,other]);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn nonempty_nested_groups_use_distinct_bases_and_validate_unselected_groups(
        first in 1usize..=4, second in 1usize..=4, width in 0usize..=65,
        group in 0usize..=1, pick in any::<usize>(),
    ) {
        let records = |count: usize, seed: u8| Token::Array((0..count).map(|i| {
            Token::Tuple(vec![
                Token::Bytes(vec![seed;width+i]),
                Token::Uint(((seed as usize+i) as u64).into()),
                Token::Bytes(vec![seed+i as u8;i+1]),
            ])
        }).collect());
        let raw = ethabi::encode(&[Token::Array(vec![records(first,1),records(second,41)])]);
        let read = |data: &[u8]| mulc::compile(&format!("{ROW}
            (bool ok,bytes input)=call(0x{},0,0x{});if(!ok){{revert 'echo';}}
            Row[][] xs=((bytes,uint8,bytes)[][]).decode(input);
            halt xs[callvalue() >> 8][callvalue() & 255].last;",
            hex::encode(runtime::ECHO),hex::encode(data))).unwrap();
        let code = read(&raw);
        let other = 1-group;
        let index = pick % [first,second][other];
        let arg = ((other<<8)+index) as u128;
        let selected = vec![[1,41][other]+index as u8;index+1];
        prop_assert_eq!(execute(&code,arg),Returned(frame(&selected)));
        let offset = |at: usize| u32::from_be_bytes(raw[at+28..at+32].try_into().unwrap()) as usize;
        let table = 64 + offset(64+group*32) + 32;
        let last = table + offset(table+([first,second][group]-1)*32);
        let tail = last + offset(last+64);
        let mut padding = raw.clone();
        padding[tail+63] = 1;
        prop_assert_eq!(execute(&read(&padding),arg),Reverted(vec![]));
        let mut alias = raw.clone();
        alias.copy_within(64..96,96);
        prop_assert_eq!(execute(&read(&alias),arg),Reverted(vec![]));
    }
}

mod paired_tails {
    use super::*;
    use sha3::{Digest, Keccak256};
    use std::sync::OnceLock;

    #[derive(Clone, Copy, Debug)]
    enum Selection {
        Dense,
        Branch,
        Skip,
    }

    fn source(selection: Selection, last: &str, id: &str, exit: &str) -> String {
        let push = format!("push(rows,Row(slice(data,k,a),{id},slice(data,7,{last})));");
        let step = match selection {
            Selection::Dense => format!("uint k=i;{push}"),
            Selection::Branch => format!("uint k=i/2;if((i & 1)==0){{{push}}}"),
            Selection::Skip => format!("if((i & 1)!=0){{continue;}}uint k=i/2;{push}"),
        };
        format!("{ROW}bytes data=0x{};
            uint n=callvalue() & 255;uint a=(callvalue() >> 8) & 255;uint b=(callvalue() >> 16) & 255;
            Row[] rows=Row[]();uint i=0;
            while{{if(i==n){{break;}}i=i+1;{step}}}{exit}",hex::encode(&replay_pool()[..256]))
    }

    fn code(selection: Selection, exit: &str) -> Vec<u8> {
        mulc::compile(&source(selection, "b+k", "k & 255", exit)).unwrap()
    }

    fn rows(n: usize, a: usize, b: usize, growing: bool) -> Option<Vec<Token>> {
        let bytes = replay_pool();
        let data = &bytes[..256];
        (1..=n).map(|k| {
            let end = 7+b+if growing {k} else {0};
            Some(Token::Tuple(vec![
                Token::Bytes(data.get(k..k+a)?.to_vec()),
                Token::Uint((k as u64).into()),
                Token::Bytes(data.get(7..end)?.to_vec()),
            ]))
        }).collect()
    }

    fn encode(rows: Vec<Token>) -> Vec<u8> {
        ethabi::encode(&[Token::Array(rows)])
    }

    #[test]
    fn scaled_scan_bounds_are_not_selected_row_counts_when_used_as_widths() {
        for (first, last) in [("limit","b+k"), ("a","limit+k"), ("limit","limit")] {
            let src = source(Selection::Skip,last,"k & 255",&format!("halt {ENCODE};"))
                .replace("Row[] rows=", "uint limit=n*2;Row[] rows=")
                .replace("i==n","i==limit")
                .replace("slice(data,k,a)",&format!("slice(data,k,{first})"));
            let program = mulc::compile(&src).unwrap();
            for n in [1, 4, 17] {
                let left = if first == "limit" { 2*n } else { 3 };
                let right = if last == "b+k" { 5 } else { 2*n };
                let expected = encode(rows(n,left,right,last.ends_with("+k")).unwrap());
                assert!(execute(&program,tail_argument(n,3,5)) == Returned(frame(&expected)),
                    "first={first} last={last} n={n}");
            }
        }
    }

    #[test]
    fn dense_execution_charges_at_most_fifty_thousand_gas_per_extra_row() {
        let mut excess = Vec::new();
        for (expr,growing) in [("b",false),("b+k",true)] {
            let program = mulc::compile(&source(Selection::Dense,expr,"k & 255",&format!("halt {ENCODE};"))).unwrap();
            for (a,b) in [(0,0),(0,33),(31,32),(32,63),(33,0),(65,129)] {
                let run = |n| measured(&program,tail_argument(n,a,b),
                    Returned(frame(&encode(rows(n,a,b,growing).unwrap()))));
                let small = run(8);
                let large = run(24);
                let delta = large-small;
                eprintln!("right={expr} widths={a}/{b} eight={small} twenty_four={large} per_row={}",delta/16);
                if delta > 16*50_000 { excess.push((expr,a,b,delta)); }
            }
        }
        assert!(excess.is_empty(),"marginal gas above 800,000 for 16 additional rows: {excess:?}");
    }

    #[test]
    fn offset_and_padding_progressions_cross_multiple_words_without_drift() {
        for (expr,growing) in [("b",false),("b+k",true)] {
            let program = mulc::compile(&source(Selection::Dense,expr,"k & 255",&format!("halt {ENCODE};"))).unwrap();
            for (n,a,b) in [(0,255,255),(1,255,249),(1,255,250),(31,0,1),(32,32,31),
                (33,31,0),(64,65,32),(65,191,184),(65,192,0),(65,0,185)]
            {
                let expected = rows(n,a,b,growing)
                    .map_or_else(|| Reverted(vec![]),|r| Returned(frame(&encode(r))));
                let actual = execute(&program,tail_argument(n,a,b));
                assert!(actual == expected, "n={n} a={a} b={b} right={expr}");
            }
        }
    }

    #[test]
    fn consumers_after_selection_see_the_scanned_count_and_the_exact_selected_payload() {
        let exit = format!("bytes packed={ENCODE};halt concat(bytes(i),packed);");
        for form in [Selection::Skip,Selection::Branch] {
            let src = source(form,"b+k","k & 255",&exit)
                .replace("Row[] rows=", "uint limit=2*n;Row[] rows=").replace("i==n","i==limit");
            let program = mulc::compile(&src).unwrap();
            for (n,a,b) in [(0,255,255),(1,255,248),(3,0,33),(8,33,0),(9,248,1),(9,0,241)] {
                let count = ethabi::encode(&[Token::Uint(((2*n) as u64).into())]);
                let expected = rows(n,a,b,true).map_or_else(|| Reverted(vec![]),|r|
                    Returned(frame(&[count,encode(r)].concat())));
                assert_eq!(execute(&program,tail_argument(n,a,b)),expected,"{form:?} n={n} a={a} b={b}");
            }
        }
    }

    #[test]
    fn boundaries_survive_hash_helper_reuse_and_refusal() {
        let builder = |exit: &str| code(Selection::Dense,exit);
        let hash = builder(&format!("halt uint(keccak({ENCODE}));"));
        let refuse = builder(&format!("revert {ENCODE};"));
        let twice = builder(&format!("bytes snap={ENCODE};if(len(snap)>0){{halt {ENCODE};}}revert;"));
        let helper = mulc::compile(&source(Selection::Dense,"b+k","k & 255","halt serialize(rows);")
            .replacen(ROW,&format!("{ROW}fn serialize(Row[] xs)->bytes{{return ((bytes,uint8,bytes)[]).encode(xs);}}"),1)).unwrap();
        for (n,a,b) in [(0,255,255),(1,255,248),(2,255,0),(2,0,248),(7,0,31),
            (8,31,32),(8,32,63),(8,33,0),(8,248,241),(9,248,0),(9,0,241)]
        {
            let value = tail_argument(n,a,b);
            let Some(items) = rows(n,a,b,true) else {
                for program in [&hash,&refuse,&twice,&helper] {
                    assert_eq!(execute(program,value),Reverted(vec![]),"n={n} a={a} b={b}");
                }
                continue;
            };
            let raw = encode(items);
            assert_eq!(execute(&hash,value),Returned(Keccak256::digest(&raw).to_vec()));
            assert_eq!(execute(&refuse,value),Reverted(frame(&raw)));
            for program in [&twice,&helper] {
                assert_eq!(execute(program,value),Returned(frame(&raw)));
            }
        }
    }

    #[test]
    fn filtered_calls_never_run_after_a_bad_selected_slice() {
        let counter = hex::encode(runtime::COUNTER);
        let echo = hex::encode(runtime::ECHO);
        let exit = format!("(bool ok,bytes response)=call(0x{echo},0,{ENCODE});
            if(!ok){{revert 'echo';}}(bool paid,bytes note)=call(0x{counter},1,0xcc);
            if(!paid){{revert 'pay';}}halt response;");
        let programs = [Selection::Branch,Selection::Skip].map(|form| code(form,&exit));
        for (scanned,a,b) in [(1,255,255),(3,255,248),(4,255,0),(4,0,248),
            (9,252,245),(10,252,0),(10,0,245),(15,33,65)]
        {
            let arg = tail_argument(scanned,a,b) as u64;
            let model = match rows(scanned/2,a,b,true) {
                Some(tokens) => {
                    let raw = encode(tokens);
                    serde_json::json!({"value":arg, "calls":[[echo,0,hex::encode(&raw)],[counter,1,"cc"]],
                        "payload":hex::encode(frame(&raw)),"revert":false})
                }
                None => serde_json::json!({"value":arg,"calls":[],"payload":"","revert":true}),
            };
            for program in &programs {
                assert_eq!(runtime::observe(program,arg).0,runtime::model(&model),"scanned={scanned} a={a} b={b}");
            }
        }
    }

    #[test]
    fn narrow_checks_run_at_encoding_while_slice_checks_run_at_construction() {
        let counter = hex::encode(runtime::COUNTER);
        let exit = format!("(bool paid,bytes note)=call(0x{counter},1,0xab);
            if(!paid){{revert 'pay';}}if((callvalue() >> 24)!=0){{halt note;}}halt {ENCODE};");
        let program = mulc::compile(&source(Selection::Dense,"b+k","254+k",&exit)).unwrap();
        let note = ethabi::encode(&[Token::Uint(1u64.into())]);
        for (a,b,skip) in [(31,32,false),(31,32,true),(255,0,true),(0,248,true)] {
            let value = tail_argument(2,a,b) as u64 | ((skip as u64)<<24);
            let valid = rows(2,a,b,true).is_some();
            let model = serde_json::json!({
                "value":value, "calls":if valid {vec![(counter.clone(),1,"ab")]} else {vec![]},
                "payload": if valid && skip {hex::encode(frame(&note))} else {String::new()},
                "revert":!valid || !skip,
            });
            assert_eq!(runtime::observe(&program,value).0,runtime::model(&model),"a={a} b={b} skip={skip}");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn independently_padded_tails_match_dense_and_odd_scan_lengths(
            n in 0usize..=12, a in 0usize..=255, b in 0usize..=255, odd in any::<bool>(),
        ) {
            static CODES: OnceLock<[Vec<u8>;3]> = OnceLock::new();
            let programs = CODES.get_or_init(|| [Selection::Dense,Selection::Skip,Selection::Branch]
                .map(|form| code(form,&format!("halt {ENCODE};"))));
            for (left,right) in [(a,b),(b,a)] {
                let expected = rows(n,left,right,true).map_or_else(|| Reverted(vec![]),|r| Returned(frame(&encode(r))));
                for (i,program) in programs.iter().enumerate() {
                    let scanned = if i==0 {n} else {2*n+usize::from(odd)};
                    let result = execute(program,tail_argument(scanned,left,right));
                    prop_assert_eq!(&result,&expected);
                }
            }
        }

        #[test]
        fn resizing_either_tail_keeps_the_old_encoding_and_rebases_later_rows(
            n in 1usize..=5, a in 0usize..=65, b in 0usize..=65, pick in 0usize..7,
            width in prop::sample::select(vec![0usize,1,31,32,33,63,64,65,129]), first in any::<bool>(),
        ) {
            let field = if first {"first"} else {"last"};
            let change = vec![0xb7; width];
            let program = code(Selection::Dense,&format!("bytes saved={ENCODE};
                rows[callvalue() >> 24].{field}=0x{};halt concat(saved,{ENCODE});",hex::encode(&change)));
            let mut items = rows(n,a,b,true).unwrap();
            let before = encode(items.clone());
            let expected = if let Some(Token::Tuple(parts)) = items.get_mut(pick) {
                parts[if first {0} else {2}] = Token::Bytes(change);
                Returned(frame(&[before,encode(items)].concat()))
            } else { Reverted(vec![]) };
            let arg = tail_argument(n,a,b) | ((pick as u128)<<24);
            prop_assert_eq!(execute(&program,arg),expected);
        }

        #[test]
        fn changing_widths_do_not_share_offsets_between_different_source_buffers(
            n in 0usize..=7, left in 0usize..=256, right in 0usize..=257,
            stride in 1usize..=5, seed in 0usize..=255,
        ) {
            let left_data = replay_pool();
            let right_data: Vec<u8> = left_data.iter().rev().copied().collect();
            let src = format!("{ROW}bytes one=0x{};bytes two=0x{};uint stop=callvalue() & 255;
                uint a=(callvalue() >> 8) & 65535;uint b=(callvalue() >> 24) & 65535;
                uint step=(callvalue() >> 40) & 255;uint base=callvalue() >> 48;
                Row[] rows=Row[]();uint i=0;while{{if(i==stop){{break;}}i=i+1;
                    if(i%step!=0){{continue;}}
                    push(rows,Row(slice(one,base+i,a+i),i & 255,slice(two,i,b-i%3)));
                }}halt {ENCODE};",hex::encode(&left_data),hex::encode(&right_data));
            static CODE: OnceLock<Vec<u8>> = OnceLock::new();
            let program = CODE.get_or_init(|| mulc::compile(&src).unwrap());
            let input = n as u128 | ((left as u128)<<8) | ((right as u128)<<24)
                | ((stride as u128)<<40) | ((seed as u128)<<48);
            let selected: Option<Vec<_>> = (1..=n).filter(|i| i%stride==0).map(|i| {
                let b = right.checked_sub(i%3)?;
                Some(Token::Tuple(vec![Token::Bytes(left_data[seed+i..seed+left+2*i].to_vec()),
                    Token::Uint((i as u64).into()),Token::Bytes(right_data[i..i+b].to_vec())]))
            }).collect();
            let expected = selected.map_or_else(|| Reverted(vec![]),|r| Returned(frame(&encode(r))));
            prop_assert_eq!(execute(program,input),expected);
        }
    }
}

mod reply_extent {
    use super::*;

    fn data(shape: usize, n: usize, before: usize, a: usize, b: usize, tag: u8) -> Vec<u8> {
        let row = |id: u8| Token::Tuple(vec![Token::Bytes(vec![3;a]),Token::Uint(id.into()),Token::Bytes(vec![5;b])]);
        let items = (0..n).map(|i| row(tag+i as u8)).collect();
        let token = match shape {
            0 => Token::Array(items),
            1 => Token::FixedArray(items),
            _ => Token::Array(vec![Token::Array(vec![row(12);before]),Token::Array(items)]),
        };
        ethabi::encode(&[token])
    }

    fn program(shape: usize) -> Vec<u8> {
        let bytes = data(shape,3,0,33,7,1);
        let (suffix,index) = [("[]","xs[0]"),("[3]","xs[0]"),("[][]","xs[1][0]")][shape];
        mulc::compile(&format!("{ROW}bytes input=0x{};
            if(callvalue()==2){{input=0x{};}}if(callvalue()==3){{input=0x{};}}
            (bool paid,bytes note)=call(caller(),1,0x);if(!paid){{revert 'pay';}}
            (bool ok,bytes reply)=call(0x{},0,input);if(!ok){{revert 'echo';}}
            Row{suffix} xs=((bytes,uint8,bytes){suffix}).decode(reply);halt {index}.id;",
            hex::encode(&bytes),hex::encode(&bytes[..bytes.len()-32]),hex::encode([bytes,vec![0;32]].concat()),
            hex::encode(runtime::RESPONDER))).unwrap()
    }

    #[test]
    fn validation_uses_actual_response_after_the_call_and_checks_every_row() {
        for shape in 0..3 {
            let code = program(shape);
            let bytes = data(shape,3,0,33,7,74);
            let table = [64,32,192][shape];
            let mut dirty = bytes.clone();
            dirty[table+96+62] = 1;
            for selected in 1..=3 {
                assert_eq!(runtime::execute_reply(&code,selected,&bytes,true),
                    Returned(ethabi::encode(&[Token::Uint(74u64.into())])));
                for bad in [&[][..],&bytes[..bytes.len()-1],&bytes[..bytes.len()-32],&dirty] {
                    assert_eq!(runtime::execute_reply(&code,selected,bad,true),Reverted(vec![]));
                }
            }
            assert_eq!(runtime::execute_reply(&code,1,&bytes,false),Reverted(frame(b"echo")));
            assert_eq!(runtime::execute_reply(&code,0,&bytes,true),Reverted(frame(b"pay")));
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn changed_lengths_counts_and_nested_boundaries_require_canonical_extents(
            shape in 0usize..3, count in 1usize..=5, before in 0usize..=3,
            a in 0usize..=66, b in 0usize..=66, tag in 1u8..200, selection in 1u64..=3,
        ) {
            static CODES: std::sync::OnceLock<[Vec<u8>;3]> = std::sync::OnceLock::new();
            let code = &CODES.get_or_init(|| [0,1,2].map(program))[shape];
            let raw = data(shape,if shape==1 {3} else {count},before,a,b,tag);
            let actual = |bytes: &[u8]| runtime::execute_reply(code,selection,bytes,true);
            prop_assert_eq!(actual(&raw),Returned(ethabi::encode(&[Token::Uint(tag.into())])));
            prop_assert_eq!(actual(&raw[..raw.len()-32]),Reverted(vec![]));
            prop_assert_eq!(actual(&[raw.clone(),vec![0;32]].concat()),Reverted(vec![]));
            if shape==2 {
                let mut alias = raw;
                alias.copy_within(64..96,96);
                prop_assert_eq!(actual(&alias),Reverted(vec![]));
            }
        }
    }
}
