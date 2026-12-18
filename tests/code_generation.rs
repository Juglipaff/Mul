use std::collections::BTreeMap;

use mulc::{codegen::generate_typed, lexer::lex, parser::parse, sema::analyze};
use sha3::{Digest, Keccak256};

#[path = "common/runtime.rs"]
mod runtime;
use runtime::{Outcome, execute};
use Outcome::{Returned, Reverted};

fn emit_with(source: &str, imports: &[(&str, &str)]) -> Vec<u8> {
    let files: BTreeMap<String, String> = imports.iter()
        .map(|(path, content)| (path.to_string(), content.to_string()))
        .collect();
    let tokens = lex(source).unwrap_or_else(|e| panic!("invalid lexer fixture {source:?}: {e}"));
    let program = parse(&tokens, source.len())
        .unwrap_or_else(|e| panic!("invalid parser fixture {source:?}: {e}"));
    let analysis = analyze(&program, "main.mul", &files)
        .unwrap_or_else(|e| panic!("invalid semantic fixture {source:?}: {e}"));
    generate_typed(&analysis)
        .unwrap_or_else(|e| panic!("generation failed for {source:?}: {e}"))
}

fn emit(source: &str) -> Vec<u8> {
    emit_with(source, &[])
}

fn expect(source: &str, value: u128, expected: Outcome) {
    let program = emit(source);
    assert_eq!(execute(&program, value), expected, "{source}\nbytecode: {program:02x?}");
}

fn word(n: u128) -> Vec<u8> {
    let mut data = vec![0; 16];
    data.extend(n.to_be_bytes());
    data
}

fn signed(n: i128) -> Vec<u8> {
    let mut data = vec![if n < 0 { 255 } else { 0 }; 16];
    data.extend(n.to_be_bytes());
    data
}

fn prefixed(count: usize, payload: &[u8]) -> Vec<u8> {
    let mut data = u32::try_from(count).unwrap().to_le_bytes().to_vec();
    data.extend(payload);
    data
}

fn bytes(payload: &[u8]) -> Vec<u8> {
    prefixed(payload.len(), payload)
}

fn literal(payload: &[u8]) -> String {
    format!("0x{}", revm::primitives::hex::encode(payload))
}

macro_rules! returns {
    ($($name:ident: $source:expr, $value:expr => $result:expr);+ $(;)?) => {
        $(
            #[test]
            fn $name() {
                expect($source, $value, Returned($result));
            }
        )+
    };
}

macro_rules! traps {
    ($($name:ident: $source:expr, $value:expr);+ $(;)?) => {
        $(
            #[test]
            fn $name() {
                expect($source, $value, Reverted(vec![]));
            }
        )+
    };
}

mod scalars {
    use super::*;

    returns! {
        empty_module: "", 0 => vec![];
        implicit_halt: "uint x=callvalue();", 9 => vec![];
        explicit_halt: "halt;", 0 => vec![];
        halt_stops_execution: "halt 42; revert 1;", 0 => word(42);
        unsigned_width: "halt 258;", 0 => word(258);
        signed_width: "halt -129;", 0 => signed(-129);
        false_byte: "halt false;", 0 => vec![0];
        true_byte: "halt true;", 0 => vec![1];
        address_width: "address a=0x00112233445566778899aabbccddeeff00112233; halt a;", 0 =>
            revm::primitives::hex::decode("00112233445566778899aabbccddeeff00112233").unwrap();
        runtime_add: "halt callvalue()+13;", 4 => word(17);
        operand_order: "halt 100-callvalue();", 7 => word(93);
        runtime_product: "halt 3*callvalue();", 19 => word(57);
        unsigned_division: "halt callvalue()/3;", 23 => word(7);
        unsigned_remainder: "halt callvalue()%3;", 23 => word(2);
        signed_division: "halt -sint(callvalue())/sint(3);", 23 => signed(-7);
        signed_remainder: "halt -sint(callvalue())%sint(3);", 23 => signed(-2);
        signed_negative_divisor: "halt sint(callvalue())/-3;", 23 => signed(-7);
        power: "halt 3**callvalue();", 4 => word(81);
        wrap_sub: "halt callvalue()-1;", 0 => vec![255;32];
        wrap_add: "halt (~callvalue())+1;", 0 => word(0);
        wrap_mul: "halt (1<<255)*callvalue();", 2 => word(0);
        shift_count_mask: "halt 1<<callvalue();", 257 => word(2);
        unsigned_right: "halt (1<<255)>>callvalue();", 255 => word(1);
        arithmetic_right: "halt -9>>sint(callvalue());", 2 => signed(-3);
        operator_precedence: "halt 2+callvalue()*3**2;", 4 => word(38);
        mixed_bit_ops: "halt ((callvalue() & 15) ^ 3) | 32;", 21 => word(38);
        bool_complement: "halt ~(callvalue()==1);", 1 => vec![0];
        bool_xor: "halt (callvalue()>0)^true;", 2 => vec![0];
        bool_bitwise: "halt (true & (callvalue()==0)) | false;", 0 => vec![1];
        unsigned_compare: "halt callvalue()-1 > 100;", 0 => vec![1];
        signed_compare: "halt sint(callvalue()-1)<sint(0);", 0 => vec![1];
        signed_greater: "halt sint(callvalue()) > -1;", 0 => vec![1];
        compare_le: "halt callvalue()<=7;", 7 => vec![1];
        compare_ge: "halt callvalue()>=7;", 6 => vec![0];
        compare_ne: "halt callvalue()!=7;", 7 => vec![0];
        address_order: "halt self()<caller();", 0 => vec![1];
        mixed_width_equality: "bool p=caller()!=self(); halt p==true;", 0 => vec![1];
        cast_numeric_bool: "halt bool(callvalue());", 256 => vec![1];
        cast_bool_uint: "halt uint(callvalue()==0);", 0 => word(1);
        cast_signed_unsigned: "halt uint(-sint(callvalue()));", 1 => vec![255;32];
        cast_address_word: "halt uint(self());", 0 => [vec![0;12],runtime::VM.to_vec()].concat();
        cast_address_bytes: "halt bytes(caller());", 0 => bytes(&runtime::USER);
        cast_uint_bytes: "halt bytes(callvalue());", 258 => bytes(&word(258));
        cast_bytes_address: "halt address(bytes(caller()));", 0 => runtime::USER.to_vec();
        cast_bytes_signed: "halt sint(bytes(callvalue()));", 42 => signed(42);
        cast_bytes_bool: "halt bool(slice(0x00ff,callvalue(),1));", 1 => vec![1];
        cast_bool_bytes: "halt bytes(callvalue()>0);", 1 => bytes(&[1]);
    }

