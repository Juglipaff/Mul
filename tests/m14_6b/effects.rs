use super::*;
use ethabi::{Token,encode};
use sha3::{Digest,Keccak256};

guarded! {
    invalid_after_conditional_pop: "uint[] a=[4,5];if(callvalue()!=0){pop(a);}a[1]=7;halt a;",0 => words(&[4,7]),1;
    nested_helper_bounds: "fn remove(uint[] a)->uint[]{pop(a);return a;}uint[][] m=[[1,2]];
        m[0]=remove(m[0]);m[0][callvalue()]=8;halt m[0];",0 => words(&[8]),1;
    empty_after_pop_and_refill: "uint[] a=[7];pop(a);push(a,9);pop(a);
        if(callvalue()!=0){pop(a);}halt a;",0 => words(&[]),1;
    stale_capacity_is_not_length: "uint[] a=[1,2,3,4];pop(a);pop(a);push(a,8);halt a[callvalue()];",2 => word(8),3;
    empty_child_hidden_by_sibling: "uint[][] a=[[1],uint[]()];pop(a[callvalue()]);halt a[0];",0 => words(&[]),1;
    huge_inner_index: "uint[][] a=[[1]];a[0][callvalue()<<192]=7;halt a[0];",0 => words(&[7]),1;
    dead_overwrite_still_checks_bounds: "uint[] a=[9];a[callvalue()]=1;a=[2];halt a;",0 => words(&[2]),1;
    dead_pop_inside_helper: "fn clear(uint[] a){pop(a);}uint[] a=uint[]();
        if(callvalue()==0){push(a,3);}clear(a);halt 9;",0 => word(9),1;
    post_mutation_slice: "uint[] a=[0,1,2];pop(a);push(a,3);halt slice(a,1,callvalue());",2 => words(&[1,3]),3;
    post_mutation_width_guard: "uint[] a=[3];push(a,callvalue());halt (uint8[]).encode(a);",255 =>
        bytes(&encode(&[Token::Array(vec![Token::Uint(3.into()),Token::Uint(255.into())])])),256;
}

cases! {
    invalid_outer_path_skips_rhs: "fn fail()->uint{revert 'rhs';}uint[][] a=[[1]];a[callvalue()][0]=fail();halt a;",1 =>
        Reverted(vec![]);
    invalid_inner_path_skips_rhs: "fn fail()->uint{revert 'rhs';}uint[][] a=[[1]];a[0][callvalue()]=fail();halt a;",1 =>
        Reverted(vec![]);
    valid_path_bubbles_rhs: "fn fail()->uint{revert 'rhs';}uint[][] a=[[1]];a[0][callvalue()]=fail();halt a;",0 =>
        Reverted(bytes(b"rhs"));
    invalid_outer_skips_second_index: "fn bad()->uint{revert 'index';}uint[][] a=[[1]];
        a[callvalue()][bad()]=7;halt a;",1 => Reverted(vec![]);
    overwritten_write_effects: &counter("uint[] a=[0];a[tick()-1]=tick();a[0]=tick();push(a,tick());halt a;"),0 =>
        Returned(words(&[3,4]));
    discarded_child_effects: &counter("uint[][] a=[[1]];push(a[tick()-1],tick());pop(a);halt tick();"),0 =>
        Returned(word(3));
    effectful_nested_path: &counter("struct R {uint[] xs;}R[] a=[R([0,0])];
        a[tick()-1].xs[tick()-1]=tick();push(a[0].xs,tick());halt a[0].xs;"),0 =>
        Returned(words(&[0,3,4]));
    conditional_rhs_once: &counter("uint[] a=uint[]();uint i=0;while{if(i==5){break;}
        if(i%2==0){push(a,tick());}i=i+1;}push(a,tick());halt a;"),0 => Returned(words(&[1,2,3,4]));
    self_push_effect: &counter("uint[] a=[tick()];push(a,a[tick()-2]+tick());push(a,tick());halt a;"),0 =>
        Returned(words(&[1,4,4]));
    zero_trip_does_not_evaluate_rhs: &counter("uint[] a=uint[]();while{if(len(a)==callvalue()){break;}
        push(a,tick());}halt tick();"),0 => Returned(word(1));
    early_revert_preserves_old_snapshot: "uint[][] a=[[7],[8]];uint[][] old=a;
        push(a[0],9);pop(a[1]);revert old;",0 => Reverted(matrix(&[vec![7],vec![8]]));
    full_width_wrap_in_update: "uint[] a=[~callvalue()];a[0]=a[0]+1;push(a,a[0]);halt a;",0 => Returned(words(&[0,0]));
}

#[test]
fn changing_the_array_after_encoding_preserves_call_and_revert_payloads() {
    let src=format!("uint[] a=[1,2];bytes old=(uint256[]).encode(a);pop(a);push(a,callvalue());
        (bool ok,bytes first)=call({},0,old);if(!ok){{revert;}}
        (bool sent,bytes last)=call({},0,(uint256[]).encode(a));if(sent){{revert;}}
        a[0]=99;halt concat(first,last);",literal(&runtime::ECHO),literal(&runtime::FAIL));
    let wire=|n:u128|encode(&[Token::Array(vec![Token::Uint(1.into()),Token::Uint(n.into())])]);
    run(&src,&[(7,Returned(bytes(&[wire(2),wire(7)].concat())))]);
}

#[test]
fn decoded_response_source_and_extracted_child_stay_independent() {
    let wire=encode(&[Token::Array(vec![Token::Array(vec![Token::Uint(5.into())])])]);
    let src=format!("(bool ok,bytes raw)=call({},0,{});if(!ok){{revert;}}
        uint[][] a=(uint256[][]).decode(raw);uint[] old=a[0];push(a[0],7);a[0][0]=9;
        uint[][] b=(uint256[][]).decode(raw);push(b[0],8);halt concat(old,concat(a[0],b[0]));",
        literal(&runtime::ECHO),literal(&wire));
    run(&src,&[(0,Returned(words(&[5,9,7,5,8])))]);
}

#[test]
fn hashing_observes_logical_bytes_only() {
    let src="bytes b='seed';uint i=0;while{if(i==callvalue()){break;}
        b=concat(b,bytes(i));if(i%2==0){b=slice(b,0,len(b)-31);}i=i+1;}halt keccak(b);";
    let cases=[0,1,2,7,16].map(|n|{
        let mut data=b"seed".to_vec();
        for i in 0..n {data.extend_from_slice(&word(i)[..if i%2==0 {1} else {32}]);}
        (n,Returned(bytes(&Keccak256::digest(data))))
    });
    run(src,&cases);
}
