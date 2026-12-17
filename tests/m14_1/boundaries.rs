use super::*;

examples! {
    reread_after_assignment: "uint x=callvalue();uint saved=x;x=(x+1)*(x+2);halt saved*100+x;", 4 => Returned(word(430));
    self_assignment_uses_old_value: "uint x=callvalue();x=x*(x+1)-x;halt x;", 9 => Returned(word(81));
    locals_across_block: "uint x=callvalue();{uint y=x*3;x=(y+1)*(x-1);}halt x+2;", 4 => Returned(word(41));
    boolean_and_word_across_call: "fn f(uint x)->uint{return x*3;}bool b=callvalue()>0;uint x=callvalue()+1;halt x+f(x-1)+uint(b);", 5 => Returned(word(22));
    mixed_argument_widths: "fn check(bool b,address a,uint x)->uint{if(b && a==caller()){return x;}revert;}
        halt callvalue()+check(callvalue()>1,caller(),callvalue()*2);", 3 => Returned(word(9));
    pending_value_across_function: "fn f(uint n)->uint{return n*n+1;}halt (callvalue()+5)*f(callvalue()-1);", 4 => Returned(word(90));
    pending_value_across_recursive_call: "fn f(uint n)->uint{if(n==0){return 1;}return (n+1)*f(n-1);}halt 2+f(callvalue());", 5 => Returned(word(722));
    pending_value_across_multiple_calls: "fn f(uint x)->uint{return x+1;}halt (f(1)+f(2))*(f(3)-f(1));", 0 => Returned(word(10));
    tuple_return_widths: "fn f(uint n)->(uint x,bool b,address a){return (n*3,n>5,caller());}
        (uint x,bool ok,address who)=f(callvalue()+1);halt x+uint(ok)+uint(who==caller());", 5 => Returned(word(20));
    discarded_results: "fn f(uint n)->(uint a,bool b){return (n+1,n>2);}uint x=callvalue()+3;f(x*2);halt x;", 5 => Returned(word(8));
    void_call_frame: "fn requireOk(bool ok){if(!ok){revert;}}uint n=callvalue()+1;requireOk(n>1);halt n*2;", 4 => Returned(word(10));
    recursive_dynamic_argument: "fn f(bytes b,uint n)->uint{if(n==0){return len(b);}return len(b)+f(concat(b,'x'),n-1);}
        halt (callvalue()+2)*f('a',callvalue());", 3 => Returned(word(50));
    word_with_live_blob: "bytes b=concat('abc',bytes(callvalue()));uint x=callvalue()+1;
        halt concat(slice(b,0,3),bytes(uint(slice(b,3,32))+x));", 4 => Returned(bytes(&[b"abc".to_vec(),word(9)].concat()));
    bool_and_address_in_struct: "struct S {bool b;address a;uint n;}halt S(callvalue()>1,caller(),callvalue()*3);", 2 =>
        Returned([vec![1],runtime::USER.to_vec(),word(6)].concat());
    nested_field_mutation: "struct S {uint n;bytes b;}S s=S(callvalue(),'abc');S t=s;
        t.n=s.n*len(s.b)+1;halt t.n*10+s.n;", 4 => Returned(word(134));
    array_element_operand: "uint[] xs=[callvalue()+1,callvalue()*2];halt (xs[1]-xs[0])*xs[0];", 4 => Returned(word(15));
    old_rhs_after_index_expression: "uint[] xs=[3,7,11];xs[callvalue()-1]=xs[0]*xs[1]+xs[2];halt xs[1];", 2 => Returned(word(32));
    nested_dynamic_mutation: "uint[][] xs=[[1],[3]];push(xs[callvalue()-1],xs[0][0]+xs[1][0]);halt xs[1][1];", 2 => Returned(word(4));
    comparison_with_dynamic_operands: "bytes b=concat('abc',bytes(callvalue()));halt 5+uint(b==concat('abc',bytes(uint(8))));", 8 => Returned(word(6));
    signed_cast_in_branch: "sint n=sint(callvalue())-sint(8);if(n< -1){halt -n;}halt n;", 3 => Returned(word(5));
    pending_value_across_abi_decode: "uint n=callvalue()+1;bytes data=(uint8,bool).encode(n*3,n>1);
        (uint x,bool ok)=(uint8,bool).decode(data);halt n+x+uint(ok);", 3 => Returned(word(17));
    abi_mixed_width_arguments: "halt (bool,address,uint256).encode(callvalue()>1,caller(),callvalue()*9);", 3 =>
        Returned(bytes(&encode(&[Token::Bool(true),Token::Address(runtime::USER.into()),num(27)])));
    external_call_inputs: &format!("uint x=callvalue()+2;(bool ok,bytes out)=call({},x-2,bytes(x*x));
        if(!ok){{revert;}}halt x+uint(out)+balance(self());",hex_literal(&runtime::ECHO)), 4 => Returned(word(42));
    failed_external_result: &format!("uint x=callvalue()+1;(bool ok,bytes out)=call({},0,bytes(x+2));
        if(ok){{revert;}}halt x*uint(out);",hex_literal(&runtime::FAIL)), 2 => Returned(word(15));
    create_arguments_and_status: "uint n=callvalue()+1;(bool ok,address a)=create(n-1,0x60015ff3);
        if(!ok){revert;}halt n+balance(a)+extcodesize(a);", 4 => Returned(word(10));
    address_and_boolean_survive_loop: "address a=caller();bool b=callvalue()>1;uint i=0;
        while{if(i==callvalue()){break;}i=i+1;if(i%2==0){continue;}b=!b;}halt (a==caller()) && b;", 8 => Returned(vec![1]);
    early_return_from_loop: "fn f(uint n)->uint{uint i=0;while{if(i==n){return (n+1)*i;}i=i+1;}}
        halt 5+f(callvalue());", 5 => Returned(word(35));
    halt_abandons_pending_value: "fn stop()->uint{halt caller();}halt (callvalue()+7)*stop();", 8 => Returned(runtime::USER.to_vec());
    revert_abandons_pending_value: "fn stop()->uint{revert 'stop';}halt (callvalue()+7)*stop();", 8 => Reverted(bytes(b"stop"));
}

examples! {
    binary_order: &counter("halt tick()*100+tick()*10+tick();"), 0 => Returned(word(123));
    no_heavier_subtree_first: &counter("halt tick()*1000+(tick()*100+(tick()*10+tick()));"), 0 => Returned(word(1234));
    live_left_during_checked_divide: &counter("halt (tick()*100+tick())/(tick()-1)+tick();"), 0 => Returned(word(55));
    noncommutative_pair: &counter("halt (tick()+9)-tick()*2;"), 0 => Returned(word(6));
    shift_count_evaluated_once: &counter("halt (tick()<<tick())+tick();"), 0 => Returned(word(7));
    arguments_before_body: &counter("fn f(uint a,uint b)->uint{return a*100+b*10+tick();}halt f(tick(),tick());"), 0 => Returned(word(123));
    index_before_rhs: &counter("uint[] a=[0,0];a[tick()-1]=tick()*10+tick();halt a[0]*10+tick();"), 0 => Returned(word(234));
    no_duplicate_subexpression: &counter("uint a=tick()+1;halt a*a*10+tick();"), 0 => Returned(word(42));
    required_zero_product: &counter("uint x=0*tick();halt x+tick();"), 0 => Returned(word(2));
    eager_bitwise: &counter("bool b=(tick()==0) & (tick()==2);halt uint(b)+tick();"), 0 => Returned(word(3));
    earlier_trap_wins: "fn first()->uint{revert 'first';}halt first()+(1/callvalue());", 0 => Reverted(bytes(b"first"));
    earlier_guard_wins: "fn later()->uint{revert 'second';}halt (1/callvalue())+later();", 0 => Reverted(vec![]);
}

#[test]
fn branches_and_joins_keep_only_the_chosen_result() {
    run("uint x=callvalue()+3;bytes data='hi';
        if(x==3){x=x*3;}else if(x==4){data=concat(data,'!');x=x+len(data);}else{x=x-1;}
        halt x*10+len(data);",&[(0,Returned(word(92))),(1,Returned(word(73))),(5,Returned(word(72)))]);
}

#[test]
fn short_circuit_merges_preserve_pending_stack_values() {
    run(&counter("halt (tick()+10)*10+uint((callvalue()==0 && tick()>1) || tick()==3)+tick();"),
        &[(0,Returned(word(114))),(1,Returned(word(113)))]);
}

#[test]
fn loop_break_continue_and_reentry_do_not_leak_operands() {
    let code = compile("uint i=0;uint s=0;while{if(i>=callvalue()){break;}i=i+1;
        if(i%3==0){continue;}uint x=i*2+1;s=s+x*(i+1);}halt s;");
    for n in [0u128,1,2,3,8,17,32] {
        let expected = (1..=n).filter(|i| i%3!=0).map(|i| (i*2+1)*(i+1)).sum();
        assert_eq!(execute(&code,n),Returned(word(expected)),"n={n}");
    }
}

#[test]
fn runtime_failures_discard_live_values_without_interpreter_errors() {
    for source in [
        "uint[] a=[7];halt (callvalue()+3)*a[callvalue()];",
        "halt (callvalue()+3)+uint(slice('hi',0,callvalue()));",
        "halt (callvalue()+3)+len((uint8).encode(callvalue()+255));",
        "uint x=callvalue()+3;bool b=(bool).decode(bytes(x));halt x+uint(b);",
        "uint[] a=uint[]();uint x=callvalue()+3;pop(a);halt x;",
        "halt (callvalue()+3)/(callvalue()-1);",
    ] {
        run(source,&[(1,Reverted(vec![]))]);
    }
}