    traps! {
        explicit_revert: "revert;", 0;
        divide_zero: "halt 7/callvalue();", 0;
        modulo_zero: "halt 7%callvalue();", 0;
        signed_divide_zero: "halt -7/sint(callvalue());", 0;
        signed_modulo_zero: "halt -7%sint(callvalue());", 0;
        wrong_uint_size: "halt uint(slice(bytes(callvalue()),0,callvalue()));", 31;
        wrong_signed_size: "halt sint(slice(bytes(callvalue()),0,callvalue()));", 1;
        wrong_bool_size: "halt bool(slice(0xaaaa,0,callvalue()));", 2;
        wrong_address_size: "halt address(slice(bytes(self()),0,callvalue()));", 19;
    }

    #[test]
    fn explicit_revert_propagates_exact_payload() {
        expect("uint x=callvalue(); revert x; halt;", 73, Reverted(word(73)));
        expect("revert 'no';", 0, Reverted(bytes(b"no")));
    }

    #[test]
    fn independent_emissions_are_deterministic() {
        let source = "uint x=callvalue(); if(x==0){revert;} halt x+1;";
        let first = emit(source);
        assert_eq!(first, emit(source));
        assert_eq!(execute(&first, 3), Returned(word(4)));
        assert_eq!(execute(&first, 0), Reverted(vec![]));
    }
}

mod control {
    use super::*;

    returns! {
        inner_scope_updates_outer: "uint n=callvalue(); {uint step=3; n=n+step;} halt n;", 2 => word(5);
        local_cleanup: "uint n=7; {bytes b=bytes(callvalue()); bool flag=true; n=n+len(b);} halt n;", 0 => word(39);
        if_without_else: "uint n=3; if(callvalue()>1){n=5;} halt n;", 1 => word(3);
        else_if: "if(callvalue()==0){halt 0;}else if(callvalue()==1){halt 1;}else{halt 2;}", 1 => word(1);
        nested_branch: "if(callvalue()>0){if(callvalue()==3){halt 7;} revert;} halt 0;", 3 => word(7);
        short_and: "halt callvalue()!=0 && 1/callvalue()==1;", 0 => vec![0];
        short_or: "halt callvalue()==0 || 1/callvalue()==1;", 0 => vec![1];
        guarded_loop: "uint i=0; while{if(i==callvalue()){break;} i=i+1;} halt i;", 0 => word(0);
        continue_cleans_locals: "uint i=0; uint s=0; while{ i=i+1; bytes b=bytes(i); if(i>callvalue()){break;} if(i%2==0){continue;} s=s+i;} halt s;", 5 => word(9);
        nested_break: "uint i=0; uint n=0; while{if(i==callvalue()){break;} i=i+1; while{n=n+1;break;} n=n+2;} halt n;", 4 => word(12);
        forward_call: "halt sub(11,callvalue()); fn sub(uint a,uint b)->uint{return a-b;}", 4 => word(7);
        explicit_void_return: "fn f(){return; revert;} f(); halt 1;", 0 => word(1);
        implicit_void_return: "fn f(){uint x=1;} f(); halt 2;", 0 => word(2);
        nested_calls: "fn f(uint x)->uint{return x+3;} fn g(uint x)->uint{return f(x)*2;} halt f(g(f(callvalue())));", 1 => word(17);
        early_return_in_loop: "fn f(uint n)->uint{while{if(n==0){return 9;} n=n-1;}} halt f(callvalue());", 3 => word(9);
        halt_crosses_frames: "fn f(){halt 4;} fn g(){f();} g(); revert;", 0 => word(4);
        recursion: "fn fact(uint n)->uint{if(n==0){return 1;} return n*fact(n-1);} halt fact(callvalue());", 6 => word(720);
        mutual_recursion: "fn even(uint n)->bool{if(n==0){return true;}return odd(n-1);} fn odd(uint n)->bool{if(n==0){return false;}return even(n-1);} halt even(callvalue());", 7 => vec![0];
        overloaded_symbols: "fn f(bool x)->uint{return 9;} fn f(uint x)->uint{return x+1;} halt f(true)+f(callvalue());", 2 => word(12);
        tuple_return: "fn pair(uint x)->(uint a,bool b){return (x+1,x>0);} (uint n,bool ok)=pair(callvalue()); if(ok){halt n;} revert;", 5 => word(6);
        dynamic_frame: "fn pair(bytes x)->(bytes a,bytes b){return (concat(x,'!'),x);} uint n=callvalue(); (bytes p,bytes q)=pair('abc'); halt concat(q,p);", 7 => bytes(b"abcabc!");
        discard_results: "fn f()->(bytes x,bool y){return ('hello',true);} uint n=callvalue(); f(); f(); halt n;", 11 => word(11);
        no_function_fallthrough: "fn f(){revert;} uint n=1;", 0 => vec![];
    }

