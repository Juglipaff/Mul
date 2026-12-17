use super::*;
use ethabi::{Token, encode};

fn blobs(items: &[Vec<u8>]) -> Vec<u8> {
    let mut result = (items.len() as u32).to_le_bytes().to_vec();
    for item in items { result.extend(frame(item)); }
    result
}

fn batch(memos: &[Vec<u8>], amount: u128) {
    let mut setup = String::from("struct Order {address who;uint amount;bytes memo;}
        Order[] orders=Order[]();");
    let mut records = Vec::new();
    for (i, memo) in memos.iter().enumerate() {
        setup.push_str(&format!("bytes m{i}={};push(orders,Order(caller(),callvalue()+{i},m{i}));",
            literal(memo)));
        records.push(Token::Tuple(vec![Token::Address(runtime::USER.into()),
            Token::Uint((amount+i as u128).into()), Token::Bytes(memo.clone())]));
    }
    let raw = encode(&[Token::Array(records)]);
    let signature = "((address,uint256,bytes)[])";
    let direct = format!("{setup}halt {signature}.encode(orders);");
    let via_call = format!("{setup}bytes input={signature}.encode(orders);
        (bool ok,bytes output)=call({},0,input);if(!ok){{revert output;}}
        Order[] decoded={signature}.decode(output);halt {signature}.encode(decoded);",
        literal(&runtime::ECHO));
    expect(&direct, amount, Returned(frame(&raw)));
    expect(&via_call, amount, Returned(frame(&raw)));
}

#[test]
fn runtime_batch_crosses_multiple_dynamic_tail_boundaries() {
    batch(&[], 0);
    batch(&[0,1,20,31,32,33,64,129].map(|n| vec![n as u8; n]), 7);
}

#[test]
fn raw_exit_layout_distinguishes_counts_byte_lengths_and_fixed_fields() {
    for n in [0,1,31,32,33,65] {
        let bytes = vec![0xff; n];
        let source = format!("struct R {{bool ok;address owner;bytes[] parts;uint amount;}}
            bytes p={};bytes[] parts=[p,'z'];halt R(callvalue()>0,caller(),parts,callvalue());",
            literal(&bytes));
        let body = [vec![(n!=0) as u8], runtime::USER.to_vec(),
            blobs(&[bytes,vec![b'z']]), word(n as u128)].concat();
        expect(&source,n as u128,Returned(frame(&body)));
    }
}

#[test]
fn dynamic_decode_checks_canonical_offsets_padding_and_trailing_bytes() {
    let valid = encode(&[Token::Bytes(vec![1,2,3]), Token::Bytes(vec![4])]);
    let mut variants = Vec::new();
    for (index, byte) in [(31,32),(31,65),(63,64),(63,160),(127,1),(191,1)] {
        let mut data = valid.clone();
        data[index] = byte;
        variants.push(data);
    }
    variants.push(valid[..valid.len()-1].to_vec());
    variants.push([valid.clone(), vec![0;32]].concat());
    for data in std::iter::once(&valid).chain(&variants) {
        let source = format!("(bool ok,bytes raw)=call({},0,{});
            if(!ok){{revert 'call';}}(bytes x,bytes y)=(bytes,bytes).decode(raw);halt concat(x,y);",
            literal(&runtime::ECHO), literal(data));
        expect(&source,0,if data == &valid { Returned(frame(&[1,2,3,4])) } else { Reverted(vec![]) });
    }
}

#[test]
fn narrow_abi_guards_survive_mutation_and_call_boundaries() {
    let src = "fn pack(uint x)->bytes{return (uint8).encode(x);}
        uint x=callvalue();bytes a=pack(x);x=x+1;bytes b=pack(x);halt concat(a,b);";
    let code = emit(src);
    for n in [0,1,254,255,256,1024] {
        let result = if n < 255 { Returned(frame(&[word(n),word(n+1)].concat())) }
            else { Reverted(vec![]) };
        assert_eq!(execute(&code,n),result);
    }
}

#[test]
fn invalid_dynamic_operations_keep_empty_trap_payloads() {
    for (source,n) in [
        ("bytes p='ab';halt slice(p,callvalue(),1);",2),
        ("bytes p='ab';halt slice(p,callvalue()-1,2);",0),
        ("uint[] a=[1];pop(a);halt a[callvalue()];",0),
        ("uint[] a=uint[]();pop(a);halt 1;",0),
        ("uint[][] a=[[1],[2]];a[callvalue()][1]=3;halt a;",1),
        ("bytes b=bytes(callvalue());halt (bool).decode(b);",2),
    ] {
        expect(source,n,Reverted(vec![]));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(20))]

    #[test]
    fn runtime_records_match_independent_abi_encoder(
        memos in prop::collection::vec(payloads(), 0..5), amount in any::<u32>()
    ) {
        batch(&memos, amount.into());
    }

    #[test]
    fn nested_mutations_keep_snapshots_and_siblings_independent(
        first in payloads(), second in payloads(), replacement in payloads(), index in 0usize..2
    ) {
        let src = format!("struct Page {{bytes[] parts;}}
            bytes a={};bytes b={};bytes next={};Page p=Page([a,b]);Page[] pages=[p,p];
            Page saved=pages[callvalue()];pages[callvalue()].parts[0]=next;
            push(pages[callvalue()].parts,b);pop(pages[1-callvalue()].parts);
            halt concat(saved.parts,concat(pages[0].parts,pages[1].parts));",
            literal(&first),literal(&second),literal(&replacement));
        let old = vec![first.clone(),second.clone()];
        let mut pages = [old.clone(),old.clone()];
        pages[index][0] = replacement;
        pages[index].push(second);
        pages[1-index].pop();
        let expected = [old,pages[0].clone(),pages[1].clone()].concat();
        expect(&src,index as u128,Returned(blobs(&expected)));
    }

    #[test]
    fn hash_sees_exact_slice_after_dynamic_resize(data in payloads(), cut in any::<u8>()) {
        let index = cut as usize % (data.len()+1);
        let src = format!("bytes original={};bytes p=original;
            p=concat(slice(p,callvalue(),len(p)-callvalue()),slice(original,0,callvalue()));
            halt keccak(p);", literal(&data));
        let rotated = [&data[index..], &data[..index]].concat();
        expect(&src,index as u128,Returned(frame(&Keccak256::digest(rotated))));
    }

    #[test]
    fn malformed_scalar_padding_is_never_truncated(n in any::<u8>(), at in 0usize..31, bad in 1u8..=255) {
        let mut raw = word(n.into());
        raw[at] = bad;
        let src = format!("bytes p={};uint x=(uint8).decode(p);halt x;",literal(&raw));
        expect(&src,0,Reverted(vec![]));
    }
}
