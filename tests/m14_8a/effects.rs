use super::*;

cases! {
    repeated_status_use_calls_once: &counter("(bool ok,bytes b)=call($counter,0,0x);
        if(ok&&ok){halt tick()*10+uint(ok);}revert;"), 0 => Returned(word(21));
    repeated_length_use_calls_once: &counter("(bool ok,bytes b)=call($counter,0,0x);
        uint x=len(b);halt x+len(b)+tick();"), 0 => Returned(word(66));
    repeated_word_use_calls_once: &counter("(bool ok,bytes b)=call($counter,0,0x);
        uint x=uint(b);uint y=tick();halt x*100+y*10+uint(b);"), 0 => Returned(word(121));
    dead_after_reassignment_still_called: &counter("(bool ok,bytes b)=call($counter,0,0x);
        ok=false;b='x';halt tick()*100+len(b)*10+uint(ok);"), 0 => Returned(word(210));
    order_across_metadata_and_payload: &counter("(bool a,bytes x)=call($counter,0,0x);uint n=len(x);
        (bool b,bytes y)=call($counter,0,0x);uint z=tick();
        halt n*1000+uint(y)*100+uint(x)*10+z;"), 0 => Returned(word(32213));
    call_before_condition: &counter("(bool ok,bytes b)=call($counter,0,0x);
        if(tick()==2){halt uint(b)+10;}revert;"), 0 => Returned(word(11));
    reply_used_only_on_untaken_path: &counter("(bool ok,bytes b)=call($counter,0,0x);
        if(callvalue()!=0){halt b;}halt tick();"), 0 => Returned(word(2));
    failure_data_after_success: &counter("(bool ok,bytes b)=call($fail,0,bytes(tick()));
        uint n=tick();if(ok){revert;}halt uint(b)*10+n;"), 0 => Returned(word(12));
    old_reply_as_new_calldata: &counter("(bool ok,bytes b)=call($counter,0,0x);
        (bool a,bytes x)=call($echo,0,concat(b,bytes(tick())));
        if(!ok||!a){revert;}halt concat(x,b);"), 0 => Returned(bytes(&[word(1),word(2),word(1)].concat()));
    response_as_next_target: "(bool ok,bytes raw)=call($echo,0,bytes($fail));
        (bool sent,bytes data)=call(address(raw),0,'oops');halt uint(ok)*100+uint(sent)*10+len(data);",
        0 => Returned(word(104));
    response_as_next_value: "(bool ok,bytes r)=call($echo,0,bytes(uint(3)));
        (bool sent,bytes data)=call($echo,uint(r),'x');if(!sent){revert;}halt balance(self())*10+len(data);",
        8 => Returned(word(51));
    failed_value_call_refunds_executor: "(bool ok,bytes r)=call($fail,callvalue(),'bad');
        uint afterFailure=balance(self());if(ok){revert;}halt afterFailure*10+len(r);", 6 => Returned(word(63));
    insufficient_funds_yield_empty_failure: "(bool ok,bytes b)=call($echo,callvalue()+1,'abcd');
        uint left=balance(self());halt uint(ok)*100+left*10+len(b);", 4 => Returned(word(40));
    new_call_each_iteration: &counter("uint total=0;uint i=0;while{if(i==5){break;}
        (bool ok,bytes b)=call($counter,0,0x);if(!ok){revert;}total=total*10+uint(b);i=i+1;}
        halt total*10+tick();"), 0 => Returned(word(123456));
    continue_keeps_effects: &counter("uint total=0;uint i=0;while{if(i==6){break;}
        (bool ok,bytes b)=call($counter,0,0x);i=i+1;if(i%2==0){continue;}total=total*10+uint(b);}
        halt total*10+tick();"), 0 => Returned(word(1357));
    break_keeps_selected_response: &counter("bytes selected=0x;while{
        (bool ok,bytes b)=call($counter,0,0x);if(uint(b)==3){selected=b;break;}}
        halt uint(selected)*10+tick();"), 0 => Returned(word(34));
    varying_width_per_iteration: "uint i=0;uint total=0;while{if(i==6){break;}
        (bool ok,bytes b)=call($echo,0,slice(bytes(i),0,i));if(ok){total=total+len(b);}i=i+1;}
        halt total;", 0 => Returned(word(15));
    late_bad_word_reverts: "uint i=0;uint total=0;while{if(i==6){break;}
        (bool ok,bytes b)=call($echo,0,slice(bytes(i),0,32-i/5));if(ok){total=total+uint(b);}i=i+1;}
        halt total;", 0 => Reverted(vec![]);
    delayed_trap_after_explicit_exit: "(bool ok,bytes x)=call($echo,0,'short');
        if(callvalue()==0){revert 'before';}halt uint(x)+1;", 0 => Reverted(bytes(b"before"));
    nested_helper_keeps_parent: "fn f(uint n)->uint{if(n==0){return 0;}
        (bool ok,bytes x)=call($counter,0,0x);uint child=f(n-1);if(!ok){revert;}return child*10+uint(x);}
        halt f(4);", 0 => Returned(word(4321));
}

#[test]
fn late_branch_selects_failure_payload_or_success_word() {
    let src="address to=$echo;if(callvalue()==0){to=$fail;}
        (bool ok,bytes x)=call(to,0,bytes(callvalue()));(bool next,bytes y)=call($echo,0,'later');
        if(!ok){revert x;}halt uint(x)+len(y);";
    run(src,&[(0,Reverted(bytes(&word(0)))),(7,Returned(word(12)))]);
}

#[test]
fn call_arguments_keep_source_order_on_status_path() {
    let src=counter("fn choose()->address{if(tick()==1){return $echo;}return $fail;}
        (bool ok,bytes r)=call(choose(),tick(),bytes(tick()));
        if(!ok){revert;}halt balance(self())*10+tick();");
    run(&src,&[(8,Returned(word(64)))]);
}

#[test]
fn prior_and_current_loop_payloads_are_independent() {
    let src="bytes old=0x;bytes latest=0x;uint i=0;while{if(i==callvalue()){break;}
        (bool ok,bytes b)=call($echo,0,bytes(i));if(!ok){revert;}
        old=latest;latest=b;i=i+1;}halt concat(old,latest);";
    run(src,&[(0,Returned(bytes(&[]))),(1,Returned(bytes(&word(0)))),
        (16,Returned(bytes(&[word(14),word(15)].concat())))]);
}