    traps! {
        required_and_rhs: "halt callvalue()==0 && 1/callvalue()==1;", 0;
        required_or_rhs: "halt callvalue()!=0 || 1/callvalue()==1;", 0;
    }

    #[test]
    fn revert_crosses_frames() {
        expect("fn f(bytes x){revert x;} fn g(){f('stop');} g(); halt;", 0, Reverted(bytes(b"stop")));
    }

    #[test]
    fn forward_jump_skips_large_variable_length_body() {
        let source = format!("if(callvalue()==0){{halt '{}';}} halt 7;", "λ".repeat(400));
        let program = emit(&source);
        assert_eq!(execute(&program, 1), Returned(word(7)));
        assert_eq!(execute(&program, 0), Returned(bytes("λ".repeat(400).as_bytes())));
    }

    #[test]
    fn imported_functions_link_once_and_imported_statements_do_not_execute() {
        let program = emit_with("import a from 'lib/a.mul'; import b from 'b.mul'; halt a.run(b.run(callvalue()));", &[
            ("lib/a.mul","import m from '../shared.mul'; export fn run(uint x)->uint{return m.inc(x)*2;} revert;"),
            ("b.mul","import m from 'shared.mul'; export fn run(uint x)->uint{return m.inc(x)+3;}"),
            ("shared.mul","fn step()->uint{return 1;} export fn inc(uint x)->uint{return x+step();}"),
        ]);
        assert_eq!(execute(&program, 2), Returned(word(14)));
    }
}

mod values {
    use super::*;

