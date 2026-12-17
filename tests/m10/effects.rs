use super::*;

pub(super) fn counter(body: &str) -> String {
    format!("fn tick()->uint {{
        (bool ok,bytes data)=call({},0,0x);
        if(!ok){{revert 'counter';}}
        return uint(data);
    }}
    {body}", literal(&runtime::COUNTER))
}

cases! {
    array_length_evaluates_elements: &counter("uint n=len([tick(),tick()]); halt n*10+tick();"), 0 => Returned(word(23));
    fixed_array_length_evaluates_producer: &counter("fn pair()->uint[2]{return [tick(),tick()];} uint n=len(pair()); halt tick();"), 0 => Returned(word(3));
    hash_length_evaluates_operand: &counter("uint n=len(keccak(bytes(tick()))); halt n+tick();"), 0 => Returned(word(34));
    blockhash_length_evaluates_operand: &counter("uint n=len(blockhash(tick())); halt tick();"), 0 => Returned(word(2));
    codehash_length_evaluates_operand: &counter("fn target()->address{tick();return self();} uint n=len(extcodehash(target())); halt tick();"), 0 => Returned(word(2));
    constant_parent_keeps_child_effect: &counter("uint x=(len([tick()])+1)*3; halt x+tick();"), 0 => Returned(word(8));
    folded_comparison_keeps_effect: &counter("if(len([tick()])==1){halt tick();}revert;"), 0 => Returned(word(2));
    folded_operand_keeps_required_lhs: &counter("bool b=len([tick()])==1 || tick()>0; halt tick();"), 0 => Returned(word(2));
    skipped_and_has_no_effect: &counter("bool b=false && tick()>0; halt tick();"), 0 => Returned(word(1));
    skipped_or_has_no_effect: &counter("bool b=true || tick()>0; halt tick();"), 0 => Returned(word(1));
    required_rhs_runs_once: &counter("bool b=callvalue()==0 && tick()>0; halt tick();"), 0 => Returned(word(2));
    discarded_call_keeps_effect: &counter("tick(); tick(); halt tick();"), 0 => Returned(word(3));
    binary_left_before_right: &counter("halt tick()*10+tick();"), 0 => Returned(word(12));
    call_arguments_left_to_right: &counter("fn f(uint x,uint y)->uint{return x*10+y;} halt f(tick(),tick());"), 0 => Returned(word(12));
    nested_calls_do_not_repeat_arguments: &counter("fn twice(uint x)->uint{return x+x;} halt twice(tick())*10+tick();"), 0 => Returned(word(22));
    struct_fields_left_to_right: &counter("struct P {uint x;uint y;} P p=P(tick(),tick()); halt p.x*10+p.y;"), 0 => Returned(word(12));
    array_elements_left_to_right: &counter("uint[] a=[tick(),tick()]; halt a[0]*10+a[1];"), 0 => Returned(word(12));
    tuple_return_left_to_right: &counter("fn pair()->(uint a,uint b){return (tick(),tick());} (uint x,uint y)=pair(); halt x*10+y;"), 0 => Returned(word(12));
    assignment_index_before_rhs: &counter("uint[] a=[0,0]; a[tick()-1]=tick(); halt a[0]*10+tick();"), 0 => Returned(word(23));
    push_index_before_value: &counter("uint[][] a=[[0],[0]];push(a[tick()-1],tick());halt a[0][1]*10+tick();"), 0 => Returned(word(23));
    pop_evaluates_index_once: &counter("uint[][] a=[[1,2],[3,4]];pop(a[tick()-1]);halt len(a[0])*10+tick();"), 0 => Returned(word(12));
    abi_arguments_in_source_order: &counter("bytes b=(uint256,uint256).encode(tick(),tick());(uint x,uint y)=(uint256,uint256).decode(b);halt x*10+y;"), 0 => Returned(word(12));
    folded_length_keeps_divisor_check: "halt len([1/callvalue()]);", 0 => Reverted(vec![]);
    folded_length_keeps_modulo_check: "halt len([1%callvalue()]);", 0 => Reverted(vec![]);
    folded_length_keeps_cast_check: "halt len([uint(slice('abc',0,callvalue()))]);", 2 => Reverted(vec![]);
    folded_length_keeps_index_check: "uint[] a=[7]; halt len([a[callvalue()]]);", 1 => Reverted(vec![]);
    folded_length_keeps_slice_check: "halt len(keccak(slice('abc',callvalue(),1)));", 3 => Reverted(vec![]);
    folded_length_keeps_abi_check: "halt len(keccak((uint8).encode(callvalue())));", 256 => Reverted(vec![]);
    folded_length_keeps_explicit_revert: "fn f()->uint{revert 'stop';} halt len([f()]);", 0 => Reverted(bytes(b"stop"));
    folded_length_keeps_nested_halt: "fn f()->uint{halt 77;} halt len([f()]);", 0 => Returned(word(77));
    first_failure_wins: "fn a()->uint{revert 'left';}fn b()->uint{revert 'right';} halt a()+b();", 0 => Reverted(bytes(b"left"));
    unused_branch_does_not_revert: "if(callvalue()==0){halt 7;} halt len([1/callvalue()]);", 0 => Returned(word(7));
    short_circuit_skips_bad_index: "uint[] a=uint[](); halt true || a[0]==1;", 0 => Returned(vec![1]);
    eager_bitwise_and_keeps_revert: "halt false & (1/callvalue()==0);", 0 => Reverted(vec![]);
    fold_inside_loop_preserves_each_iteration: &counter("uint i=0;while{if(i==callvalue()){break;}i=i+len([tick()]);} halt tick();"), 4 => Returned(word(5));
}

#[test]
fn same_fold_candidate_succeeds_or_reverts_at_runtime() {
    let code = emit("halt len([100/callvalue()]);", &[]);
    assert_eq!(execute(&code, 10), Returned(word(1)));
    assert_eq!(execute(&code, 0), Reverted(vec![]));
}
