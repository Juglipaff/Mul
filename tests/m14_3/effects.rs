use super::*;

cases! {
    unused_initializer: &counter("uint x=tick();halt tick();"), 0 => Returned(word(2));
    overwritten_initializer: &counter("uint x=tick();x=7;halt x*10+tick();"), 0 => Returned(word(72));
    overwritten_assignment: &counter("uint x=0;x=tick();x=tick();halt x*10+tick();"), 0 => Returned(word(23));
    discarded_result: &counter("tick();halt tick();"), 0 => Returned(word(2));
    multiplied_by_zero: &counter("uint x=tick()*0;halt tick();"), 0 => Returned(word(2));
    eager_binary_operands: &counter("uint x=tick()+tick()*tick();halt tick();"), 0 => Returned(word(4));
    eager_boolean_operands: &counter("bool unused=(tick()>0) | (tick()>0);halt tick();"), 0 => Returned(word(3));
    discarded_array: &counter("uint[] xs=[tick(),tick(),tick()];halt tick();"), 0 => Returned(word(4));
    discarded_struct: &counter("struct S {uint n;bytes data;}S x=S(tick(),bytes(tick()));halt tick();"), 0 => Returned(word(3));
    discarded_fields: &counter("struct S {uint n;uint m;}uint x=S(tick(),tick()).m;halt tick();"), 0 => Returned(word(3));
    discarded_hash: &counter("keccak(bytes(tick()));halt tick();"), 0 => Returned(word(2));
    discarded_concat: &counter("concat(bytes(tick()),bytes(tick()));halt tick();"), 0 => Returned(word(3));
    discarded_abi: &counter("bytes x=(uint256,bytes).encode(tick(),bytes(tick()));halt tick();"), 0 => Returned(word(3));
    discarded_length: &counter("uint x=len([tick(),tick()]);halt tick();"), 0 => Returned(word(3));
    discarded_constant_length: &counter("uint x=len(keccak(bytes(tick())));halt tick();"), 0 => Returned(word(2));
    unused_parameter: &counter("fn first(uint a,uint b)->uint{return a;}halt first(tick(),tick())*10+tick();"), 0 => Returned(word(13));
    unused_parameter_of_discarded_pure_call: &counter("fn ignore(uint x)->uint{return 1;}ignore(tick());halt tick();"), 0 => Returned(word(2));
    side_effect_hidden_by_call_chain: &counter("fn leaf()->uint{return tick();}fn mid()->uint{return leaf();}mid();halt tick();"), 0 => Returned(word(2));
    tuple_fully_unused: &counter("fn pair()->(uint a,uint b){return (tick(),tick());}
        (uint left,uint right)=pair();halt tick();"), 0 => Returned(word(3));
    tuple_first_unused: &counter("fn pair()->(uint a,uint b){return (tick(),tick());}
        (uint left,uint right)=pair();halt right*10+tick();"), 0 => Returned(word(23));
    tuple_second_unused: &counter("fn pair()->(uint a,uint b){return (tick(),tick());}
        (uint left,uint right)=pair();halt left*10+tick();"), 0 => Returned(word(13));
    dead_indexed_write: &counter("uint[] a=[0];a[tick()-1]=tick();halt tick();"), 0 => Returned(word(3));
    dead_push_argument: &counter("uint[] a=uint[]();push(a,tick());halt tick();"), 0 => Returned(word(2));
    empty_branch_condition: &counter("if(tick()==1){}else{}halt tick();"), 0 => Returned(word(2));
    dead_branches_live_condition: &counter("uint x=0;if(tick()>0){x=1;}else{x=2;}halt tick();"), 0 => Returned(word(2));
    effect_before_break: &counter("while{uint unused=tick();break;}halt tick();"), 0 => Returned(word(2));
    effect_in_loop_test: &counter("while{if(tick()==4){break;}}halt tick();"), 0 => Returned(word(5));
    discarded_call_moves_value: &format!("call({},callvalue(),0x);halt balance(self());",literal(&runtime::ECHO)), 7 => Returned(word(0));
    unused_external_tuple: &format!("(bool ok,bytes data)=call({},callvalue(),0x);halt balance({});",literal(&runtime::ECHO),literal(&runtime::ECHO)), 8 => Returned(word(131));
    failed_call_still_evaluates_inputs: &counter(&format!("call({},0,bytes(tick()));halt tick();",literal(&runtime::FAIL))), 0 => Returned(word(2));
    discarded_creation: "create(callvalue(),0x60015ff3);halt balance(self());", 7 => Returned(word(0));
    discarded_create2_causes_collision: "bytes salt=bytes(callvalue());create2(salt,0,0x60015ff3);
        (bool ok,address a)=create2(salt,0,0x60015ff3);halt ok;", 3 => Returned(vec![0]);
    first_fault_is_left: "fn fail()->uint{revert 'left';}uint unused=fail()+1/callvalue();halt;", 0 => Reverted(bytes(b"left"));
    first_fault_is_guard: "fn fail()->uint{revert 'right';}uint unused=1/callvalue()+fail();halt;", 0 => Reverted(vec![]);
    target_check_precedes_rhs: "fn fail()->uint{revert 'rhs';}uint[] xs=[1];xs[callvalue()]=fail();halt;", 1 => Reverted(vec![]);
    discarded_revert_data: &counter("uint ignored=tick();revert bytes(tick());"), 0 => Reverted(bytes(&word(2)));
    recursive_effects: &counter("fn walk(uint n){if(n==0){return;}tick();walk(n-1);}walk(4);halt tick();"), 0 => Returned(word(5));
    gas_observations_are_ordered: "uint before=gas();uint after=gas();halt before>after;", 0 => Returned(vec![1]);
}

#[test]
fn short_circuit_preserves_conditional_effects_for_discarded_results() {
    for (op,zero,one) in [("&&",2,1),("||",1,2)] {
        let source = counter(&format!("bool unused=(callvalue()==0) {op} (tick()>0);halt tick();"));
        run(&source,&[(0,Returned(word(zero))),(1,Returned(word(one)))]);
    }
}

#[test]
fn unused_call_can_terminate_or_return() {
    run("fn f(uint x)->uint{if(x==0){halt 3;}if(x==1){revert 4;}return 7;}f(callvalue());halt 5;",
        &[(0,Returned(word(3))),(1,Reverted(word(4))),(2,Returned(word(5)))]);
}

macro_rules! traps {
    ($($name:ident: $body:literal, $good:expr, $bad:expr;)+) => {$(
        #[test]
        fn $name() {
            let source = concat!($body,"halt 73;");
            run(source,&[($good,Returned(word(73))),($bad,Reverted(vec![]))]);
        }
    )+};
}

traps! {
    unused_division: "uint d=1/callvalue();", 2, 0;
    unused_modulo: "uint d=8%callvalue();", 5, 0;
    signed_division: "sint d= -9/sint(callvalue());", 3, 0;
    signed_remainder: "sint d= -9%sint(callvalue());", 2, 0;
    overwritten_trap: "uint x=9/callvalue();x=4;", 1, 0;
    unused_call_argument: "fn f(uint n){}f(5/callvalue());", 2, 0;
    discarded_function_with_trap: "fn f(uint n)->uint{return 9/n;}f(callvalue());", 3, 0;
    condition_with_empty_body: "if(7/callvalue()==1){}", 7, 0;
    short_circuit_and: "bool x=callvalue()!=0 && 1/(callvalue()-1)>0;", 0, 1;
    short_circuit_or: "bool x=callvalue()==0 || 1/(callvalue()-1)>0;", 0, 1;
    dynamic_index: "uint[] a=[3];uint unused=a[callvalue()];", 0, 1;
    fixed_index: "uint[2] a=[7,8];uint unused=a[callvalue()];", 1, 2;
    dead_write: "uint[] a=[1];a[callvalue()]=7;", 0, 1;
    nested_write: "uint[][] a=[[1]];a[callvalue()][0]=7;", 0, 1;
    nested_push: "uint[][] a=[[1]];push(a[callvalue()],2);", 0, 1;
    pop_underflow: "uint[] a=uint[]();if(callvalue()>0){push(a,9);}pop(a);", 1, 0;
    unused_slice: "slice('abc',callvalue(),2);", 1, 2;
    array_slice: "uint[] a=[1,2];slice(a,callvalue(),1);", 1, 2;
    cast_to_word: "uint n=uint(slice(bytes(uint(8)),0,callvalue()));", 32, 31;
    cast_to_address: "address a=address(slice(bytes(self()),0,callvalue()));", 20, 19;
    cast_to_bool: "bool b=bool(slice(0x0100,0,callvalue()));", 1, 2;
    abi_unsigned: "bytes data=(uint8).encode(callvalue());", 255, 256;
    abi_signed: "bytes data=(int8).encode(-sint(callvalue()));", 128, 129;
    abi_fixed_bytes: "bytes data=(bytes2).encode(slice('abc',0,callvalue()));", 2, 3;
    abi_array: "uint[] a=[1,callvalue()];bytes data=(uint8[]).encode(a);", 255, 256;
    invalid_bool: "bool b=(bool).decode(bytes(callvalue()));", 1, 2;
    unused_decoded_field: "(uint x,bool b)=(uint256,bool).decode(concat(bytes(uint(9)),bytes(callvalue())));if(x!=9){revert;}", 1, 2;
    invalid_create2_salt: "create2(slice(bytes(uint(1)),0,callvalue()),0,0x60015ff3);", 32, 31;
    unreachable_constant_divide: "if(callvalue()!=0){uint x=1/0;}", 0, 1;
}

#[test]
fn unused_dynamic_decode_still_requires_canonical_tails() {
    use ethabi::{Token,encode};
    let valid = encode(&[Token::Bytes(vec![1]),Token::Bytes(vec![2])]);
    let mut alias = valid.clone();
    alias[32..64].copy_from_slice(&word(64));
    let mut padding = valid.clone();
    *padding.last_mut().unwrap() = 1;
    let mut trailing = valid.clone();
    trailing.extend(word(0));
    let source = |payload: &[u8]| format!("(bytes a,bytes b)=(bytes,bytes).decode({});halt 7;",literal(payload));
    run(&source(&valid),&[(0,Returned(word(7)))]);
    for data in [alias,padding,trailing,valid[..valid.len()-32].to_vec()] {
        run(&source(&data),&[(0,Reverted(vec![]))]);
    }
}