    returns! {
        empty_bytes_have_prefix: "halt 0x;", 0 => bytes(&[]);
        utf8_byte_length: "halt len('é🦀');", 0 => word(6);
        zero_bytes_preserved: "halt 0x000100;", 0 => bytes(&[0,1,0]);
        concatenation: "halt concat('ab',concat('λ','!'));", 0 => bytes("abλ!".as_bytes());
        unicode_slice_is_bytes: "halt slice('é🦀',callvalue(),4);", 2 => bytes("🦀".as_bytes());
        end_slice: "halt slice('abc',callvalue(),0);", 3 => bytes(&[]);
        growing_slot: "bytes a='x'; uint n=callvalue(); bytes b='end'; a=concat(a,b); halt concat(a,bytes(n));", 3 => bytes(&[b"xend".to_vec(), word(3)].concat());
        shrinking_slot: "bytes a='abcdef'; uint n=callvalue(); bytes b='xyz'; a=slice(a,0,n); halt concat(a,b);", 2 => bytes(b"abxyz");
        copy_does_not_alias: "bytes a='abc'; bytes b=a; a='xyz'; halt b;", 0 => bytes(b"abc");
        equality_checks_length: "bytes a=slice('ab',0,callvalue()); halt a=='ab';", 1 => vec![0];
        equal_bytes: "halt slice('abcd',1,callvalue())=='bc';", 2 => vec![1];
        dynamic_hash: "halt keccak(slice('abc',0,callvalue()));", 3 => bytes(&Keccak256::digest(b"abc"));
        fixed_layout: "bool[3] a=[true,false,true]; halt a;", 0 => vec![1,0,1];
        dynamic_count: "uint[] xs=[1,2]; halt xs;", 0 => prefixed(2,&[word(1),word(2)].concat());
        variable_fixed_array: "bytes[2] xs=['a','bc']; halt xs;", 0 => bytes(&[bytes(b"a"),bytes(b"bc")].concat());
        empty_dynamic: "uint[] xs=uint[](); halt xs;", 0 => prefixed(0,&[]);
        fixed_slice: "uint[3] a=[4,5,6]; uint[] b=slice(a,callvalue(),2); halt b;", 1 => prefixed(2,&[word(5),word(6)].concat());
        concat_arrays: "bool[] a=[true]; bool[] b=[false,true]; halt concat(a,b);", 0 => prefixed(3,&[1,0,1]);
        push_pop: "uint[] a=uint[](); push(a,7); push(a,8); pop(a); halt a[0]+len(a);", 0 => word(8);
        nested_index: "uint[][] rows=[[1],[2,3]]; rows[0]=[8,9,10]; halt rows[1][callvalue()];", 1 => word(3);
        nested_splice: "bytes[] a=['x','z']; push(a,'tail'); a[0]='longer'; pop(a); halt a;", 0 => prefixed(2,&[bytes(b"longer"),bytes(b"z")].concat());
        array_copy: "uint[] a=[1,2]; uint[] b=a; b[0]=9; push(b,3); halt a[0]+len(a);", 0 => word(3);
        array_param_copy: "fn f(uint[] a){a[0]=7;push(a,3);} uint[] xs=[1]; f(xs); halt xs[0];", 0 => word(1);
        array_equality: "uint[] a=[1,2]; uint[] b=[1,callvalue()]; halt a==b;", 2 => vec![1];
        fixed_struct_layout: "struct P {bool b; address a; uint n;} halt P(true,caller(),callvalue());", 9 => [vec![1],runtime::USER.to_vec(),word(9)].concat();
        dynamic_struct_layout: "struct P {bool b; bytes x;} halt P(true,'abc');", 0 => bytes(&[vec![1],bytes(b"abc")].concat());
        struct_mutation: "struct P {bytes x; uint n;} P p=P('abc',7); P q=p; q.x='longer'; q.n=2; halt p.n+q.n+len(q.x);", 0 => word(15);
        array_of_structs: "struct P {bytes x; uint n;} P[] a=[P('a',1),P('b',2)]; a[0].x='larger'; a[1].n=callvalue(); halt a[1].n;", 17 => word(17);
        struct_of_arrays: "struct S {uint[] xs; bool ok;} S s=S(uint[](),true); push(s.xs,callvalue()); if(s.ok){halt s.xs[0];} revert;", 42 => word(42);
        nested_struct_copy: "struct A {bytes x;} struct B {A a;} B b=B(A('x')); B c=b; c.a.x='new'; halt b.a.x;", 0 => bytes(b"x");
    }

    traps! {
        invalid_slice_end: "halt slice('abc',callvalue(),2);", 2;
        overflowing_slice_end: "halt slice('abc',callvalue()-1,1);", 0;
        oversized_slice_start: "halt slice('abc',callvalue(),0);", 4294967296;
        invalid_array_read: "uint[] xs=[1]; halt xs[callvalue()];", 1;
        invalid_array_write: "uint[] xs=[1]; xs[callvalue()]=0; halt;", 1;
        invalid_fixed_index: "uint[2] xs=[1,2]; halt xs[callvalue()];", 2;
        invalid_array_slice: "bool[] xs=[true]; halt slice(xs,0,callvalue());", 2;
        pop_empty: "uint[] xs=uint[](); pop(xs);", 0;
        pop_after_last_removed: "uint[] xs=[1]; pop(xs); pop(xs);", 0;
    }
}

mod external {
    use super::*;
    use runtime::{VM, USER, MINER, ECHO, ECHO_CODE, FAIL, COUNTER};

