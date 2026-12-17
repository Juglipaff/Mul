use super::*;

guarded! {
    pop_exact_length: "uint[] a=[1,2];uint i=0;while{if(i==callvalue()){break;}pop(a);i=i+1;}halt a;", 2 => words(&[]), 3;
    read_after_pop: "uint[] a=[7,8];pop(a);halt a[callvalue()];", 0 => word(7), 1;
    write_after_pop: "uint[] a=[7,8];pop(a);a[callvalue()]=9;halt a;", 0 => words(&[9]), 1;
    write_after_growth: "uint[] a=uint[]();push(a,1);push(a,2);push(a,3);a[callvalue()]=4;halt a;", 2 => words(&[1,2,4]), 3;
    copy_has_own_bound: "uint[] a=[5];uint[] b=a;push(a,7);halt b[callvalue()];", 0 => word(5), 1;
    nested_write: "uint[][] a=[[2],[3,4]];pop(a[1]);a[1][callvalue()]=7;halt a[1];", 0 => words(&[7]), 1;
    outer_index_checked: "uint[][] a=[[3]];push(a[callvalue()],7);halt a[0];", 0 => words(&[3,7]), 1;
    inner_pop_checked: "uint[][] a=[[3],uint[]()];pop(a[callvalue()]);halt a[0];", 0 => words(&[]), 1;
    discarded_slice_still_checked: "bytes b='abc';bytes x=slice(b,callvalue(),0);halt 1;", 3 => word(1), 4;
    full_width_write_index: "uint[] a=[3];a[callvalue()]=7;halt a;", 0 => words(&[7]), 1u128<<32;
    scaled_length_overflow: "uint[] a=[3];halt slice(a,0,callvalue());", 1 => words(&[3]), 1u128<<64;
    zero_count_at_end: "uint[] a=[3];pop(a);halt slice(a,callvalue(),0);", 0 => words(&[]), 1;
    inner_slice_bounds: "bytes b='abcdef';halt slice(slice(b,1,3),1,callvalue());", 2 => bytes(b"cd"), 3;
    stale_tail_inaccessible: "bytes b='abcdef';b=slice(b,0,2);b=concat(b,'x');halt slice(b,2,callvalue());", 1 => bytes(b"x"), 2;
    branch_shrink: "uint[] a=[1,2];if(callvalue()>0){pop(a);}halt a[1];", 0 => word(2), 1;
    replacement_invalidates_bound: "uint[] a=[1,2];if(callvalue()>0){a=uint[]();}a[0]=7;halt a;", 0 => words(&[7,2]), 1;
    zero_trip_skips_failure: "uint[] a=uint[]();while{if(callvalue()==0){break;}pop(a);break;}halt a;", 0 => words(&[]), 1;
}

