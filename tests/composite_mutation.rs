#[path = "common/runtime.rs"]
mod runtime;
#[path = "common/analysis.rs"]
mod support;

use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};
use support::{checked, literal, word};

fn bytes(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(),data.to_vec()].concat()
}

fn compile(source: &str) -> Vec<u8> {
    mulc::compile(source).unwrap_or_else(|e| panic!("rejected {source}: {e:#}"))
}

fn linked(source: &str, imports: &[(&str,&str)]) -> Vec<u8> {
    mulc::codegen::generate_typed(&checked(source,imports)).expect("emit imported program")
}

fn run(source: &str, cases: &[(u128,Outcome)]) {
    let code = compile(source);
    for (value,expected) in cases {
        assert_eq!(&execute(&code,*value),expected,"{source} with callvalue={value}");
    }
}

fn counter(body: &str) -> String {
    format!("fn tick()->uint{{
        (bool ok,bytes data)=call({},0,0x);
        if(!ok){{revert 'counter';}}
        return uint(data);
    }} {body}",literal(&runtime::COUNTER))
}

macro_rules! cases {
    ($($name:ident: $source:expr, $value:expr => $result:expr;)+) => {$(
        #[test]
        fn $name() {
            run($source,&[($value,$result)]);
        }
    )+};
}

macro_rules! guarded {
    ($($name:ident: $source:expr, $good:expr => $expected:expr, $bad:expr;)+) => {$(
        #[test]
        fn $name() {
            run($source,&[($good,Returned($expected)),($bad,Reverted(vec![]))]);
        }
    )+};
}


fn sequence(items: &[Vec<u8>]) -> Vec<u8> {
    [(items.len() as u32).to_le_bytes().to_vec(),items.concat()].concat()
}

fn words(values: &[u128]) -> Vec<u8> {
    sequence(&values.iter().copied().map(word).collect::<Vec<_>>())
}

fn blobs(values: &[&[u8]]) -> Vec<u8> {
    sequence(&values.iter().map(|v| bytes(v)).collect::<Vec<_>>())
}

fn array(values: &[u128]) -> String {
    if values.is_empty() { return "uint[]()".into(); }
    format!("[{}]",values.iter().map(u128::to_string).collect::<Vec<_>>().join(","))
}

fn matrix(rows: &[Vec<u128>]) -> Vec<u8> {
    sequence(&rows.iter().map(|r| words(r)).collect::<Vec<_>>())
}

fn bucket(tag: u128, cells: &[u128], memo: &[u8]) -> Vec<u8> {
    bytes(&[word(tag),words(cells),bytes(memo)].concat())
}

fn payload(data: &[u8]) -> String {
    if data.len()==20 { format!("slice({}00,0,20)",literal(data)) } else { literal(data) }
}

const FILTER: &str = "uint[] a=uint[]();uint i=0;while{if(i>=callvalue()){break;}
    if(i%2==0){push(a,i);}i=i+1;}halt a;";
const SKIP: &str = "uint[] a=uint[]();uint i=0;while{if(i>=callvalue()){break;}
    uint x=i;i=i+1;if(x%2!=0){continue;}push(a,x);}halt a;";
const HELPER: &str = "fn add(uint[] xs,uint n)->uint[]{if(n%2==0){push(xs,n);}return xs;}
    uint[] a=uint[]();uint i=0;while{if(i>=callvalue()){break;}a=add(a,i);i=i+1;}halt a;";

fn evens(n: u128) -> Vec<u8> {
    words(&(0..n).filter(|i|i%2==0).collect::<Vec<_>>())
}

mod ownership {
    use super::*;