    returns! {
        self_address: "halt self();", 0 => VM.to_vec();
        caller: "halt caller();", 0 => USER.to_vec();
        origin: "halt origin();", 0 => USER.to_vec();
        call_value: "halt callvalue();", 91 => word(91);
        coinbase: "halt coinbase();", 0 => MINER.to_vec();
        block_number: "halt number();", 0 => word(1000);
        chain_id: "halt chainid();", 0 => word(31337);
        base_fee: "halt basefee();", 0 => word(7);
        gas_price: "halt gasprice();", 0 => word(11);
        remaining_gas: "halt gas()>0 && gas()<gaslimit();", 0 => vec![1];
        gas_limit: "halt gaslimit();", 0 => word(30_000_000);
        timestamp: "halt timestamp();", 0 => word(1_700_000_000);
        randomness: "halt prevrandao();", 0 => vec![0x88;32];
        previous_hash: "halt blockhash(number()-1);", 0 => bytes(&[0x77;32]);
        unavailable_hash: "halt blockhash(number());", 0 => bytes(&[0;32]);
        self_balance: "halt balance(self());", 73 => word(73);
        account_balance: &format!("halt balance({});",literal(&ECHO)), 0 => word(123);
        code_length: &format!("halt extcodesize({});",literal(&ECHO)), 0 => word(7);
        code_hash: &format!("halt extcodehash({});",literal(&ECHO)), 0 => bytes(&Keccak256::digest(revm::primitives::hex::decode(ECHO_CODE).unwrap()));
        partial_code_zero_fill: &format!("halt extcodecopy({},5,4);",literal(&ECHO)), 0 => bytes(&[0x5f,0xf3,0,0]);
        successful_call: &format!("(bool ok,bytes data)=call({},0,0x001122); if(!ok){{revert;}} halt data;",literal(&ECHO)), 0 => bytes(&[0,17,34]);
        failed_call_returns_payload: &format!("(bool ok,bytes data)=call({},0,'reason'); if(ok){{revert;}} halt data;",literal(&FAIL)), 0 => bytes(b"reason");
        empty_return: "(bool ok,bytes data)=call(coinbase(),0,0x); if(!ok){revert;} halt data;", 0 => bytes(&[]);
        value_forwarded: &format!("address target={}; call(target,callvalue(),0x); halt balance(target);",literal(&ECHO)), 19 => word(142);
        reverted_value_restored: &format!("call({},callvalue(),0x); halt balance(self());",literal(&FAIL)), 19 => word(19);
        dependent_calls: &format!("address target={}; (bool ok,bytes a)=call(target,0,bytes(callvalue())); (bool success,bytes b)=call(target,0,concat(a,'!')); halt b;",literal(&ECHO)), 12 => bytes(&[word(12),vec![33]].concat());
        stateful_calls_execute_in_order: &format!("address t={}; (bool ok,bytes a)=call(t,0,0x); (bool done,bytes b)=call(t,0,0x); halt uint(a)*10+uint(b);",literal(&COUNTER)), 0 => word(12);
        create_installs_code: "(bool ok,address a)=create(0,0x60015ff3); if(!ok){revert;} halt extcodesize(a);", 0 => word(1);
        create_forwards_value: "(bool ok,address a)=create(callvalue(),0x60015ff3); if(!ok){revert;} halt balance(a);", 7 => word(7);
        create_failure: "(bool ok,address a)=create(0,0x5f5ffd); halt !ok && uint(a)==0;", 0 => vec![1];
        create2_collision: "bytes salt=bytes(callvalue()); (bool ok,address a)=create2(salt,0,0x60015ff3); (bool again,address b)=create2(salt,0,0x60015ff3); halt ok && !again && uint(b)==0;", 1 => vec![1];
    }

    #[test]
    fn create2_address_uses_vm_salt_and_initcode_hash() {
        let mut input = vec![0xff];
        input.extend(VM);
        input.extend(word(42));
        input.extend(Keccak256::digest([0x60,1,0x5f,0xf3]));
        let expected = Keccak256::digest(input)[12..].to_vec();
        expect("(bool ok,address a)=create2(bytes(callvalue()),0,0x60015ff3); if(!ok){revert;} halt a;", 42, Returned(expected));
    }

    #[test]
    fn invalid_dynamic_salt_reverts() {
        expect("bytes salt=slice(bytes(self()),0,callvalue()); create2(salt,0,0x00);", 20, Reverted(vec![]));
    }

    #[test]
    fn short_circuit_skips_external_side_effects() {
        let source = format!("fn bump()->bool{{(bool ok,bytes data)=call({},0,0x); return ok;}}
        bool flag=callvalue()>0 && bump(); (bool ok,bytes ret)=call({},0,0x); halt uint(ret);",
            literal(&COUNTER),literal(&COUNTER));
        let program = emit(&source);
        assert_eq!(execute(&program, 0), Returned(word(1)));
        assert_eq!(execute(&program, 1), Returned(word(2)));
    }
}

mod abi {
    use super::*;
    use ethabi::{Token, encode};

