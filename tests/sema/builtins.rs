use super::*;

macro_rules! query {
    ($($name:ident: $out:literal),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                let name = stringify!($name).trim_start_matches("query_");
                valid(&format!("{} x={name}();", $out));
                invalid(&format!("bool x={name}();"), TypeMismatch);
                invalid(&format!("{name}(1);"), ArityMismatch);
                invalid(&format!("uint {name}=0;"), ReservedName);
            }
        )+
    };
}

query! {
    query_self: "address", query_caller: "address", query_origin: "address",
    query_coinbase: "address", query_callvalue: "uint", query_gasprice: "uint",
    query_chainid: "uint", query_number: "uint", query_timestamp: "uint",
    query_basefee: "uint", query_prevrandao: "uint", query_gaslimit: "uint", query_gas: "uint",
}

accepts! {
    byte_operations: "bytes a=concat('a',0x01); uint n=len(a); bytes b=slice(a,0,n);",
    array_operations: "uint[] a=[1]; push(a,2); pop(a); uint[] b=concat(a,uint[]());",
    fixed_slice_is_dynamic: "uint[2] a=[1,2]; uint[] b=slice(a,0,1); push(b,3);",
    nested_mutable_array: "struct S {uint[] xs;} S s=S(uint[]()); push(s.xs,1); pop(s.xs);",
    runtime_empty_pop: "uint[] a=uint[](); pop(a);",
    runtime_slice_check: "fn part(bytes b,uint i)->bytes{return slice(b,i,1);}",
    hash_bytes: "bytes h=keccak('abc');",
    call_signature: "(bool ok,bytes data)=call(caller(),callvalue(),0x);",
    create_signature: "(bool ok,address deployed)=create(0,0x);",
    create2_signature: "(bool ok,address deployed)=create2(keccak(0x),0,0x);",
    dynamic_create2_salt: "fn deploy(bytes salt){create2(salt,0,0x);}",
    balance_query: "uint n=balance(caller());",
    code_size_query: "uint n=extcodesize(self());",
    code_hash_query: "bytes h=extcodehash(origin());",
    code_copy_query: "bytes code=extcodecopy(self(),0,10);",
    block_hash_query: "bytes h=blockhash(number());",
}

rejects! {
    scalar_len: TypeMismatch => "halt len(1);",
    concat_arity: ArityMismatch => "concat(0x,0x,0x);",
    concat_fixed: TypeMismatch => "uint[1] a=[1]; concat(a,a);",
    concat_different_elements: TypeMismatch => "concat(bool[](),uint[]());",
    mixed_concat: TypeMismatch => "concat(0x,uint[]());",
    slice_bad_start: TypeMismatch => "slice('abc',false,1);",
    slice_bad_length: TypeMismatch => "slice(0x,0,true);",
    slice_bad_sequence: TypeMismatch => "slice(1,0,1);",
    push_fixed: TypeMismatch => "uint[1] a=[1]; push(a,2);",
    pop_fixed: TypeMismatch => "uint[1] a=[1]; pop(a);",
    push_bytes: TypeMismatch => "bytes b=0x; push(b,1);",
    pop_bytes: TypeMismatch => "bytes b=0x; pop(b);",
    push_wrong_element: TypeMismatch => "bool[] a=bool[](); push(a,1);",
    void_pop: TypeMismatch => "uint[] a=[1]; uint x=pop(a);",
    hash_non_bytes: TypeMismatch => "keccak(1);",
    call_address: TypeMismatch => "call(1,0,0x);",
    call_value: TypeMismatch => "call(self(),true,0x);",
    call_data: TypeMismatch => "call(self(),0,1);",
    call_arity: ArityMismatch => "call(self(),0);",
    create_initcode: TypeMismatch => "create(0,true);",
    create_value: TypeMismatch => "create(false,0x);",
    create_wrong_result: TypeMismatch => "(bool ok,bytes result)=create(0,0x);",
    create2_salt: TypeMismatch => "create2(1,0,0x);",
    create2_arity: ArityMismatch => "create2(0x,0);",
    balance_argument: TypeMismatch => "balance(1);",
    code_size_argument: TypeMismatch => "extcodesize(false);",
    code_hash_argument: TypeMismatch => "extcodehash(0x);",
    code_copy_offset: TypeMismatch => "extcodecopy(self(),false,1);",
    code_copy_length: TypeMismatch => "extcodecopy(self(),0,0x);",
    block_hash_argument: TypeMismatch => "blockhash(caller());",
}
