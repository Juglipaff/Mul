use super::*;
use ethabi::{Token as AbiToken, encode};
use mulc::sema::ErrorKind;
use support::resolve;

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "resources.rs"]
mod resources;

fn tree(depth: usize) -> String {
    let mut source = String::from("export struct S0 {uint a; uint b;}\n");
    for i in 1..=depth {
        let prev = i-1;
        source.push_str(&format!("export struct S{i} {{S{prev} a; S{prev} b;}}\n"));
    }
    source
}

fn repeated(depth: usize, count: usize, distinct: bool, qualifier: &str) -> String {
    let mut text = String::new();
    for i in 0..count {
        let n = if distinct { i+1 } else { 1 };
        let ty = format!("{qualifier}S{depth}");
        text.push_str(&format!("fn pack{i}({ty} v,uint[{n}] xs){{({ty},uint256[{n}]).encode(v,xs);}}\n"));
    }
    text
}

fn framed(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(), data.to_vec()].concat()
}

fn compile(source: &str, imports: &[(&str, &str)]) -> Vec<u8> {
    let analysis = resolve("main.mul", source, imports).unwrap_or_else(|e| panic!("{source}: {e}"));
    mulc::codegen::generate_typed(&analysis).unwrap_or_else(|e| panic!("{source}: {e:#}"))
}

#[test]
fn repeated_expansions_preserve_each_use_site_type_check() {
    let prefix = format!("{}{}", tree(3), repeated(3, 24, false, ""));
    let source = format!("{prefix}fn bad(S3 v,bool[1] wrong){{(S3,uint256[1]).encode(v,wrong);}}");
    let error = resolve("main.mul", &source, &[]).unwrap_err();
    assert_eq!(error.kind, ErrorKind::TypeMismatch);
    assert_eq!(&source[error.span], "wrong");
}

#[test]
fn prior_shared_type_use_does_not_hide_recursive_abi_error() {
    let good = "export struct Node {uint x;}export fn pack(Node n)->bytes{return (Node).encode(n);}";
    let bad = "export struct Node {Node[] children;}export fn pack(Node n)->bytes{return (Node).encode(n);}";
    let source = "import a from 'a.mul';import b from 'b.mul';halt a.pack(a.Node(1));";
    let error = resolve("main.mul", source, &[("a.mul",good),("b.mul",bad)]).unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidAbiType);
    assert_eq!(error.file, "b.mul");
    assert!(bad[error.span].contains("Node"));
}

#[test]
fn two_modules_with_same_struct_name_retain_different_field_orders() {
    let left = "export struct Pair {uint n;bool flag;}
        export fn pack(uint n)->bytes{return (Pair).encode(Pair(n,true));}";
    let right = "export struct Pair {bool flag;uint n;}
        export fn pack(uint n)->bytes{return (Pair).encode(Pair(false,n));}";
    for order in ["import a from 'a.mul';import b from 'b.mul';", "import b from 'b.mul';import a from 'a.mul';"] {
        let source = format!("{order}halt concat(a.pack(callvalue()),b.pack(callvalue()));");
        let code = compile(&source, &[("a.mul", left), ("b.mul", right)]);
        let raw = [word(7),word(1),word(0),word(7)].concat();
        assert_eq!(execute(&code, 7), Returned(framed(&raw)));
    }
}

#[test]
fn identical_structural_outputs_keep_the_requested_nominal_type() {
    let source = "struct A {uint n;}struct B {uint x;}
        bytes raw=bytes(callvalue());A a=((uint256)).decode(raw);
        B b=((uint256)).decode(raw);halt a.n+b.x;";
    let code = compile(source, &[]);
    assert_eq!(execute(&code, 9), Returned(word(18)));
}

#[test]
fn repeated_layouts_do_not_share_values_or_skip_runtime_checks() {
    let source = "struct Pair {uint a;uint b;}
        Pair x=Pair(3,4);bytes first=(Pair).encode(x);
        x.a=callvalue();bytes second=(Pair).encode(x);
        Pair y=(Pair).decode(first);Pair z=(Pair).decode(second);
        (uint8).encode(y.a);(uint8).encode(z.a);halt y.a+z.a;";
    let code = compile(source, &[]);
    assert_eq!(execute(&code, 255), Returned(word(258)));
    assert_eq!(execute(&code, 256), Reverted(vec![]));
}

#[test]
fn shared_abi_inputs_keep_namespace_outputs_and_selectors_separate() {
    let files = [
        ("usdc.json", include_str!("../corpus/abis/USDC.json")),
        ("usdt.json", include_str!("../corpus/abis/USDT.json")),
    ];
    let source = "import a from 'usdc.json';import b from 'usdt.json';
        b.transfer(address,uint256).decode(0x);
        bool ok=a.transfer(address,uint256).decode(bytes(callvalue()));
        if(!ok){revert;}halt concat(a.transfer(address,uint256).selector,b.approve(address,uint256).selector);";
    let code = compile(source, &files);
    assert_eq!(execute(&code, 1), Returned(framed(&[0xa9,0x05,0x9c,0xbb,0x09,0x5e,0xa7,0xb3])));
    assert_eq!(execute(&code, 2), Reverted(vec![]));
}

#[test]
fn repeated_in_process_compilations_have_independent_allowances() {
    let source = format!("{}{}halt callvalue();", tree(6), repeated(6, 12, false, ""));
    let baseline = compile(&source, &[]);
    for _ in 0..8 {
        assert!(resolve("main.mul", "halt (uint257).encode(1);", &[]).is_err());
        assert_eq!(compile(&source, &[]), baseline);
    }
    assert_eq!(execute(&baseline, 19), Returned(word(19)));
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, failure_persistence: None, ..Default::default() })]

    #[test]
    fn live_shared_subtrees_match_independent_flattening(depth in 0usize..5, n in any::<u128>(), k in any::<u64>()) {
        let mut source = tree(depth);
        source.push_str(&format!("S0 v0=S0(callvalue(),{k});"));
        for i in 1..=depth {
            let prev = i-1;
            source.push_str(&format!("S{i} v{i}=S{i}(v{prev},v{prev});"));
        }
        source.push_str(&format!("bytes wire=(S{depth}).encode(v{depth});S{depth} r=(S{depth}).decode(wire);
            if(r{}.a!=callvalue()){{revert;}}halt wire;", ".b".repeat(depth)));
        let leaf = encode(&[AbiToken::Uint(n.into()), AbiToken::Uint(k.into())]);
        let expected = framed(&leaf.repeat(1usize << depth));
        prop_assert_eq!(execute(&compile(&source, &[]), n), Returned(expected));
    }

    #[test]
    fn identical_shapes_still_consume_each_runtime_input_in_order(
        fields in prop::collection::vec(any::<u16>(), 1..10), n in any::<u64>(),
    ) {
        let mut source = String::from("struct Item {uint x;bytes tag;}bytes data=0x;");
        let mut expected = Vec::new();
        for (i, value) in fields.iter().enumerate() {
            let tag = value.to_be_bytes();
            source.push_str(&format!("data=concat(data,(Item).encode(Item(callvalue()+{i},{})));", literal(&tag)));
            expected.extend(encode(&[AbiToken::Tuple(vec![
                AbiToken::Uint((u128::from(n)+i as u128).into()), AbiToken::Bytes(tag.to_vec())
            ])]));
        }
        source.push_str("halt data;");
        prop_assert_eq!(execute(&compile(&source, &[]), n.into()), Returned(framed(&expected)));
    }
}