    const TOKEN: &str = r#"[
    {"type":"function","name":"transfer","stateMutability":"nonpayable","inputs":[{"name":"to","type":"address"},{"name":"amount","type":"uint256"}],"outputs":[{"name":"ok","type":"bool"}]},
    {"type":"function","name":"read","stateMutability":"view","inputs":[],"outputs":[{"name":"n","type":"uint256"},{"name":"data","type":"bytes"}]},
    {"type":"function","name":"read","stateMutability":"view","inputs":[{"name":"who","type":"address"}],"outputs":[{"name":"n","type":"uint256"}]},
    {"type":"constructor","stateMutability":"nonpayable","inputs":[{"name":"n","type":"uint256"}]},
    {"type":"error","name":"Failed","inputs":[{"name":"code","type":"uint256"}]}
]"#;

    fn token_program(body: &str) -> Vec<u8> {
        emit_with(&format!("import t from 'token.json'; {body}"), &[("token.json",TOKEN)])
    }

    fn encoded(expr: &str, value: u128, expected: &[Token]) {
        expect(&format!("halt {expr};"), value, Returned(bytes(&encode(expected))));
    }

    #[test]
    fn selector_is_exactly_four_bytes() {
        let code = token_program("halt t.transfer(address,uint256).selector;");
        assert_eq!(execute(&code,0), Returned(bytes(&[0xa9,0x05,0x9c,0xbb])));
    }

    #[test]
    fn function_prefix_and_arguments() {
        let code = token_program("halt t.transfer(address,uint256).encode(caller(),callvalue());");
        let mut expected = vec![0xa9,0x05,0x9c,0xbb];
        expected.extend(encode(&[Token::Address(runtime::USER.into()),Token::Uint(42.into())]));
        assert_eq!(execute(&code,42), Returned(bytes(&expected)));
    }

    #[test]
    fn constructor_has_no_selector() {
        let code = token_program("halt t.constructor(uint256).encode(callvalue());");
        assert_eq!(execute(&code,9), Returned(bytes(&word(9))));
    }

    #[test]
    fn custom_error_includes_selector() {
        let code = token_program("revert t.Failed(uint256).encode(callvalue());");
        let mut expected = Keccak256::digest(b"Failed(uint256)")[..4].to_vec();
        expected.extend(word(3));
        assert_eq!(execute(&code,3), Reverted(bytes(&expected)));
    }

    #[test]
    fn overloaded_function_decodes_outputs_without_selector() {
        let raw = encode(&[Token::Uint(13.into()), Token::Bytes(vec![1,2,3])]);
        let program = token_program(&format!("(uint n,bytes data)=t.read().decode({});
        uint x=t.read(address).decode(bytes(callvalue())); halt n+x+len(data);", literal(&raw)));
        assert_eq!(execute(&program,7), Returned(word(23)));
    }

    #[test]
    fn empty_tuple_has_no_payload() {
        encoded("().encode()",0,&[]);
    }

    #[test]
    fn static_widths_padding_and_sign_extension() {
        encoded("(uint8,int8,bool,address,bytes3).encode(callvalue(),-7,true,self(),0x010203)",255,&[
            Token::Uint(255.into()), Token::Int(ethabi::Int::from_big_endian(&signed(-7))),
            Token::Bool(true), Token::Address(runtime::VM.into()), Token::FixedBytes(vec![1,2,3]),
        ]);
    }

    #[test]
    fn dynamic_offsets_are_relative_to_tuple_start() {
        encoded("(bytes,uint256,string,bytes).encode(0x,callvalue(),'🦀',bytes(callvalue()))",73,&[
            Token::Bytes(vec![]),Token::Uint(73.into()),Token::String("🦀".into()),Token::Bytes(word(73)),
        ]);
    }

    #[test]
    fn fixed_and_dynamic_arrays() {
        encoded("(uint256[2],bytes[]).encode([callvalue(),9],['a','bc'])",5,&[
            Token::FixedArray(vec![Token::Uint(5.into()), Token::Uint(9.into())]),
            Token::Array(vec![Token::Bytes(vec![97]), Token::Bytes(vec![98,99])]),
        ]);
    }

    #[test]
    fn dynamic_struct_gets_single_slot_tuple_wrapper() {
        let source = "struct S {uint n; bytes data;} S s=S(callvalue(),'abc'); halt ((uint256,bytes)).encode(s);";
        let expected = encode(&[Token::Tuple(vec![Token::Uint(5.into()),Token::Bytes(b"abc".to_vec())])]);
        expect(source,5,Returned(bytes(&expected)));
    }

    #[test]
    fn nested_dynamic_struct_array() {
        let source = "struct S {uint n; bytes data;} S[] xs=[S(1,'a'),S(callvalue(),'bc')]; halt ((uint256,bytes)[]).encode(xs);";
        let expected = encode(&[Token::Array(vec![
            Token::Tuple(vec![Token::Uint(1.into()),Token::Bytes(b"a".to_vec())]),
            Token::Tuple(vec![Token::Uint(2.into()),Token::Bytes(b"bc".to_vec())]),
        ])]);
        expect(source,2,Returned(bytes(&expected)));
    }

    #[test]
    fn decode_nested_dynamic_elements() {
        let data = encode(&[Token::Array(vec![Token::Bytes(vec![1]),Token::Bytes(vec![2,3])])]);
        expect(&format!("bytes[] a=(bytes[]).decode({}); halt a[callvalue()];", literal(&data)),1,Returned(bytes(&[2,3])));
    }

    #[test]
    fn decode_signed_and_fixed_bytes() {
        let data = encode(&[Token::Int(ethabi::Int::from_big_endian(&signed(-2))),Token::FixedBytes(vec![1,2])]);
        expect(&format!("(sint n,bytes b)=(int8,bytes2).decode({}); halt concat(bytes(n),b);",literal(&data)),0,
            Returned(bytes(&[signed(-2),vec![1,2]].concat())));
    }

    #[test]
    fn dependent_encode_call_decode() {
        let source = format!("bytes input=(uint256,bytes).encode(callvalue(),'abc');
        (bool ok,bytes data)=call({},0,input); if(!ok){{revert data;}}
        (uint n,bytes b)=(uint256,bytes).decode(data); halt n+len(b);",literal(&runtime::ECHO));
        expect(&source,7,Returned(word(10)));
    }

    traps! {
        unsigned_width: "halt (uint8).encode(callvalue());", 256;
        signed_upper: "halt (int8).encode(sint(callvalue()));", 128;
        signed_lower: "halt (int8).encode(-sint(callvalue()));", 129;
        fixed_bytes_length: "halt (bytes2).encode(slice('abc',0,callvalue()));", 3;
        unsigned_decode_width: "uint n=(uint8).decode(bytes(callvalue())); halt n;", 256;
        signed_decode_extension: "sint n=(int8).decode(bytes(callvalue())); halt n;", 255;
        noncanonical_bool: "bool b=(bool).decode(bytes(callvalue())); halt b;", 2;
        truncated_head: "uint n=(uint256).decode(slice(bytes(callvalue()),0,callvalue())); halt n;", 31;
        offset_beyond_payload: "bytes b=(bytes).decode(bytes(callvalue())); halt b;", 4096;
        missing_dynamic_payload: "bytes b=(bytes).decode(concat(bytes(callvalue()),bytes(callvalue()))); halt b;", 32;
        oversized_dynamic_length: "bytes b=(bytes).decode(concat(bytes(32),bytes(callvalue()-1))); halt b;", 0;
    }
}

mod properties {
    use super::*;
    use ethabi::{Token, encode};
    use proptest::prelude::*;
    use std::sync::OnceLock;

    fn cached(cache: &'static OnceLock<Vec<u8>>, source: &str, value: u128, expected: Outcome) {
        let program = cache.get_or_init(|| emit(source));
        assert_eq!(execute(program, value), expected, "{source} with callvalue={value}");
    }

    fn payload() -> impl Strategy<Value = Vec<u8>> {
        prop_oneof![
            prop::collection::vec(any::<u8>(),0..100),
            prop::sample::select(vec![0usize,1,19,20,21,31,32,33,63,64,65,255,256])
                .prop_flat_map(|n| prop::collection::vec(any::<u8>(),n)),
        ]
    }

    fn arithmetic() -> impl Strategy<Value = (String, u128)> {
        (0u32..1000).prop_map(|n| (n.to_string(),u128::from(n)))
            .prop_recursive(4,32,2,|inner| {
                (inner.clone(),inner,prop::sample::select(vec!["+", "^", "|", "&"]))
                    .prop_map(|((a,x),(b,y),op)| {
                        let result = match op {
                            "+" => x+y,
                            "^" => x^y,
                            "|" => x|y,
                            "&" => x&y,
                            _ => unreachable!(),
                        };
                        (format!("({a}{op}{b})"),result)
                    })
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 64,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn generated_expression_with_runtime_operand((expr,n) in arithmetic(), x in any::<u64>()) {
            expect(&format!("halt callvalue()+{expr};"), x.into(), Returned(word(n+u128::from(x))));
        }

        #[test]
        fn runtime_multiplication_preserves_high_bits(x in any::<u64>(), y in any::<u64>()) {
            expect(&format!("halt callvalue()*{y};"),x.into(),Returned(word(u128::from(x)*u128::from(y))));
        }

        #[test]
        fn division_and_modulo_match_integer_arithmetic(x in any::<u64>(), d in 1u32..=u32::MAX) {
            let d = u64::from(d);
            let source = format!("halt concat(bytes(callvalue()/{d}),bytes(callvalue()%{d}));");
            let expected = [word((x/d).into()),word((x%d).into())].concat();
            expect(&source,x.into(),Returned(bytes(&expected)));
        }

        #[test]
        fn signed_remainders_keep_dividend_sign(x in any::<u32>(), d in 1u32..=u32::MAX) {
            expect(&format!("halt -sint(callvalue())%sint({d});"),x.into(),Returned(signed(-i128::from(x%d))));
        }

        #[test]
        fn shifts_keep_only_low_byte(n in any::<u16>()) {
            static PROGRAM: OnceLock<Vec<u8>> = OnceLock::new();
            let bit = usize::from(n & 255);
            let mut result = vec![0u8;32];
            result[31-bit/8] = 1 << (bit%8);
            cached(&PROGRAM,"halt 1<<callvalue();",n.into(),Returned(result));
        }

        #[test]
        fn arbitrary_branch_targets_do_not_execute_dead_code(n in any::<u16>(), size in 0usize..300) {
            let source = format!("if(callvalue()%2==0){{halt callvalue();}}else{{revert '{}';}}","x".repeat(size));
            let expected = if n%2 == 0 { Returned(word(n.into())) } else { Reverted(bytes(&vec![b'x';size])) };
            expect(&source,n.into(),expected);
        }

        #[test]
        fn fibonacci_matches_iterative_model(n in 0u32..=30) {
            static PROGRAM: OnceLock<Vec<u8>> = OnceLock::new();
            let mut a = 0u128;
            let mut b = 1u128;
            for _ in 0..n {
                (a,b) = (b,a+b);
            }
            cached(&PROGRAM,"uint a=0; uint b=1; uint i=0; while{if(i==callvalue()){break;}
            uint c=a+b; a=b; b=c; i=i+1;} halt a;",n.into(),Returned(word(a)));
        }

        #[test]
        fn recursive_frames_preserve_caller_locals(n in 0u32..15) {
            static PROGRAM: OnceLock<Vec<u8>> = OnceLock::new();
            let sum: u128 = (0..=n).map(u128::from).sum();
            cached(&PROGRAM,"fn sum(uint n)->uint{if(n==0){return 0;} uint k=n;
            uint rest=sum(n-1); return rest+k;} halt sum(callvalue());",n.into(),Returned(word(sum)));
        }

        #[test]
        fn byte_literals_preserve_lengths_and_contents(data in payload()) {
            expect(&format!("bytes b={}; halt b;",literal(&data)),0,Returned(bytes(&data)));
        }

        #[test]
        fn dynamic_splice_preserves_adjacent_values(a in payload(), b in payload(), tail in payload()) {
            let source = format!("bytes a={}; uint n=callvalue(); bytes tail={}; a={};
            halt concat(concat(a,bytes(n)),tail);",literal(&a),literal(&tail),literal(&b));
            expect(&source,37,Returned(bytes(&[b,word(37),tail].concat())));
        }

        #[test]
        fn runtime_slice_obeys_half_open_bounds(data in payload(), start in 0usize..110, len in 0usize..40) {
            let source = format!("bytes raw={}; halt slice(raw,callvalue(),{len});",literal(&data));
            let expected = match data.get(start..start+len) {
                Some(slice) => Returned(bytes(slice)),
                None => Reverted(vec![]),
            };
            expect(&source,start as u128,expected);
        }

        #[test]
        fn dynamic_array_updates_preserve_other_elements(values in prop::collection::vec(any::<u16>(),1..12), offset in any::<u8>()) {
            let index = usize::from(offset)%values.len();
            let items = values.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
            let source = format!("uint[] xs=[{items}]; xs[callvalue()]=99; halt xs;");
            let raw: Vec<u8> = values.iter().enumerate().flat_map(|(i,n)| {
                word(if i==index {99} else {u128::from(*n)})
            }).collect();
            expect(&source,index as u128,Returned(prefixed(values.len(),&raw)));
        }

        #[test]
        fn keccak_of_runtime_bytes_matches_rust(n in any::<u64>()) {
            static PROGRAM: OnceLock<Vec<u8>> = OnceLock::new();
            let hash = Keccak256::digest(word(n.into()));
            cached(&PROGRAM,"halt keccak(bytes(callvalue()));",n.into(),Returned(bytes(&hash)));
        }

        #[test]
        fn echo_returns_arbitrary_binary_data(data in payload()) {
            let source = format!("bytes x={}; (bool ok,bytes ret)=call({},0,x); if(!ok){{revert;}} halt ret;",
                literal(&data),literal(&runtime::ECHO));
            expect(&source,0,Returned(bytes(&data)));
        }

        #[test]
        fn failed_calls_keep_revert_bytes(data in payload()) {
            let source = format!("bytes x={}; (bool ok,bytes ret)=call({},0,x); if(ok){{revert;}} halt ret;",
                literal(&data),literal(&runtime::FAIL));
            expect(&source,0,Returned(bytes(&data)));
        }

        #[test]
        fn dynamic_abi_encoding_matches_ethabi(data in payload(), n in any::<u64>()) {
            let source = format!("bytes b={}; halt (bytes,uint256).encode(b,callvalue());",literal(&data));
            let expected = encode(&[Token::Bytes(data),Token::Uint(n.into())]);
            expect(&source,n.into(),Returned(bytes(&expected)));
        }

        #[test]
        fn decode_independent_abi_payload(data in payload(), flag in any::<bool>()) {
            let raw = encode(&[Token::Bool(flag),Token::Bytes(data.clone())]);
            let source = format!("(bool flag,bytes b)=(bool,bytes).decode({}); halt concat(bytes(flag),b);",literal(&raw));
            expect(&source,0,Returned(bytes(&[vec![u8::from(flag)],data].concat())));
        }

        #[test]
        fn narrow_abi_boundary(n in 0u16..512) {
            static PROGRAM: OnceLock<Vec<u8>> = OnceLock::new();
            let expected = if n<=255 { Returned(bytes(&word(n.into()))) } else { Reverted(vec![]) };
            cached(&PROGRAM,"halt (uint8).encode(callvalue());",n.into(),expected);
        }

        #[test]
        fn semantically_equivalent_programs_produce_identical_results(x in any::<u64>()) {
            static A: OnceLock<Vec<u8>> = OnceLock::new();
            static B: OnceLock<Vec<u8>> = OnceLock::new();
            let expected = u128::from(x)*3+2;
            cached(&A,"halt callvalue()*3+2;",x.into(),Returned(word(expected)));
            cached(&B,"fn f(uint a)->uint{return a+a+a;} uint y=callvalue(); halt 2+f(y);",x.into(),Returned(word(expected)));
        }
    }
}

