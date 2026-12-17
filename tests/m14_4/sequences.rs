use super::*;

cases! {
    first_and_last_fixed: "uint[3] xs=[5,7,11];halt xs[0]+xs[1+1];", 0 => Returned(word(16));
    fixed_write_and_read: "uint[3] xs=[5,7,11];xs[2]=callvalue();halt xs[2];", 33 => Returned(word(33));
    fixed_invalid_literal: "uint[2] a=[1,2];halt a[2];", 0 => Reverted(vec![]);
    fixed_invalid_write: "uint[2] a=[1,2];a[2]=7;halt 3;", 0 => Reverted(vec![]);
    fixed_nested: "uint[2][2] a=[[1,2],[3,4]];halt a[0][1]+a[1][0];", 0 => Returned(word(5));
    dynamic_empty: "uint[] a=uint[]();halt a[0];", 0 => Reverted(vec![]);
    zero_length_at_end: "halt slice('abcd',4,0);", 0 => Returned(bytes(b""));
    zero_length_beyond_end: "halt slice('abcd',5,0);", 0 => Reverted(vec![]);
    empty_slice: "halt slice(0x,0,0);", 0 => Returned(bytes(b""));
    empty_pop: "uint[] a=uint[]();pop(a);halt 1;", 0 => Reverted(vec![]);
    known_nonempty_after_push: "uint[] a=uint[]();push(a,callvalue());uint x=a[0];pop(a);halt x+len(a);", 9 => Returned(word(9));
    repeated_pop_invalidates_nonempty: "uint[] a=[7];pop(a);pop(a);halt 7;", 0 => Reverted(vec![]);
    push_then_pop_restores_old_bound: "uint[] a=[3];push(a,7);uint x=a[1];pop(a);halt a[1]+x;", 0 => Reverted(vec![]);
    snapshot_survives_pop: "uint[] a=[2,3];uint[] b=a;uint x=a[1];pop(a);halt x+b[1];", 0 => Returned(word(6));
    snapshot_does_not_grow: "uint[] a=[2];uint[] b=a;push(a,3);uint x=a[1];halt b[1]+x;", 0 => Reverted(vec![]);
    same_size_new_data: "uint[] a=[5,7];uint x=a[1];a=[11,13];halt x+a[1];", 0 => Returned(word(20));
    nested_parent_replaced: "uint[][] a=[[7,8]];uint x=a[0][1];a[0]=[9];halt x+a[0][1];", 0 => Reverted(vec![]);
    nested_sibling_is_independent: "uint[][] a=[[7,8],[9]];uint x=a[0][1];halt x+a[1][1];", 0 => Reverted(vec![]);
    array_slice_units: "uint[3] a=[5,7,9];uint[] b=slice(a,1,2);halt b[0]*10+b[1];", 0 => Returned(word(79));
    empty_copy_is_not_indexable: "uint[] a=[9];uint[] b=slice(a,1,0);halt b[0];", 0 => Reverted(vec![]);
    huge_literal_index: "uint[2] a=[2,4];halt a[1<<200];", 0 => Reverted(vec![]);
    overflowing_start: "halt slice('abc',~callvalue(),1);", 0 => Reverted(vec![]);
    overflowing_count: "halt slice('abc',2,~callvalue());", 0 => Reverted(vec![]);
    wrapped_index: "uint[] a=[7];halt a[callvalue()-1];", 0 => Reverted(vec![]);
    offset_zero_fill: "halt extcodecopy(self(),1<<200,3);", 0 => Returned(bytes(&[0;3]));
    code_copy_count_not_truncated: "halt extcodecopy(self(),0,1<<32);", 0 => Reverted(vec![]);
}

