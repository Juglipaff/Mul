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
