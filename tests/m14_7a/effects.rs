use super::*;

cases! {
    effects_on_descent_and_unwind: &counter("fn walk(uint n)->uint[]{
        uint before=tick();if(n==0){return [before];}uint[] child=walk(n-1);
        push(child,before);push(child,tick());return child;}halt walk(3);"),0 =>
        Returned(words(&[4,3,5,2,6,1,7]));
    left_to_right_nested_arguments: &counter("fn rec(uint n)->uint{
        if(n==0){return tick();}return rec(n-1)*10+tick();}
        fn join(uint a,uint b,uint c)->uint{return 1000*a+10*b+c;}
        halt join(rec(1),rec(1),tick());"),0 => Returned(word(12345));
    unused_result_still_runs: &counter("fn f(uint n)->uint{uint v=tick();if(n==0){return v;}
        return f(n-1);}f(3);halt tick();"),0 => Returned(word(5));
    unused_tuple_slot_still_runs: &counter("fn f(uint n)->(uint left,uint right){
        if(n==0){return (tick(),tick());}(uint a,uint b)=f(n-1);return (a,tick());}
        (uint x,uint y)=f(3);halt x*10+tick();"),0 => Returned(word(16));
    siblings_preserve_effect_order: &counter("fn f(uint n)->uint{if(n==0){return tick();}
        uint x=f(n-1);uint y=f(n-1);return x*10+y;}halt f(2);"),0 => Returned(word(154));
    break_and_continue_skip_only_untaken_calls: &counter("fn f(uint n){if(n==0){return;}tick();f(n-1);}
        uint i=0;while{if(i==5){break;}i=i+1;if(i%2==0){continue;}f(2);}halt tick();"),0 => Returned(word(7));
    short_circuit_skips_recursive_call: &counter("fn check(uint n)->bool{if(n==0){return tick()>0;}
        return check(n-1);}if(callvalue()==0||check(3)){halt tick();}revert;"),0 => Returned(word(1));
    early_return_stops_unwind_effects: &counter("fn run(uint n)->uint{if(n==2){return tick();}
        uint x=run(n-1);return x*10+tick();}halt run(4);"),0 => Returned(word(123));
    halt_in_deepest_child: "fn stop(uint n)->uint{if(n==0){halt 'done';}return 10+stop(n-1);}
        uint x=stop(4);revert x;",0 => Returned(bytes(b"done"));
    dynamic_revert_escapes_all_frames: "fn stop(bytes b,uint n)->uint{if(n==0){revert b;}
        return 1+stop(concat(b,'!'),n-1);}halt stop('bad',3);",0 => Reverted(bytes(b"bad!!!"));
    first_failing_sibling_aborts_expression: "fn fail(bytes b,uint n)->uint{if(n==0){revert b;}
        return fail(b,n-1);}halt fail('left',2)+fail('right',4);",0 => Reverted(bytes(b"left"));
    unwind_failure_precedes_caller: "fn f(uint n)->uint{if(n==0){return 3;}
        uint x=f(n-1);if(n==2){revert 'child';}return x;}uint v=f(4);revert 'caller';",0 =>
        Reverted(bytes(b"child"));
}

guarded! {
    deepest_division: "fn walk(uint n,uint d)->uint{if(n==0){return 18/d;}
        return 1+walk(n-1,d);}halt walk(4,callvalue());",2 => word(13),0;
    discarded_recursive_failure: "fn f(uint n,uint[] a)->uint{if(n==0){return a[callvalue()];}
        return f(n-1,a);}f(4,[7]);halt 8;",0 => word(8),1;
    bounds_after_child_return: "fn get(uint n)->uint{if(n==0){return callvalue();}return get(n-1);}
        uint[] a=[4,5];halt a[get(3)];",1 => word(5),2;
    checked_cast_after_return: "fn data(uint n)->bytes{if(n==0){return slice(bytes(uint(9)),0,callvalue());}
        return data(n-1);}halt uint(data(4));",32 => word(9),31;
    late_mutation_failure: "fn consume(uint[] a,uint n)->uint{if(n==0){return len(a);}
        pop(a);return consume(a,n-1);}halt consume([1,2],callvalue());",2 => word(0),3;
    invalid_returned_abi: "fn load(uint n)->bytes{if(n==0){return bytes(callvalue());}
        return load(n-1);}halt (bool).decode(load(3));",1 => vec![1],2;
    narrow_check_during_unwind: "fn unpack(uint n)->uint{if(n==0){return callvalue();}
        uint v=unpack(n-1);bytes wire=(uint8).encode(v);return uint(wire);}halt unpack(3);",255 => word(255),256;
}

#[test]
fn recursive_replies_survive_later_external_calls() {
    let src=format!("fn walk(bytes b,uint n)->bytes{{
        (bool ok,bytes reply)=call({},0,b);if(!ok){{revert;}}if(n==0){{return reply;}}
        bytes child=walk(concat(b,'!'),n-1);return concat(reply,child);}}
        bytes out=walk('x',3);(bool ok,bytes last)=call({},0,'end');
        if(ok){{revert;}}halt concat(out,last);",literal(&runtime::ECHO),literal(&runtime::FAIL));
    run(&src,&[(0,Returned(bytes(b"xx!x!!x!!!end")))]);
}

#[test]
fn child_forwards_exact_revert_payload() {
    let src=format!("fn walk(bytes b,uint n)->uint{{if(n!=0){{return walk(concat(b,'!'),n-1);}}
        (bool ok,bytes data)=call({},0,b);if(!ok){{revert data;}}return 0;}}
        halt walk('bad',4);",literal(&runtime::FAIL));
    run(&src,&[(0,Reverted(bytes(b"bad!!!!")))]);
}
