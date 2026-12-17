use super::*;

const ABI: &str = r#"[
    {"type":"function","name":"transfer","stateMutability":"nonpayable","inputs":[{"name":"to","type":"address"},{"name":"n","type":"uint256"}],"outputs":[{"name":"ok","type":"bool"}]},
    {"type":"function","name":"balanceOf","stateMutability":"view","inputs":[{"name":"owner","type":"address"}],"outputs":[{"name":"","type":"uint256"}]},
    {"type":"function","name":"read","stateMutability":"view","inputs":[],"outputs":[{"name":"n","type":"uint8"},{"name":"data","type":"bytes"}]},
    {"type":"function","name":"read","stateMutability":"view","inputs":[{"name":"who","type":"address"}],"outputs":[{"name":"ok","type":"bool"}]},
    {"type":"function","name":"submit","stateMutability":"nonpayable","inputs":[{"name":"orders","type":"tuple[]","components":[{"name":"who","type":"address"},{"name":"n","type":"uint256"}]}],"outputs":[]},
    {"type":"constructor","stateMutability":"nonpayable","inputs":[{"name":"n","type":"uint256"}]},
    {"type":"error","name":"Failed","inputs":[{"name":"code","type":"uint256"}]},
    {"type":"event","name":"Changed","anonymous":false,"inputs":[]},
    {"type":"fallback","stateMutability":"payable"},
    {"type":"receive","stateMutability":"payable"}
]"#;

const IMPORT: &str = "import t from 'token.json'; ";

fn with_abi(body: &str) -> Analysis {
    check_files(&format!("{IMPORT}{body}"), &[("token.json", ABI)])
        .unwrap_or_else(|e| panic!("rejected {body}: {e}"))
}

macro_rules! abi_cases {
    ($($name:ident: $kind:ident => $body:literal),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                invalid_files(&format!("{IMPORT}{}", $body), &[("token.json", ABI)], $kind);
            }
        )+
    };
}

#[test]
fn selectors_are_four_canonical_keccak_bytes() {
    for (signature, expected) in [
        ("transfer(address,uint256)", [0xa9,0x05,0x9c,0xbb]),
        ("balanceOf(address)", [0x70,0xa0,0x82,0x31]),
    ] {
        let expr = format!("t.{signature}.selector");
        let result = with_abi(&format!("halt {expr};"));
        let start = IMPORT.len() + 5;
        assert_eq!(result.constant_bytes(start..start+expr.len()), Some(expected.as_slice()));
    }
}