cases! {
    wrapped_slice_end: "bytes a='abc';halt slice(a,~callvalue(),2);", 0 => Reverted(vec![]);
    wrapped_array_count: "uint[] a=[1,2];halt slice(a,1,~callvalue());", 0 => Reverted(vec![]);
    huge_scaled_index: "uint[] a=[0];a[1<<251]=7;halt a;", 0 => Reverted(vec![]);
    empty_pop_even_when_replaced: "uint[] a=uint[]();pop(a);a=[7];halt a;", 0 => Reverted(vec![]);
    invalid_write_before_revert: "uint[] a=[1];a[1]=3;revert 'later';", 0 => Reverted(vec![]);
    empty_slice_invalid_rhs: "uint[] a=[1];push(a,a[1]);halt a;", 0 => Reverted(vec![]);
    discarded_growth_preserves_effect: &counter("uint[] a=uint[]();push(a,tick());pop(a);halt tick();"), 0 => Returned(word(2));
    literal_order: &counter("uint[] a=[tick(),tick(),tick()];push(a,tick());halt a;"), 0 => Returned(words(&[1,2,3,4]));
    nested_write_order: &counter("uint[][] a=[[0,0],[0,0]];a[tick()-1][tick()-1]=tick();push(a[0],tick());halt a[0];"), 0 =>
        Returned(words(&[0,3,4]));
    nested_push_order: &counter("uint[][] a=[[3],[4]];push(a[tick()-1],tick());push(a[0],tick());halt a[0];"), 0 =>
        Returned(words(&[3,2,3]));
    nested_pop_once: &counter("uint[][] a=[[1,2],[3]];pop(a[tick()-1]);push(a[0],tick());halt a[0];"), 0 => Returned(words(&[1,2]));
    slice_order: &counter("bytes b=slice('abcde',tick(),tick());halt concat(b,bytes(tick()));"), 0 =>
        Returned(bytes(&[b"bc".to_vec(),word(3)].concat()));
    concat_order: &counter("bytes b=concat(bytes(tick()),concat(bytes(tick()),bytes(tick())));halt b;"), 0 =>
        Returned(bytes(&[word(1),word(2),word(3)].concat()));
    short_circuit: &counter("uint[] a=uint[]();if(callvalue()!=0&&a[tick()]==1){halt 0;}halt tick();"), 0 => Returned(word(1));
    branch_snapshots: "uint[] a=[2];uint[] b=a;if(callvalue()>0){push(b,7);}else{push(a,4);}push(a,9);halt concat(a,b);", 1 =>
        Returned(words(&[2,9,2,7]));
    loop_continue_break: "uint[] a=uint[]();uint i=0;while{i=i+1;if(i==2){continue;}push(a,i);if(i==callvalue()){break;}}halt a;", 5 =>
        Returned(words(&[1,3,4,5]));
    loop_snapshots: "uint[] a=uint[]();uint[][] history=uint[][]();uint i=0;while{if(i==3){break;}
        push(history,a);push(a,i);i=i+1;}halt history;", 0 =>
        Returned(sequence(&[words(&[]),words(&[0]),words(&[0,1])]));
    alternating_growth_and_shrink: "uint[] a=[0];uint i=0;while{if(i==callvalue()){break;}
        push(a,i);a[0]=a[0]+a[1];pop(a);i=i+1;}halt a;", 6 => Returned(words(&[15]));
    function_mutates_own_argument: "fn grow(uint[] xs)->uint[]{xs[0]=7;push(xs,9);return xs;}
        uint[] a=[2];uint[] b=grow(a);push(a,4);halt concat(a,b);", 0 => Returned(words(&[2,4,7,9]));
    same_argument_twice: "fn f(uint[] a,uint[] b)->uint[]{push(a,5);b[0]=7;return concat(a,b);}
        uint[] x=[1];halt concat(f(x,x),x);", 0 => Returned(words(&[1,5,7,1]));
    sibling_tuple_results: "fn f(uint[] a)->(uint[] left,uint[] right){return (a,a);}
        (uint[] x,uint[] y)=f([1,2]);push(x,4);pop(y);halt concat(x,y);", 0 => Returned(words(&[1,2,4,1]));
    recursive_snapshots: "fn f(uint[] xs,uint n)->uint[]{if(n==0){return xs;}push(xs,n);
        uint[] child=f(xs,n-1);return concat(child,xs);}halt f(uint[](),3);", 0 =>
        Returned(words(&[3,2,1,3,2,1,3,2,3]));
    nested_failure_bubbles: "fn fail()->uint{revert 'bad';}uint[] a=[1];push(a,fail());halt a;", 0 => Reverted(bytes(b"bad"));
    early_halt_preserves_value: "fn stop(uint[] xs)->uint{push(xs,4);halt xs;}uint[] a=[7];a[0]=stop(a);revert;", 0 =>
        Returned(words(&[7,4]));
}

#[test]
fn imported_function_preserves_caller_snapshot() {
    let src = "import lib from 'seq.mul';uint[] a=[3,4];uint[] b=lib.rotate(a);a[0]=9;halt concat(a,b);";
    let code = linked(src,&[("seq.mul","export fn rotate(uint[] xs)->uint[]{
        uint first=xs[0];xs=slice(xs,1,len(xs)-1);push(xs,first);return xs;}")]);
    assert_eq!(execute(&code,0),Returned(words(&[9,4,4,3])));
}

#[test]
fn downstream_data_survives_later_calls_and_reassignment() {
    let src = format!("bytes b='ab';b=concat(b,'c');(bool ok,bytes first)=call({},0,b);
        b=concat(b,'d');(bool failed,bytes second)=call({},0,b);
        if(!ok||failed){{revert 'status';}}halt concat(second,first);",literal(&runtime::ECHO),literal(&runtime::FAIL));
    run(&src,&[(0,Returned(bytes(b"abcdabc")))]);
}

#[test]
fn decoded_array_and_original_wire_bytes_are_independent() {
    let raw = ethabi::encode(&[ethabi::Token::Array(vec![ethabi::Token::Uint(7.into())])]);
    let src = format!("bytes raw={};uint[] a=(uint256[]).decode(raw);uint[] old=a;
        a[0]=8;push(a,9);uint[] fresh=(uint256[]).decode(raw);halt concat(a,concat(old,fresh));",literal(&raw));
    run(&src,&[(0,Returned(words(&[8,9,7,7])))]);
}