    cases! {
        no_shared_storage_after_rejoin: "uint[] a=[1,2];uint[] b=a;push(a,3);b=a;
        pop(a);push(b,4);a[0]=5;halt concat(a,b);",0 => Returned(words(&[5,2,1,2,3,4]));
        extracted_child_outlives_parent: "uint[][] a=[[1],[2,3]];uint[] x=a[1];pop(a);push(a,[4]);
        push(x,5);a[1][0]=6;halt concat(a[1],x);",0 => Returned(words(&[6,2,3,5]));
        parent_keeps_replaced_child: "uint[] x=[1];uint[][] a=[x,x];x=uint[]();push(x,7);
        a[1]=x;push(a[1],8);push(a,x);x[0]=9;halt a;",0 =>
            Returned(matrix(&[vec![1],vec![7,8],vec![7]]));
        overlapping_slice_assignments: "uint[] x=[1,2,3,4];uint[] a=slice(x,0,3);uint[] b=slice(x,1,3);
        pop(a);push(a,b[1]);b[0]=7;x[2]=8;halt concat(x,concat(a,b));",0 =>
            Returned(words(&[1,2,8,4,1,2,3,7,3,4]));
        splice_from_own_tail: "uint[] a=[1,2,3,4];uint[] old=a;
        a=concat(slice(a,2,2),slice(a,0,2));a[1]=a[3];push(a,old[3]);halt concat(a,old);",0 =>
            Returned(words(&[3,2,1,2,4,1,2,3,4]));
        child_replacement_from_sibling: "uint[][] a=[[1,2],[3],[4]];uint[][] old=a;
        a[1]=a[0];a[0]=a[2];pop(a[1]);push(a[0],8);halt concat(old,a);",0 =>
            Returned(matrix(&[vec![1,2],vec![3],vec![4],vec![4,8],vec![1],vec![4]]));
        fixed_parent_dynamic_children: "bytes[2] a=['x','yz'];bytes[2] b=a;
        a[1]=concat(a[0],b[1]);b[0]=0x;a[0]=b[0];halt a;",0 =>
            Returned(bytes(&[bytes(b""),bytes(b"xyz")].concat()));
        nested_fixed_rows: "uint[2] row=[7,9];uint[2][] rows=[row,row];uint[2][] saved=rows;
        rows[1][0]=3;push(rows,rows[1]);rows[1][1]=0;halt concat(rows,saved);",0 =>
            Returned(sequence(&[[7,9],[3,0],[3,9],[7,9],[7,9]].map(|[a,b]|[word(a),word(b)].concat())));
        nested_record_replacement: "struct Boxed {uint tag;uint[] cells;bytes memo;}
        Boxed x=Boxed(1,[4],'abc');Boxed[] a=[x,x];Boxed[] old=a;
        a[1]=a[0];a[0].tag=8;push(a[1].cells,9);a[1].memo=0x;pop(a[0].cells);
        halt concat(old,a);",0 => Returned(sequence(&[bucket(1,&[4],b"abc"),bucket(1,&[4],b"abc"),
                bucket(8,&[],b"abc"),bucket(1,&[4,9],b"")]));
        snapshot_inside_record: "struct Pair {bytes[] left;bytes[] right;}bytes[] xs=['a','b'];
        Pair p=Pair(xs,xs);Pair q=p;pop(p.left);push(p.right,'c');q.left[1]='z';
        halt concat(concat(p.left,p.right),concat(q.left,q.right));",0 =>
            Returned(blobs(&[b"a",b"a",b"b",b"c",b"a",b"z",b"a",b"b"]));
        three_level_path: "struct Page {uint[][] rows;}struct Book {Page[] pages;}
        Page p=Page([[1],[2]]);Book b=Book([p,p]);Book old=b;
        push(b.pages[1].rows[0],9);b.pages[1].rows[1][0]=7;pop(b.pages[0].rows);
        halt concat(concat(b.pages[0].rows,b.pages[1].rows),old.pages[1].rows);",0 =>
            Returned(matrix(&[vec![1],vec![1,9],vec![7],vec![1],vec![2]]));
        repeated_child_construction: "bytes[] a=['a'];bytes[][] xs=bytes[][]();uint i=0;
        while{if(i==3){break;}push(xs,a);a[0]=concat(a[0],'!');i=i+1;}
        xs[1][0]='b';halt xs;",0 =>
            Returned(sequence(&[blobs(&[b"a"]),blobs(&[b"b"]),blobs(&[b"a!!"])]));
        dead_parent_live_last_child: "struct Batch {uint[] a;}Batch[] b=[Batch([4,5])];
        uint[] tail=b[0].a;pop(b);push(b,Batch([9]));tail[1]=b[0].a[0];halt tail;",0 =>
            Returned(words(&[4,9]));
        narrow_fields_preserve_neighbors: "struct Flag {bool yes;address who;bool active;}
        Flag[] a=[Flag(false,self(),true)];push(a,a[0]);a[0].who=caller();a[1].active=false;
        a[1].yes=true;halt a;",0 => Returned(sequence(&[
                [vec![0],runtime::USER.to_vec(),vec![1]].concat(),[vec![1],runtime::VM.to_vec(),vec![0]].concat()]));
        shrink_and_reuse_full_width: "uint[] a=[0,~callvalue()];uint[] old=a;pop(a);
        push(a,1<<255);a[0]=a[1]+a[1];halt concat(old,a);",0 =>
            Returned(sequence(&[word(0),vec![255;32],word(0),[vec![128],vec![0;31]].concat()]));
    }

    #[test]
    fn resizing_middle_child_keeps_both_neighbors_and_snapshot() {
        for n in [0,1,19,20,21,31,32,33,63,64,65,255,256,257,1024] {
            let data=(0..n).map(|i|(i*73+11) as u8).collect::<Vec<_>>();
            let src=format!("bytes[] a=['left','old','right'];bytes[] old=a;
            a[callvalue()]={};push(a,a[1]);a[1]=0x;halt concat(old,a);",payload(&data));
            run(&src,&[(1,Returned(blobs(&[b"left",b"old",b"right",b"left",b"",b"right",&data])))]);
        }
    }

    #[test]
    fn growth_across_count_prefix_boundaries_keeps_every_element() {
        for n in [3,4,7,8,15,16,31,32,63,64,127,128,254,255,256,257] {
            let mut xs=(0..n).collect::<Vec<u128>>();
            let src=format!("uint[] a={};uint[] old=a;push(a,callvalue());pop(a);pop(a);
            push(a,999);push(a,callvalue());halt concat(old,a);",array(&xs));
            let mut both=xs.clone();
            xs.pop();
            xs.extend([999,42]);
            both.extend(xs);
            run(&src,&[(42,Returned(words(&both)))]);
        }
    }
}

mod control {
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
}

mod effects {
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
}

mod properties {
    use super::*;
    use proptest::prelude::*;
    use std::fmt::Write;
    use ethabi::{Token,encode};
    use sha3::{Digest,Keccak256};

    fn data() -> impl Strategy<Value=Vec<u8>> {
        prop_oneof![
            0usize..97,
            prop::sample::select(vec![0usize,1,19,20,21,31,32,33,63,64,65,127,128,129]),
        ].prop_flat_map(|n|prop::collection::vec(any::<u8>(),n))
    }

    fn values() -> impl Strategy<Value=Vec<u128>> {
        prop::collection::vec(any::<u128>(),0..10)
    }

    fn tokens(xs: &[u128]) -> Token {
        Token::Array(xs.iter().map(|&v|Token::Uint(v.into())).collect())
    }

    fn history(ops: &[(usize,u8,usize,u16)]) -> (String,Vec<u8>) {
        let mut src=String::from("uint[][] rows=[[1,2],[3],uint[]()];uint[][] saved=rows;");
        let mut rows=vec![vec![1u128,2],vec![3],vec![]];
        let mut saved=rows.clone();
        for &(i,op,seed,x) in ops {
            let other=(i+1)%3;
            let len=rows[i].len();
            match op {
                0 if len>0 => {
                    writeln!(src,"pop(rows[{i}]);").unwrap();
                    rows[i].pop();
                }
                1 if len>0 => {
                    let k=seed%len;
                    writeln!(src,"rows[{i}][{k}]={x};").unwrap();
                    rows[i][k]=x.into();
                }
                2 => {
                    writeln!(src,"rows[{i}]=rows[{other}];").unwrap();
                    rows[i]=rows[other].clone();
                }
                3 => {
                    src.push_str("saved=rows;");
                    saved=rows.clone();
                }
                4 => {
                    writeln!(src,"rows[{i}]=saved[{other}];").unwrap();
                    rows[i]=saved[other].clone();
                }
                5 => {
                    let k=seed%(len+1);
                    writeln!(src,"rows[{i}]=slice(rows[{i}],{k},{});",len-k).unwrap();
                    rows[i]=rows[i][k..].to_vec();
                }
                _ => {
                    writeln!(src,"push(rows[{i}],{x});").unwrap();
                    rows[i].push(x.into());
                }
            }
        }
        src.push_str("halt concat(saved,rows);");
        saved.extend(rows);
        (src,matrix(&saved))
    }

    proptest! {
        #![proptest_config(ProptestConfig {cases:24,max_shrink_iters:24,failure_persistence:None,..Default::default()})]

        #[test]
        fn nested_mutation_history_matches_value_model(
            ops in prop::collection::vec((0usize..3,0u8..8,0usize..32,any::<u16>()),1..17)
        ) {
            let (src,expected)=history(&ops);
            run(&src,&[(0,Returned(expected))]);
        }

        #[test]
        fn runtime_dispatch_matches_stack_model(ops in prop::collection::vec(0u128..6,1..22)) {
            let src=format!("uint[] ops={};uint[] a=[7];uint[] old=a;uint i=0;
            while{{if(i==callvalue()){{break;}}uint op=ops[i];i=i+1;
            if(op==0){{old=a;continue;}}if(op==1){{a=old;continue;}}
            if(op==2&&len(a)>0){{pop(a);continue;}}
            if(op==3&&len(a)>0){{a[0]=i;continue;}}push(a,i);}}halt [old,a];",array(&ops));
            let mut a=vec![7];
            let mut old=a.clone();
            let mut cases=vec![(0,Returned(matrix(&[old.clone(),a.clone()])))];
            for (k,&op) in ops.iter().enumerate() {
                let i=k as u128+1;
                match op {
                    0=>old=a.clone(),
                    1=>a=old.clone(),
                    2 if !a.is_empty()=>{a.pop();},
                    3 if !a.is_empty()=>a[0]=i,
                    _=>a.push(i),
                }
                if k+1==ops.len() || k==ops.len()/2 {
                    cases.push((i,Returned(matrix(&[old.clone(),a.clone()]))));
                }
            }
            run(&src,&cases);
        }

        #[test]
        fn first_invalid_operation_reverts_even_if_output_discarded(ops in prop::collection::vec(any::<bool>(),1..20)) {
            let mut src=String::from("uint[] xs=[0];");
            let mut len=Some(1usize);
            for push in ops {
                if push {
                    src.push_str("push(xs,callvalue());");
                    len=len.map(|n|n+1);
                } else {
                    src.push_str("pop(xs);");
                    len=len.and_then(|n|n.checked_sub(1));
                }
            }
            src.push_str("halt 42;");
            run(&src,&[(7,if len.is_some() {Returned(word(42))} else {Reverted(vec![])})]);
        }

        #[test]
        fn filtered_helper_and_inline_forms_agree(n in 0u128..41) {
            for src in [FILTER,SKIP,HELPER] {run(src,&[(n,Returned(evens(n)))]);}
        }

        #[test]
        fn branch_selects_snapshot_before_independent_edits(a in values(), b in values(), x in any::<u128>()) {
            let src=format!("uint[] a={};uint[] b={};uint[] c=a;if(callvalue()!=0){{c=b;}}
            push(a,5);push(b,7);push(c,{x});halt [a,b,c];",array(&a),array(&b));
            let cases=[0,1].map(|n|{
                let mut c=if n==0 {a.clone()} else {b.clone()};
                c.push(x);
                (n,Returned(matrix(&[[a.clone(),vec![5]].concat(),[b.clone(),vec![7]].concat(),c])))
            });
            run(&src,&cases);
        }

        #[test]
        fn overlapping_children_after_slice_and_concat(xs in values(), seed in 0usize..64, x in any::<u128>()) {
            let k=seed%(xs.len()+1);
            let src=format!("uint[] a={};uint[] b=slice(a,callvalue(),len(a)-callvalue());
            uint[] c=concat(b,b);push(b,{x});push(a,4);push(c,5);halt [a,b,c];",array(&xs));
            let tail=xs[k..].to_vec();
            let result=matrix(&[[xs,vec![4]].concat(),[tail.clone(),vec![x]].concat(),[tail.clone(),tail,vec![5]].concat()]);
            run(&src,&[(k as u128,Returned(result))]);
        }

        #[test]
        fn changing_record_widths_preserves_original(tag in any::<u128>(), xs in values(), a in data(), b in data()) {
            let src=format!("struct Bucket {{uint tag;uint[] cells;bytes memo;}}
            Bucket r=Bucket({tag},{},{});Bucket[] out=[r,r];out[1].memo={};
            push(out[1].cells,callvalue());out[1].tag=8;halt out;",array(&xs),payload(&a),payload(&b));
            let old=bucket(tag,&xs,&a);
            let new=bucket(8,&[xs,vec![17]].concat(),&b);
            run(&src,&[(17,Returned(sequence(&[old,new])))]);
        }

        #[test]
        fn bytes_history_keeps_mixed_width_snapshots(parts in prop::collection::vec(data(),1..8)) {
            let mut src=String::from("bytes b=0x;bytes[] log=bytes[]();");
            let mut b=Vec::new();
            let mut expected=Vec::new();
            for part in parts {
                write!(src,"push(log,b);b=concat(b,{});",payload(&part)).unwrap();
                expected.push(bytes(&b));
                b.extend(part);
            }
            src.push_str("push(log,b);halt log;");
            expected.push(bytes(&b));
            run(&src,&[(0,Returned(sequence(&expected)))]);
        }

        #[test]
        fn replacing_array_fields_keeps_wire_snapshots(xs in values(), ys in values(), tag in any::<u128>()) {
            let src=format!("struct R {{uint n;uint[] values;}}R[] rows=[R({tag},{}),R(0,{})];
            bytes old=(R[]).encode(rows);rows[0].values=rows[1].values;
            push(rows[1].values,callvalue());halt concat(old,(R[]).encode(rows));",array(&xs),array(&ys));
            let wire=|left:&[u128],right:&[u128]|encode(&[Token::Array(vec![
                Token::Tuple(vec![Token::Uint(tag.into()),tokens(left)]),
                Token::Tuple(vec![Token::Uint(0.into()),tokens(right)])])]);
            let result=[wire(&xs,&ys),wire(&ys,&[ys.clone(),vec![9]].concat())].concat();
            run(&src,&[(9,Returned(bytes(&result)))]);
        }

        #[test]
        fn indexing_after_helper_checks_current_count(xs in values(), n in 0usize..14) {
            let src=format!("fn grow(uint[] a)->uint[]{{push(a,7);return a;}}
            uint[] a=grow({});pop(a);a[callvalue()]=8;halt a;",array(&xs));
            let expected=if n<xs.len() {
                let mut out=xs;
                out[n]=8;
                Returned(words(&out))
            } else {Reverted(vec![])};
            run(&src,&[(n as u128,expected)]);
        }

        #[test]
        fn simultaneous_accumulators_survive_unrelated_allocations(n in 0u128..21, divisor in 2u128..7) {
            let src=format!("uint[] a=uint[]();uint[] b=uint[]();uint i=0;while{{if(i==callvalue()){{break;}}
            bytes tmp=concat(bytes(i),'!');uint x=uint(slice(tmp,0,32));
            if(i%{divisor}==0){{push(a,x);}}else{{push(b,x);}}i=i+1;}}halt [a,b];");
            let (a,b):(Vec<_>,Vec<_>)=(0..n).partition(|i|*i%divisor==0);
            run(&src,&[(n,Returned(matrix(&[a,b])))]);
        }

        #[test]
        fn effect_count_tracks_taken_branch(n in 0u128..18, period in 2u128..6) {
            let src=counter(&format!("uint[] a=uint[]();uint i=0;while{{if(i==callvalue()){{break;}}
            if(i%{period}==0){{push(a,tick());}}i=i+1;}}push(a,tick());halt a;"));
            let count=(0..n).filter(|i|i%period==0).count() as u128;
            run(&src,&[(n,Returned(words(&(1..=count+1).collect::<Vec<_>>())))]);
        }

        #[test]
        fn shrink_regrow_hash_matches_logical_payload(data in data(), cut in 0usize..256, suffix in data()) {
            let k=cut%(data.len()+1);
            let src=format!("bytes b={};bytes saved=b;b=slice(b,0,callvalue());
            b=concat(b,{});halt concat(keccak(saved),keccak(b));",payload(&data),payload(&suffix));
            let next=[&data[..k],suffix.as_slice()].concat();
            let expected=[Keccak256::digest(&data).to_vec(),Keccak256::digest(next).to_vec()].concat();
            run(&src,&[(k as u128,Returned(bytes(&expected)))]);
        }
    }
}

mod performance {
    use super::*;
    use ethabi::{Token, encode};
    use revm::primitives::hex;
    use sha3::{Digest, Keccak256};
    use proptest::prelude::*;
    use revm::primitives::Address;
    use serde_json::{Value, json};
    use std::{collections::BTreeMap, sync::OnceLock};

    mod engine {
        include!("../benches/performance/engine.rs");
    }

    mod hand {
        include!("../benches/performance/hand.rs");
    }

    mod workloads {
        include!("../benches/performance/workloads.rs");
    }

    use engine::Env;
    use workloads::Case;

    const FUNDS: u128 = 100_001;
    const RESERVE_IN: u128 = 1_000_000;
    const RESERVE_OUT: u128 = 2_000_000;

    fn num(n: u128) -> Token {
        Token::Uint(n.into())
    }

    fn address(a: Address) -> Token {
        Token::Address(ethabi::Address::from_slice(a.as_slice()))
    }

    fn selector(signature: &str) -> Vec<u8> {
        Keccak256::digest(signature.as_bytes())[..4].to_vec()
    }

    fn abi(signature: &str, args: &[Token]) -> Vec<u8> {
        [selector(signature),encode(args)].concat()
    }

    struct Fixture {
        env: Env,
        imports: BTreeMap<String,String>,
        cases: BTreeMap<String,Case>,
    }

    fn fixture() -> &'static Fixture {
        static FIXTURE: OnceLock<Fixture> = OnceLock::new();
        FIXTURE.get_or_init(|| {
            let (env, imports) = Env::fixture();
            let cases = workloads::all(&env).into_iter().map(|c| (c.name.clone(),c)).collect();
            Fixture {env,imports,cases}
        })
    }

    const FIELDS: [&str;6] = ["transaction gas","execution gas","program bytes","calldata gas","EVM steps","peak frame bytes"];

    #[derive(Clone,Copy,Debug)]
    struct Cost([u64;6]);

    impl Cost {
        fn read(metrics: &Value) -> Self {
            Self([&metrics["tx_gas"],&metrics["execution_gas"],&metrics["program"]["bytes"],
                &metrics["calldata_gas"],&metrics["steps"],&metrics["peak_frame_bytes"]]
                .map(|v| v.as_u64().expect("benchmark metric")))
        }

        fn excess(self, limit: Self) -> Vec<String> {
            FIELDS.iter().zip(self.0).zip(limit.0).filter_map(|((field,value),cap)| {
                (value>cap).then(|| format!("{field} {value} exceeds {cap}"))
            }).collect()
        }
    }

    const IDENTITY: &str = "0x0000000000000000000000000000000000000004";
    fn sample(src: &str, value: u128, expected: &[u8], calls: usize) -> (Cost,engine::Effects) {
        let case=Case {
            name:format!("array mutation, value {value}, calls {calls}"),source:src.into(),
            value,expected:expected.to_vec(),calls,revert:false,hand:vec![],native:vec![],
        };
        let (m,effects)=fixture().env.measure(&case,"Mul",Some(&compile(src)));
        (Cost::read(&m),effects)
    }
    fn workload(name: &str, src: Option<&str>) -> Cost {
        let f=fixture();
        let case=&f.cases[name];
        let imports:Vec<_>=f.imports.iter().map(|(k,v)|(k.as_str(),v.as_str())).collect();
        let code=linked(src.unwrap_or(&case.source),&imports);
        let (_,native)=f.env.measure(case,"Solidity",None);
        let (_,manual)=f.env.measure(case,"handwritten",Some(&case.hand));
        let (metrics,effects)=f.env.measure(case,"Mul",Some(&code));
        assert_eq!(effects,manual,"{name}: handwritten V1 effects");
        assert_eq!(effects,native,"{name}: Solidity effects");
        Cost::read(&metrics)
    }

    fn check(name: &str, actual: Cost, limit: Cost) {
        let errors=actual.excess(limit);
        assert!(errors.is_empty(),"{name}: {}\nactual {actual:?}, limit {limit:?}",errors.join(", "));
    }

    fn relative(name: &str, actual: Cost, reference: Cost, delta: [u64;6]) {
        check(name,actual,Cost(std::array::from_fn(|i|reference.0[i]+delta[i])));
    }

    fn target(name: &str, gas: u64) {
        let cost=workload(name,None);
        assert!(cost.0[0]<=gas,"{name}: {} tx gas exceeds {gas}",cost.0[0]);
    }

    #[test]
    fn benchmark_growth_at_32() { target("grow/32",600_000); }

    #[test]
    fn benchmark_indexed_mutation_at_32() { target("array_update/32",700_000); }

    #[test]
    fn benchmark_append_at_32() { target("append_words/32",600_000); }

    #[test]
    fn earlier_financial_targets_remain_intact() {
        for (name,gas) in [("reads/16",500_000),("swap_v2",600_000),("swap_v3",300_000),("batch/8",1_500_000)] {
            target(name,gas);
        }
    }

    #[test]
    fn all_benchmark_mutation_sizes_match_both_references() {
        for family in ["grow","append_words","array_update","array_literal"] {
            for n in [0,1,4,16,32] {
                if n==0 && matches!(family,"array_update"|"array_literal") {continue;}
                workload(&format!("{family}/{n}"),None);
            }
        }
    }

    fn marginal(family: &str, gas: u64, literal: bool) {
        let mut previous=workload(&format!("{family}/1"),None);
        let mut old=1;
        for n in [4u64,16,32] {
            let current=workload(&format!("{family}/{n}"),None);
            let extra=n-old;
            let code=if literal {40*extra} else {0};
            let input=if literal {240*extra} else {0};
            relative(&format!("{family}/{old} to {n}"),current,previous,
                [gas*extra+input,gas*extra,code,input,gas*extra/3,128+96*extra]);
            previous=current;
            old=n;
        }
    }

    #[test]
    fn growth_marginal_execution() {marginal("grow",16_000,false);}

    #[test]
    fn byte_append_marginal_execution() {marginal("append_words",16_000,false);}

    #[test]
    fn indexed_write_marginal_execution() {marginal("array_update",19_000,true);}

    fn scale(src: &str, counts: &[u128], expected: impl Fn(u128)->Vec<u8>, gas: u64, live: u64) {
        let code=compile(src);
        let measure=|n:u128| {
            let case=Case {name:format!("mutation n={n}: {src}"),source:src.into(),value:n,
                expected:expected(n),calls:0,revert:false,hand:vec![],native:vec![]};
            Cost::read(&fixture().env.measure(&case,"Mul",Some(&code)).0)
        };
        let first=measure(counts[0]);
        let mut previous=first;
        for pair in counts.windows(2) {
            let n=pair[1];
            let current=measure(n);
            let steps=(n-pair[0]) as u64;
            let cost=gas*steps;
            let peak=first.0[5]+256+live*((n-counts[0]) as u64);
            check(&format!("{src}\n{} to {n} iterations",pair[0]),current,Cost([
                previous.0[0]+cost,previous.0[1]+cost,first.0[2],first.0[3],previous.0[4]+cost/3,peak
            ]));
            previous=current;
        }
    }

    const GROW: &str="uint[] a=uint[]();uint i=0;while{if(i==callvalue()){break;}push(a,i);i=i+1;}halt a;";
    const WRITE: &str="uint[] a=[0,0,0,0];uint i=0;while{if(i==callvalue()){break;}
    if(i%2==0){a[0]=i;}else{a[1]=i;}i=i+1;}halt a;";
    const CHURN: &str="uint[] a=[9];uint i=0;while{if(i==callvalue()){break;}push(a,i);
    if(i%2==0){a[0]=a[1];}pop(a);i=i+1;}halt a;";
    const SNAPSHOT: &str="uint[] a=[0,0];uint[] old=a;uint i=0;while{if(i==callvalue()){break;}
    if(i==3){old=a;}a[i%2]=i;i=i+1;}halt concat(old,a);";
    const NESTED: &str="struct Row {uint[] a;bytes tag;}Row[] rows=[Row([0,0],'a'),Row([0,0],'b')];
    uint i=0;while{if(i==callvalue()){break;}rows[i%2].a[0]=i;i=i+1;}
    halt concat(rows[0].a,rows[1].a);";
    const CYCLES: &[u128]=&[1,8,32,128,512];

    fn pair(n: u128) -> [u128;2] {
        let mut out=[0,0];
        for i in 0..n {out[(i%2) as usize]=i;}
        out
    }

    fn range(n: u128) -> Vec<u8> {words(&(0..n).collect::<Vec<_>>())}

    #[test]
    fn unbounded_growth_charges_only_live_output() {
        scale(GROW,CYCLES,range,18_000,112);
    }

    #[test]
    fn branch_growth_tracks_selected_elements() {
        scale(FILTER,CYCLES,evens,30_000,64);
    }

    #[test]
    fn continue_does_not_pin_discarded_iterations() {
        scale(SKIP,&[1,8,32,128],evens,35_000,64);
    }

    #[test]
    fn helper_growth_has_linear_space_and_time() {
        scale(HELPER,&[1,8,32,96],evens,90_000,96);
    }

    #[test]
    fn conditional_writes_have_fixed_workspace() {
        scale(WRITE,CYCLES,|n|{let [a,b]=pair(n);words(&[a,b,0,0])},46_000,0);
    }

    #[test]
    fn nested_record_updates_do_not_accumulate_old_parents() {
        scale(NESTED,&[1,8,32,96],|n|{let [a,b]=pair(n);words(&[a,0,b,0])},78_000,0);
    }

    #[test]
    fn push_pop_at_constant_length_reuses_space() {
        scale(CHURN,&[1,8,32,128],|n|words(&[pair(n)[0]]),80_000,0);
    }

    #[test]
    fn one_live_snapshot_costs_one_copy() {
        scale(SNAPSHOT,&[4,8,32,128],|n|words(&[pair(3),pair(n)].concat()),52_000,0);
    }

    #[test]
    fn changing_nested_payload_keeps_only_latest_child() {
        let src="struct R {bytes memo;}R[] a=[R(0x)];uint i=0;while{if(i==callvalue()){break;}
        a[0].memo=concat('!',bytes(i));i=i+1;}halt a[0].memo;";
        scale(src,&[1,8,32,128],|n|bytes(&[vec![33],word(n-1)].concat()),85_000,0);
    }

    #[test]
    fn nested_loop_append_linear_in_total_output() {
        let src="uint[] a=uint[]();uint i=0;while{if(i==callvalue()){break;}
        uint j=0;while{if(j==3){break;}push(a,3*i+j);j=j+1;}i=i+1;}halt a;";
        scale(src,&[1,4,16,32],|n|range(3*n),120_000,320);
    }

    #[test]
    fn independent_builders_share_no_mutable_payloads() {
        let src="uint[] a=uint[]();uint[] b=uint[]();uint i=0;while{if(i==callvalue()){break;}
        if(i%2==0){push(a,i);}else{push(b,i);}i=i+1;}halt concat(a,b);";
        scale(src,&[2,8,32,128],|n|{
            let (mut a,b):(Vec<_>,Vec<_>)=(0..n).partition(|i|*i%2==0);
            a.extend(b);
            words(&a)
        },50_000,192);
    }

    #[test]
    fn temporary_abi_frames_do_not_pin_array_history() {
        let src="uint[] a=uint[]();uint i=0;while{if(i==callvalue()){break;}
        bytes tmp=(uint256,bytes).encode(i,'x');(uint x,bytes tag)=(uint256,bytes).decode(tmp);
        if(len(tag)!=1){revert;}push(a,x);i=i+1;}halt a;";
        scale(src,&[1,8,32,64],range,80_000,128);
    }

    #[test]
    fn sparse_writes_do_not_reserve_space_for_untaken_branches() {
        let src="uint[] a=uint[]();uint i=0;while{if(i==callvalue()){break;}
        if(i<2){push(a,i);}i=i+1;}halt a;";
        scale(src,&[2,8,32,128,512],|_|words(&[0,1]),26_000,0);
    }

    #[test]
    fn runtime_record_growth_includes_readback_and_mutation() {
        let src="struct R {uint id;bytes tag;}R[] a=R[]();uint i=0;while{if(i==callvalue()){break;}
        push(a,R(i,'x'));if(i%2==0){a[i].id=i+1;}i=i+1;}halt a;";
        scale(src,&[1,8,16,32],|n|sequence(&(0..n).map(|i|
            bytes(&[word(i+u128::from(i%2==0)),bytes(b"x")].concat())).collect::<Vec<_>>()),225_000,448);
    }

    fn width_independence(len: usize, n: u128) {
        let measure=|width:usize| {
            let src=format!("uint[] a={};uint[] saved=a;uint i=0;while{{if(i==callvalue()){{break;}}
            if(i%2==0){{a[0]=i;}}else{{a[{}]=i;}}i=i+1;}}halt a[0]+a[{}]+saved[0];",
                array(&vec![0;width]),width-1,width-1);
            sample(&src,n,&word(pair(n).iter().sum()),0).0
        };
        let small=measure(2);
        let wide=measure(len);
        let extra=(len-2) as u64;
        relative("fixed number of writes with a retained snapshot",wide,small,
            [20_000+2200*extra,16_000+1800*extra,48*extra,400*extra,5000+540*extra,256+64*extra]);
    }

    #[test]
    fn writes_to_large_shared_array_do_not_copy_each_round() {
        width_independence(128,32);
    }

    fn equivalent(src: &str, control: &str, n: u128, expected: Vec<u8>, per_item: u64) {
        let (cost,effects)=sample(src,n,&expected,0);
        let (reference,other)=sample(control,n,&expected,0);
        assert_eq!(effects,other,"{src}");
        let extra=per_item*n as u64;
        relative(src,cost,reference,[80_000+extra,65_000+extra,1800,15_000,20_000+extra/3,512+32*n as u64]);
    }

    #[test]
    fn conditional_and_continue_have_comparable_cost() {
        equivalent(SKIP,FILTER,32,evens(32),9_000);
    }

    #[test]
    fn helper_and_inline_filter_have_comparable_cost() {
        equivalent(HELPER,FILTER,32,evens(32),45_000);
    }

    #[test]
    fn transfer_rolls_back_after_late_nested_bounds_error() {
        let prefix=fixture().cases["rollback"].source.strip_suffix("revert;").unwrap();
        let src=format!("{prefix}uint[][] a=[[1,2]];uint[] old=a[0];pop(a[0]);
        a[0][len(old)-1]=7;halt a;");
        workload("rollback",Some(&src));
    }

    #[test]
    fn transfer_rolls_back_after_empty_pop() {
        let case=&fixture().cases["rollback"];
        let prefix=case.source.strip_suffix("revert;").unwrap();
        let src=format!("{prefix}uint[] a=[1];pop(a);pop(a);halt a;");
        workload("rollback",Some(&src));
    }

    #[test]
    fn interleaved_calls_only_keep_selected_results() {
        let src=format!("bytes[] a=bytes[]();uint i=0;while{{if(i==callvalue()){{break;}}
        (bool ok,bytes reply)=call({IDENTITY},0,bytes(i));if(!ok){{revert;}}
        if(i%2==0){{push(a,reply);}}i=i+1;}}halt a;");
        for n in [1,8,32] {
            let expected=sequence(&(0..n).filter(|i|i%2==0).map(|i|bytes(&word(i))).collect::<Vec<_>>());
            let cost=sample(&src,n,&expected,n as usize).0;
            assert!(cost.0[5]<=2048+160*n as u64,"{n} calls: {cost:?}");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {cases:12,max_shrink_iters:12,failure_persistence:None,..Default::default()})]

        #[test]
        fn arbitrary_width_update_bound(width in 3usize..97, n in 8u128..49) {
            width_independence(width,n);
        }

        #[test]
        fn arbitrary_branch_and_continue_equivalence(n in 4u128..65) {
            equivalent(SKIP,FILTER,n,evens(n),9_000);
        }

        #[test]
        fn arbitrary_snapshot_lifetime(n in 5u128..81) {
            scale(SNAPSHOT,&[4,n],|k|words(&[pair(3),pair(k)].concat()),52_000,0);
        }

        #[test]
        fn arbitrary_pop_and_refill_cycles(n in 2u128..65) {
            scale(CHURN,&[1,n],|k|words(&[pair(k)[0]]),80_000,0);
        }

        #[test]
        fn arbitrary_density_and_offset(period in 2u128..8, offset in 0u128..8, rounds in 3u128..10) {
            let residue=offset%period;
            let src=format!("uint[] a=uint[]();uint i=0;while{{if(i==callvalue()){{break;}}
            if(i%{period}=={residue}){{push(a,i);}}i=i+1;}}halt a;");
            scale(&src,&[period,period*rounds],|n|words(&(0..n).filter(|i|i%period==residue).collect::<Vec<_>>()),
                32_000,112u64.div_ceil(period as u64));
        }

        #[test]
        fn arbitrary_append_widths(width in prop::sample::select(vec![1usize,19,20,31,32,33,64,65]), n in 4u128..49) {
            let part=(0..width).map(|i|(i*31+5) as u8).collect::<Vec<_>>();
            let src=format!("bytes b=0x;bytes part={};uint i=0;while{{if(i==callvalue()){{break;}}
            if(i%2==0){{b=concat(b,part);}}i=i+1;}}halt b;",payload(&part));
            scale(&src,&[2,n],|k|bytes(&part.repeat(k.div_ceil(2) as usize)),50_000,2*width as u64+16);
        }
    }

    fn workspace(src: &str, sizes: &[u128], expected: impl Fn(u128)->Vec<u8>, bytes_per_iteration: u64) {
        let code=compile(src);
        let peaks=sizes.iter().map(|&n|{
            let case=Case {name:format!("workspace at {n}: {src}"),source:src.into(),value:n,
                expected:expected(n),calls:0,revert:false,hand:vec![],native:vec![]};
            Cost::read(&fixture().env.measure(&case,"Mul",Some(&code)).0).0[5]
        }).collect::<Vec<_>>();
        for (&n,&peak) in sizes.iter().zip(&peaks) {
            let limit=peaks[0]+256+bytes_per_iteration*(n-sizes[0]) as u64;
            assert!(peak<=limit,"{n} iterations: {peak} B exceeds {limit} B; {sizes:?} -> {peaks:?} B\n{src}");
        }
    }

    #[test]
    fn memory_for_retained_snapshot_plateaus() {
        workspace(SNAPSHOT,&[4,8,32,128],|n|words(&[pair(3),pair(n)].concat()),0);
    }

    #[test]
    fn memory_for_nested_overwrites_plateaus() {
        workspace(NESTED,&[2,8,32,96],|n|{let [a,b]=pair(n);words(&[a,0,b,0])},0);
    }

    #[test]
    fn memory_for_alternating_growth_and_shrink_plateaus() {
        workspace(CHURN,&[2,8,32,128],|n|words(&[pair(n)[0]]),0);
    }

    #[test]
    fn memory_for_selected_values_tracks_live_count() {
        workspace(FILTER,&[2,8,32,128],evens,64);
    }

    #[test]
    fn repeated_hashing_keeps_one_current_buffer() {
        let src="bytes b=0x;bytes last=0x;uint i=0;while{if(i==callvalue()){break;}
        b=concat(b,bytes(i));last=keccak(b);i=i+1;}halt last;";
        workspace(src,&[1,8,32,128],|n|{
            let packed=(0..n).flat_map(word).collect::<Vec<_>>();
            bytes(&Keccak256::digest(packed))
        },96);
    }

    #[test]
    fn word_append_and_buffer_replacement_preserve_full_payload() {
        let src="bytes b=0x;uint i=0;while{if(i==callvalue()){break;}
        b=concat(b,bytes(i));i=i+1;}halt b;";
        scale(src,CYCLES,|n|bytes(&(0..n).flat_map(word).collect::<Vec<_>>()),18_000,112);
    }

    #[test]
    fn detached_argument_drives_exact_transfer_and_state_changes() {
        let case=&fixture().cases["transfer"];
        let (prefix,call)=case.source.split_once("(bool sent,bytes reply)").unwrap();
        let edited=call.replacen("encode(caller(),callvalue())","encode(caller(),saved[0])",1);
        assert_ne!(call,edited,"transfer fixture must consume the snapshot");
        let src=format!("{prefix}uint[] amounts=[callvalue()];uint[] saved=amounts;
        amounts[0]=0;push(amounts,9);(bool sent,bytes reply){edited}");
        workload("transfer",Some(&src));
    }

    #[test]
    fn mutated_record_drives_exact_transfer_and_state_changes() {
        let case=&fixture().cases["transfer"];
        let (prefix,call)=case.source.split_once("(bool sent,bytes reply)").unwrap();
        let edited=call.replacen("encode(caller(),callvalue())","encode(caller(),orders[0].amount)",1);
        assert_ne!(call,edited,"transfer fixture must consume the updated record");
        let src=format!("{prefix}struct Order {{uint amount;}}Order[] orders=[Order(0)];
        orders[0].amount=callvalue();(bool sent,bytes reply){edited}");
        workload("transfer",Some(&src));
    }

    mod budget_checks {
        include!("common/cost.rs");
    }
}