#[test]
fn dependent_external_call() {
    with_abi("bytes input=t.balanceOf(address).encode(caller());
        (bool ok,bytes ret)=call(self(),0,input);
        if(!ok){revert ret;}
        uint n=t.balanceOf(address).decode(ret);
        halt t.transfer(address,uint256).encode(caller(),n/2);");
}

#[test]
fn overload_selected_by_input_signature() {
    with_abi("(uint n,bytes data)=t.read().decode(0x); bool b=t.read(address).decode(data);");
}

#[test]
fn constructor_and_error_inputs() {
    with_abi("bytes a=t.constructor(uint256).encode(1); bytes b=t.Failed(uint256).encode(2);
        uint code=t.Failed(uint256).decode(b); bytes selector=t.Failed(uint256).selector;");
}

#[test]
fn struct_and_explicit_tuple_resolve_same_input() {
    with_abi("struct Order {address maker; uint amount;} Order[] orders=Order[]();
        bytes a=t.submit(Order[]).encode(orders);
        bytes b=t.submit((address,uint256)[]).encode(orders);");
}

#[test]
fn overload_error_lists_alternatives() {
    let e = invalid_files(&format!("{IMPORT}halt t.read(bytes).selector;"),
        &[("token.json",ABI)], NoMatchingOverload);
    let message = e.to_string();
    assert!(message.contains("read()") && message.contains("read(address)"), "{message}");
}

#[test]
fn invalid_abi_documents_are_rejected() {
    for data in ["{", "null", r#"{"abi":[]}"#, r#"[{"type":"function"}]"#] {
        invalid_files(IMPORT, &[("token.json",data)], InvalidAbi);
    }
}

#[test]
fn duplicate_abi_signature_is_ambiguous() {
    let item = r#"{"type":"function","name":"f","inputs":[],"outputs":[],"stateMutability":"view"}"#;
    let data = format!("[{item},{item}]");
    invalid_files(&format!("{IMPORT}halt t.f().selector;"), &[("token.json",&data)], AmbiguousOverload);
}

abi_cases! {
    namespace_is_not_value: TypeMismatch => "halt t;",
    no_implicit_abi_dispatch: NotCallable => "t.transfer(self(),1);",
    absent_item: UnknownName => "halt t.absent().selector;",
    event_has_no_method: InvalidAbiItem => "halt t.Changed().selector;",
    fallback_has_no_method: InvalidAbiItem => "halt t.fallback().encode();",
    receive_has_no_method: InvalidAbiItem => "halt t.receive().encode();",
    constructor_has_no_selector: InvalidAbiItem => "halt t.constructor(uint256).selector;",
    selector_not_callable: NotCallable => "halt t.read().selector();",
    wrong_encode_arity: ArityMismatch => "halt t.transfer(address,uint256).encode(self());",
    wrong_encode_slot: TypeMismatch => "halt t.balanceOf(address).encode(true);",
    decode_needs_bytes: TypeMismatch => "uint n=t.balanceOf(address).decode(1);",
    wrong_output_type: TypeMismatch => "bool b=t.balanceOf(address).decode(0x);",
    wrong_output_count: ArityMismatch => "uint n=t.read().decode(0x);",
    no_decode_argument: ArityMismatch => "uint x=t.balanceOf(address).decode();",
    too_many_decode_arguments: ArityMismatch => "uint x=t.balanceOf(address).decode(0x,0x);",
}

accepts! {
    empty_signature: "bytes b=().encode();",
    text_slots: "bytes b=(string,bytes,bytes2).encode('abc',0x,0x1234);",
    signed_unsigned_slots: "uint x=1; sint y=-2; bytes b=(uint8,int128).encode(x,y);",
    runtime_narrowing: "fn f(uint n)->bytes{return (uint8).encode(n);}",
    runtime_bytes_width: "fn f(bytes b)->bytes{return (bytes4).encode(b);}",
    tuple_decode: "(address a, bool ok)=(address,bool).decode(0x);",
    struct_tuple: "struct S {uint n; bytes data;} S x=S(1,0x); halt ((uint256,bytes)).encode(x);",
    array_slots: "uint[2] a=[1,2]; bool[] b=bool[](); halt (uint8[2],bool[]).encode(a,b);",
    nested_slots: "uint[2][] a=uint[2][](); halt (uint256[2][]).encode(a);",
}

rejects! {
    anonymous_selector: InvalidAbiItem => "halt (uint256).selector;",
    wrong_boolean_slot: TypeMismatch => "halt (bool).encode(1);",
    wrong_address_slot: TypeMismatch => "halt (address).encode(1);",
    signed_to_unsigned: TypeMismatch => "sint n=-1; halt (uint256).encode(n);",
    unsigned_to_signed: TypeMismatch => "uint n=1; halt (int256).encode(n);",
    wrong_tuple_field_order: TypeMismatch => "struct S {bool b;uint n;} halt ((uint256,bool)).encode(S(true,1));",
    wrong_fixed_size: TypeMismatch => "uint[2] a=[1,2]; halt (uint256[3]).encode(a);",
    wrong_array_shape: TypeMismatch => "uint[] a=[1]; halt (uint256[1]).encode(a);",
    wrong_array_element: TypeMismatch => "bool[] a=[true]; halt (uint256[]).encode(a);",
    wrong_decode_shape: TypeMismatch => "uint n=(bytes).decode(0x);",
    malformed_uint_width: InvalidAbiType => "halt (uint7).encode(0);",
    oversized_signed_width: InvalidAbiType => "halt (int264).encode(-1);",
    zero_bytes_width: InvalidAbiType => "halt (bytes0).encode(0x);",
    oversized_bytes_width: InvalidAbiType => "halt (bytes33).encode(0x);",
}
