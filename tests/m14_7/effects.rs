use super::*;

cases! {
    duplicated_parameter_once: &counter("fn f(uint x)->uint{return x*10+x;}uint n=f(tick());halt n*10+tick();"), 0 => Returned(word(112));
    reordered_parameters: &counter("fn f(uint a,uint b,uint c)->uint{return c*100+b*10+a;}halt f(tick(),tick(),tick());"), 0 => Returned(word(321));
    ignored_argument: &counter("fn f(uint x,uint y)->uint{return y;}halt f(tick(),tick())*10+tick();"), 0 => Returned(word(23));
    eager_argument_to_conditional: &counter("fn f(bool b,uint n)->uint{if(b){return n;}return 9;}halt f(false,tick())*10+tick();"), 0 => Returned(word(92));
    arguments_before_body: &counter("fn f(uint x,uint y)->uint{return tick()*100+y*10+x;}halt f(tick(),tick());"), 0 => Returned(word(321));
    nested_side_effects: &counter("fn f(uint n)->uint{return n*10+tick();}halt f(f(tick()));"), 0 => Returned(word(123));
    sibling_calls: &counter("fn f()->uint{return tick();}halt f()*100+f()*10+f();"), 0 => Returned(word(123));
    tuple_order: &counter("fn pair(uint x)->(uint a,uint b){return (tick(),x*10+tick());}
        (uint a,uint b)=pair(tick());halt a*100+b;"), 0 => Returned(word(213));
    discarded_tuple: &counter("fn pair()->(uint a,uint b){return (tick(),tick());}pair();halt tick();"), 0 => Returned(word(3));
    discarded_result: &counter("fn f(uint x)->uint{return x+tick();}f(tick());halt tick();"), 0 => Returned(word(3));
    skipped_and: &counter("fn check(uint n)->bool{return tick()==n;}if(callvalue()>0&&check(tick())){revert;}halt tick();"), 0 => Returned(word(1));
    skipped_or: &counter("fn test()->bool{return tick()>0;}if(callvalue()==0||test()){halt tick();}revert;"), 0 => Returned(word(1));
    eager_argument_inside_short_circuit: &counter("fn check(bool a,bool b)->bool{return a&&b;}bool ok=check(false,tick()>0);halt tick();"), 0 => Returned(word(2));
    untaken_branch: &counter("fn f()->uint{return tick();}uint x=7;if(callvalue()>0){x=f();}halt x*10+tick();"), 0 => Returned(word(71));
    target_before_rhs: &counter("fn id(uint x)->uint{return x;}uint[] a=[7,8];a[id(tick()-1)]=id(tick());halt a[0]*10+tick();"), 0 => Returned(word(23));
    call_inside_push: &counter("fn twice(uint n)->uint{return n+n;}uint[][] a=[[1],[2]];push(a[tick()-1],twice(tick()));halt a[0][1]*10+tick();"), 0 => Returned(word(43));
    void_early_return: &counter("fn act(bool skip){if(skip){return;}tick();}act(true);act(false);halt tick();"), 0 => Returned(word(2));
    recursive_side_effects: &counter("fn f(uint n)->uint{if(n==0){return tick();}uint a=tick();return a+f(n-1);}halt f(3)*10+tick();"), 0 => Returned(word(105));
    repeated_loop_site: &counter("fn twice(uint n)->uint{return n+n;}uint i=0;uint s=0;
        while{if(i==callvalue()){break;}s=s+twice(tick());i=i+1;}halt s*10+tick();"), 3 => Returned(word(124));
}

#[test]
fn external_return_and_revert_payloads_survive_wrapper() {
    let src = format!("fn request(address to,bytes b)->(bool status,bytes result){{
        (bool ok,bytes out)=call(to,0,b);return (ok,out);}}
        (bool a,bytes x)=request({},'abc');(bool b,bytes y)=request({},'def');
        if(!a||b){{revert 'status';}}halt concat(y,x);",literal(&runtime::ECHO),literal(&runtime::FAIL));
    run(&src,&[(0,Returned(bytes(b"defabc")))]);
}

#[test]
fn single_value_transfer_when_parameter_used_twice() {
    let src = format!("fn send()->uint{{(bool ok,bytes b)=call({},2,'abc');if(!ok){{revert 'transfer';}}return len(b);}}
        fn twice(uint n)->uint{{return n+n;}}uint x=twice(send());halt x*10+balance(self());",literal(&runtime::ECHO));
    run(&src,&[(5,Returned(word(63))),(1,Reverted(bytes(b"transfer")))]);
}
