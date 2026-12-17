use super::*;

cases! {
    discarded_call_still_runs: &counter("call($counter,0,0x);halt tick();"), 0 => Returned(word(2));
    discarded_pair_still_runs: &counter("(bool ok,bytes b)=call($counter,0,0x);halt tick();"), 0 => Returned(word(2));
    status_only_still_runs: &counter("(bool ok,bytes b)=call($counter,0,0x);if(!ok){revert;}halt tick();"), 0 => Returned(word(2));
    discarded_in_loop: &counter("uint i=0;while{if(i==callvalue()){break;}call($counter,0,0x);i=i+1;}halt tick();"), 5 => Returned(word(6));
    no_commoning_stateful_reads: &counter("uint x=tick();uint y=tick();uint z=tick();halt x*100+y*10+z;"), 0 => Returned(word(123));
    reused_reply_executed_once: &counter("(bool ok,bytes x)=call($counter,0,0x);halt uint(x)*100+uint(x)*10+tick();"), 0 => Returned(word(112));
    value_before_input: &counter("(bool ok,bytes x)=call($echo,tick(),bytes(tick()));halt balance(self())*100+uint(x)*10+tick();"), 5 => Returned(word(423));
    dynamic_target_first: &counter("fn choose()->address{if(tick()==1){return $echo;}return $fail;}
        (bool ok,bytes x)=call(choose(),tick(),bytes(tick()));if(!ok){revert 'order';}
        halt balance(self())*100+uint(x)*10+tick();"), 7 => Returned(word(534));
    discarded_arguments_once: &counter("call($echo,tick(),bytes(tick()));halt balance(self())*10+tick();"), 3 => Returned(word(23));
    argument_reverts_before_call: "fn bad()->bytes{revert 'input';}call($echo,0,bad());halt 7;", 0 => Reverted(bytes(b"input"));
    discarded_payload_guard: "call($echo,0,slice('abc',1,callvalue()));halt 7;", 3 => Reverted(vec![]);
    checked_value_guard: "call($echo,1/callvalue(),0x);halt 7;", 0 => Reverted(vec![]);
    target_failure_before_input: "fn to()->address{revert 'target';}fn data()->bytes{revert 'data';}call(to(),0,data());halt 7;", 0 => Reverted(bytes(b"target"));
    skipped_branch: &counter("if(callvalue()>0){call($counter,0,0x);}halt tick();"), 0 => Returned(word(1));
    skipped_short_circuit: &counter("if(callvalue()==0||tick()>1){halt tick();}revert;"), 0 => Returned(word(1));
    continued_loop: &counter("uint i=0;while{if(i==5){break;}i=i+1;if(i%2==0){continue;}call($counter,0,0x);}halt tick();"), 0 => Returned(word(4));
    prior_success_survives_later_failure: &counter("call($counter,0,0x);call($fail,0,'bad');halt tick();"), 0 => Returned(word(2));
    forward_full_value: "call($echo,callvalue(),0x);halt balance($echo);", 77 => Returned(word(200));
    zero_value_no_movement: "call($echo,0,'payload');halt balance(self());", 19 => Returned(word(19));
    caller_context_preserved: "call($echo,2,0x);halt callvalue()*10+balance(self());", 7 => Returned(word(75));
    insufficient_balance: "(bool ok,bytes x)=call($echo,callvalue()+1,'hello');halt concat(bytes(ok),x);", 3 => packet(false,&[]);
    high_bits_of_value_preserved: "(bool ok,bytes b)=call($echo,(1<<200)+2,'abc');halt uint(ok)+balance(self());", 7 => Returned(word(7));
    failed_value_retained: "(bool ok,bytes b)=call($fail,7,'bad');halt balance(self())*100+balance($fail);", 9 => Returned(word(900));
    retry_after_revert: "call($fail,callvalue(),0x);(bool ok,bytes b)=call($echo,callvalue(),'retry');if(!ok){revert;}halt balance($echo);", 3 => Returned(word(126));
    budget_consumed_once: "(bool a,bytes x)=call($echo,4,0x);(bool b,bytes y)=call($echo,4,0x);halt uint(a)*100+uint(b)*10+balance(self());", 5 => Returned(word(101));
    successive_balance_reads: "uint a=balance($echo);call($echo,2,0x);uint b=balance($echo);call($echo,1,0x);halt (b-a)*10+balance($echo)-b;", 5 => Returned(word(21));
    function_tuple_return: "fn ask(address to,bytes b)->(bool ok,bytes reply){(bool a,bytes x)=call(to,0,b);return (a,x);}
        (bool a,bytes x)=ask($echo,'a');(bool b,bytes y)=ask($fail,'b');if(!a||b){revert;}halt concat(x,y);", 0 => Returned(bytes(b"ab"));
    recursive_reply_lifetime: "fn f(uint n)->bytes{if(n==0){return 0x;}(bool ok,bytes x)=call($echo,0,bytes(n));
        bytes y=f(n-1);return concat(y,x);}halt f(3);", 0 => Returned(bytes(&[word(1),word(2),word(3)].concat()));
    loop_feedback: "bytes b=0x;uint i=0;while{if(i==callvalue()){break;}(bool ok,bytes x)=call($echo,0,concat(b,'a'));b=x;i=i+1;}halt b;", 6 => Returned(bytes(b"aaaaaa"));
    previous_reply_after_loop: "(bool ok,bytes b)=call($echo,0,'old');uint i=0;while{if(i==5){break;}call($echo,0,bytes(i));i=i+1;}halt b;", 0 => Returned(bytes(b"old"));
}

#[test]
fn callee_observes_executor_value_and_unframed_length() {
    let code=[0x33,0x5f,0x52,0x34,0x60,0x20,0x52,0x36,0x60,0x40,0x52,0x60,0x60,0x5f,0xf3];
    let src=format!("{}(bool ok,bytes b)=call(target,callvalue(),'abc');if(!ok){{revert;}}halt b;",deploy(&code));
    for v in [0,1,255,1u128<<80] {
        let expected=[vec![0;12],runtime::VM.to_vec(),word(v),word(3)].concat();
        run(&src,&[(v,Returned(bytes(&expected)))]);
    }
}

#[test]
fn failed_subcall_rolls_back_its_storage_only() {
    let code=[0x5f,0x54,0x60,1,0x01,0x80,0x5f,0x55,0x5f,0x52,0x36,0x60,18,0x57,
        0x60,32,0x5f,0xf3,0x5b,0x60,32,0x5f,0xfd];
    let src=format!("{}(bool a,bytes first)=call(target,0,0x);(bool b,bytes bad)=call(target,0,0x01);
        (bool c,bytes last)=call(target,0,0x);if(!a||b||!c){{revert 'status';}}halt uint(first)*100+uint(bad)*10+uint(last);",deploy(&code));
    run(&src,&[(0,Returned(word(122)))]);
}