guarded! {
    same_index_read_twice: "uint[] a=[3,9];uint i=callvalue();halt a[i]+a[i];", 1 => word(18), 2;
    write_then_read: "uint[2] a=[3,9];uint i=callvalue();a[i]=14;halt a[i];", 0 => word(14), 2;
    read_then_write: "uint[] a=[1,2];uint i=callvalue();uint x=a[i];a[i]=x+4;halt a[i];", 1 => word(6), 2;
    changed_index: "uint[] a=[3,9];uint i=callvalue();uint x=a[i];i=i+1;halt x+a[i];", 0 => word(12), 1;
    different_array: "uint[] a=[3,9];uint[] b=[7];uint i=callvalue();halt a[i]+b[i];", 0 => word(10), 1;
    shorter_after_assignment: "uint[] a=[4,5];uint i=callvalue();uint x=a[i];a=[8];halt x+a[i];", 0 => word(12), 1;
    shorter_after_pop: "uint[] a=[3,9];uint i=callvalue();uint x=a[i];pop(a);halt x+a[i];", 0 => word(6), 1;
    branch_local_shrink: "uint[] a=[4,7];uint x=a[1];if(callvalue()==0){pop(a);}halt x+a[1];", 1 => word(14), 0;
    branch_local_growth: "uint[] a=[4];if(callvalue()==0){push(a,7);}halt a[1];", 0 => word(7), 1;
    branch_local_pop: "uint[] a=[4];if(callvalue()==0){pop(a);}pop(a);halt len(a);", 1 => word(0), 0;
    same_index_new_inner_length: "uint[][] a=[[1,2]];uint i=callvalue();uint x=a[0][i];pop(a[0]);halt x+a[0][i];", 0 => word(2), 1;
    mutation_in_struct: "struct S {uint[] a;}S s=S([2,4]);uint i=callvalue();uint x=s.a[i];pop(s.a);halt x+s.a[i];", 0 => word(4), 1;
    length_is_not_valid_index: "uint[] a=[2,4];uint i=callvalue();if(i>len(a)){revert 'outside';}halt a[i];", 1 => word(4), 2;
    short_circuit_does_not_prove_later_access: "uint[] a=[7];uint i=callvalue();bool b=i==1 || a[i]>0;halt a[i]+uint(b);", 0 => word(8), 1;
    loop_index_reentry: "uint[] a=[2,3];uint i=0;uint x=0;while{if(i==callvalue()){break;}x=x+a[i];i=i+1;}halt x;", 2 => word(5), 3;
    loop_pop_reentry: "uint[] a=[2,3];uint i=0;while{if(i==callvalue()){break;}pop(a);i=i+1;}halt len(a);", 2 => word(0), 3;
    continue_after_shrink: "uint[] a=[2,3];uint i=0;while{if(i==callvalue()){break;}uint x=a[1];pop(a);i=i+1;continue;}halt i;", 1 => word(1), 2;
    slice_start_change: "bytes b='abc';uint i=callvalue();bytes x=slice(b,i,1);halt concat(x,slice(b,i+1,1));", 1 => bytes(b"bc"), 2;
    slice_count_change: "bytes b='abc';uint n=callvalue();bytes x=slice(b,1,n);halt concat(x,slice(b,1,n+1));", 1 => bytes(b"bbc"), 2;
    slice_source_change: "bytes b='abc';uint i=callvalue();bytes x=slice(b,i,1);b='x';halt concat(x,slice(b,i,1));", 0 => bytes(b"ax"), 1;
    partial_slice_proof: "bytes b='abc';uint i=callvalue();if(i>len(b)){revert 'outside';}halt slice(b,i,2);", 1 => bytes(b"bc"), 2;
    array_overflow_before_scaling: "uint[] a=[7];uint[] b=slice(a,0,callvalue());halt len(b);", 1 => word(1), 1u128<<32;
}

#[test]
fn explicit_bound_keeps_custom_error_and_only_proves_strict_interior() {
    run("uint[] a=[5,9];uint i=callvalue();if(i>=len(a)){revert 'index';}a[i]=a[i]+1;halt a[i];",
        &[(0,Returned(word(6))),(1,Returned(word(10))),(2,Reverted(bytes(b"index"))),(u128::MAX,Reverted(bytes(b"index")))]);
    run("uint[] a=[5,9];uint i=callvalue();if(i>len(a)){revert 'index';}halt a[i];",
        &[(1,Returned(word(9))),(2,Reverted(vec![])),(3,Reverted(bytes(b"index")))]);
}

#[test]
fn wrapped_end_comparison_cannot_prove_slice_safety() {
    run("uint n=callvalue()-1;if(n+2>3){revert 'range';}halt slice('abc',2,n);",
        &[(0,Reverted(vec![])),(1,Returned(bytes(b""))),(2,Returned(bytes(b"c"))),(3,Reverted(bytes(b"range")))]);
}
