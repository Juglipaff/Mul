use super::*;

cases! {
    snapshot_before_continue: "uint[] a=uint[]();uint[] old=uint[]();uint i=0;
        while{if(i==6){break;}i=i+1;if(i==3){old=a;continue;}push(a,i);}
        old[0]=7;halt concat(old,a);",0 => Returned(words(&[7,2,1,2,4,5,6]));
    break_after_growth: "uint[] a=uint[]();uint i=0;while{if(i==10){break;}push(a,i);
        if(i==callvalue()){break;}i=i+1;}push(a,len(a));halt a;",2 => Returned(words(&[0,1,2,3]));
    inner_break_outer_continue: "uint[] a=uint[]();uint i=0;while{if(i==4){break;}i=i+1;
        if(i==2){continue;}uint j=0;while{if(j==i){break;}push(a,10*i+j);
        if(j==1){break;}j=j+1;}}halt a;",0 => Returned(words(&[10,30,31,40,41]));
    both_branches_change_length: "uint[] a=[99];uint i=0;while{if(i==7){break;}
        if(i%3==2){pop(a);}else{push(a,i);}i=i+1;}halt a;",0 => Returned(words(&[99,0,3,6]));
    guard_depends_on_live_count: "uint[] a=[1,2,3,4,5];uint[] b=uint[]();
        while{if(len(a)==0){break;}push(b,a[len(a)-1]);pop(a);}halt b;",0 =>
        Returned(words(&[5,4,3,2,1]));
    shifted_live_storage: "uint[] a=[1];uint[] b=[2];uint i=0;while{if(i==4){break;}
        push(a,b[i]+1);push(b,a[i+1]+1);i=i+1;}halt concat(a,b);",0 =>
        Returned(words(&[1,3,5,7,9,2,4,6,8,10]));
    block_local_escapes: "uint[] a=uint[]();uint[] b=uint[]();uint i=0;while{if(i==4){break;}
        {uint[] tmp=[i,i+1];a=tmp;if(i==1){b=tmp;}tmp[0]=0;}push(a,i);i=i+1;}
        halt concat(a,b);",0 => Returned(words(&[3,4,3,1,2]));
    interleaved_scratch: "uint[] a=uint[]();bytes[] b=bytes[]();uint i=0;while{if(i==3){break;}
        bytes t=concat(bytes(i),'!');push(a,uint(slice(t,0,32)));push(b,slice(t,32,1));
        b[i]=concat(b[i],bytes(a[i]));i=i+1;}halt b;",0 =>
        Returned(sequence(&[0,1,2].map(|n|bytes(&[vec![33],word(n)].concat()))));
    helper_mutates_same_actual_twice: "fn pair(uint[] x,uint[] y)->(uint[] first,uint[] second){
        push(x,3);y[0]=4;return (x,y);}uint[] a=[1,2];(uint[] p,uint[] q)=pair(a,a);
        p[1]=7;push(q,8);halt concat(a,concat(p,q));",0 => Returned(words(&[1,2,1,7,3,4,2,8]));
    helper_returns_nested_snapshot: "struct R {uint[] data;}fn edit(R r)->R{
        push(r.data,9);return r;}R a=R([3]);R b=edit(a);b.data[0]=7;halt concat(a.data,b.data);",0 =>
        Returned(words(&[3,7,9]));
    recursive_child_keeps_parent: "fn extend(uint[][] a,uint n)->uint[][]{
        if(n==0){return a;}push(a[0],n);uint[][] result=extend(a,n-1);push(result,a[0]);return result;}
        uint[][] seed=[[0]];uint[][] result=extend(seed,3);halt concat(seed,result);",0 =>
        Returned(matrix(&[vec![0],vec![0,3,2,1],vec![0,3,2,1],vec![0,3,2],vec![0,3]]));
    early_return_with_saved_copy: "fn prefix(uint[] a,uint stop)->uint[]{uint i=0;while{
        if(i==stop){return a;}push(a,i);i=i+1;}}uint[] base=[9];uint[] out=prefix(base,callvalue());
        push(base,7);halt concat(base,out);",3 => Returned(words(&[9,7,9,0,1,2]));
    helper_mutation_discarded: "fn drop(uint[][] a){pop(a[0]);push(a,[7]);}
        uint[][] xs=[[1,2]];drop(xs);halt xs;",0 => Returned(matrix(&[vec![1,2]]));
    branch_changes_buffer_kind: "uint[] a=[1,2];uint[] b=[3,4];uint[] out=a;
        if(callvalue()!=0){out=b;}push(out,5);a[0]=7;b[1]=8;halt concat(out,concat(a,b));",1 =>
        Returned(words(&[3,4,5,7,2,3,8]));
}

#[test]
fn conditional_ownership_changes_only_taken_path() {
    let src="uint[] a=[1,2];uint[] saved=[9];if(callvalue()!=0){saved=a;}else{push(a,3);}
        a[1]=5;push(saved,6);halt concat(saved,a);";
    run(src,&[(0,Returned(words(&[9,6,1,5,3]))),(1,Returned(words(&[1,2,6,1,5])))]);
}

#[test]
fn same_filter_with_branch_continue_and_pass_by_value() {
    let cases=[0,1,2,3,7,8,9,16,31,32,33].map(|n|(n,Returned(evens(n))));
    for src in [FILTER,SKIP,HELPER] {run(src,&cases);}
}

#[test]
fn both_loop_exits_keep_the_last_successful_write() {
    let src="uint[] a=[1];uint i=0;while{if(i==callvalue()){break;}push(a,i+2);
        if(len(a)==4){pop(a);break;}i=i+1;}halt a;";
    run(src,&[(0,Returned(words(&[1]))),(1,Returned(words(&[1,2]))),
        (2,Returned(words(&[1,2,3]))),(100,Returned(words(&[1,2,3])))]);
}

#[test]
fn imported_helper_mutates_only_its_copy() {
    let src="import lib from 'edit.mul';uint[][] a=[[1],[2]];uint[][] b=lib.extend(a,callvalue());
        push(a[0],8);pop(b[1]);halt concat(a,b);";
    let code=linked(src,&[("edit.mul","export fn extend(uint[][] a,uint x)->uint[][]{
        push(a[0],x);push(a,a[0]);return a;}")]);
    assert_eq!(execute(&code,5),Returned(matrix(&[vec![1,8],vec![2],vec![1,5],vec![],vec![1,5]])));
}
