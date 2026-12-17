use super::*;
use ethabi::{Token,encode};
use sha3::{Digest,Keccak256};

cases! {
    recursive_return_survives_sibling_call: &format!("{ESCAPE}bytes a=build(3,'a');bytes b=build(2,'b');
        halt concat(b,a);"),0 => Returned(bytes(&[built(b"b",2),built(b"a",3)].concat()));
    slices_of_parent_and_child: "fn parts(bytes b,uint n)->(bytes first,bytes last){
        if(n==0){return (slice(b,0,1),slice(b,len(b)-1,1));}
        bytes t=concat(b,'!');(bytes a,bytes z)=parts(t,n-1);return (a,concat(z,b));}
        (bytes x,bytes y)=parts('ab',2);halt concat(x,y);",0 => Returned(bytes(b"a!ab!ab"));
    nested_returns_borrowed_and_new: "fn f(bytes x,uint n)->(bytes old,bytes next){
        if(n==0){return (x,concat(x,'!'));}(bytes a,bytes b)=f(x,n-1);return (a,concat(b,'?'));}
        bytes seed='a';(bytes a,bytes b)=f(seed,3);seed='z';halt concat(a,concat(b,seed));",0 =>
        Returned(bytes(b"aa!???z"));
    empty_and_nonempty_tuple_members: "fn triple(uint n)->(bytes a,uint b,bytes c){
        if(n==0){return (0x,7,'x');}(bytes l,uint k,bytes r)=triple(n-1);
        return (r,k+1,l);} (bytes a,uint n,bytes b)=triple(3);halt [a,bytes(n),b];",0 =>
        Returned(blobs(&[b"x",&word(10),b""]));
    tuple_aliases_detach_after_return: "fn dup(uint[] a,uint n)->(uint[] left,uint[] right){
        if(n==0){return (a,a);}push(a,n);(uint[] x,uint[] y)=dup(a,n-1);return (x,y);}
        uint[] original=[7];(uint[] a,uint[] b)=dup(original,2);a[0]=3;pop(b);push(original,4);
        halt [original,a,b];",0 => Returned(matrix(&[vec![7,4],vec![3,2,1],vec![7,2]]));
    returning_selected_child_preserves_siblings: "fn pick(uint[][] rows,uint n)->uint[]{
        if(n==0){return rows[1];}push(rows[1],n);return pick(rows,n-1);}
        uint[][] a=[[1],[2]];uint[] picked=pick(a,3);push(a[1],9);push(picked,8);halt concat(a[1],picked);",0 =>
        Returned(words(&[2,9,2,3,2,1,8]));
    nested_dynamic_paths: "struct R {uint[] ids;bytes memo;}fn chain(R x,uint n)->R[]{
        if(n==0){return [x];}R[] xs=chain(x,n-1);push(x.ids,n);x.memo=concat(x.memo,'!');
        push(xs,x);return xs;}R seed=R([4],'a');R[] out=chain(seed,2);
        out[1].ids[0]=7;out[2].memo=0x;halt out;",0 => {
            let row=|a:&[u128],b:&[u8]|bytes(&[words(a),bytes(b)].concat());
            Returned(sequence(&[row(&[4],b"a"),row(&[7,1],b"a!"),row(&[4,2],b"")]))
        };
    repeated_parent_snapshots: "fn walk(uint[] a,uint n)->uint[][]{
        if(n==0){return [a];}push(a,n);uint[][] child=walk(a,n-1);push(child,a);return child;}
        uint[][] xs=walk([9],3);xs[0][0]=1;halt xs;",0 =>
        Returned(matrix(&[vec![1,3,2,1],vec![9,3,2,1],vec![9,3,2],vec![9,3]]));
    fixed_array_with_variable_children: "fn swap(bytes[2] a,uint n)->bytes[2]{
        if(n==0){return a;}bytes b=a[0];a[0]=a[1];a[1]=b;return swap(a,n-1);}
        bytes[2] seed=['left','right'];bytes[2] out=swap(seed,3);seed[1]='changed';halt out;",0 =>
        Returned(bytes(&[bytes(b"right"),bytes(b"left")].concat()));
    dynamic_argument_survives_unwind: "fn reduce(bytes b,uint n)->bytes{
        if(n==0){return b;}bytes local=concat(b,bytes(n));bytes child=reduce(local,n-1);
        return concat(child,slice(local,len(b),32));}halt reduce('x',3);",0 =>
        Returned(bytes(&[b"x".to_vec(),word(3),word(2),word(1),word(1),word(2),word(3)].concat()));
    overwrite_after_recursive_return: &format!("{ESCAPE}bytes a='start';uint i=0;while{{if(i==4){{break;}}
        a=build(2,a);i=i+1;}}halt a;"),0 => Returned(bytes(&[b"start".to_vec(),[word(1),word(2)].concat().repeat(4)].concat()));
    array_of_multiple_live_calls: &format!("{ESCAPE}bytes[] a=[build(1,'L'),build(2,'M'),build(3,'R')];
        a[1]=concat(a[1],'!');halt a;"),0 => Returned(sequence(&[bytes(&built(b"L",1)),
            bytes(&[built(b"M",2),vec![33]].concat()),bytes(&built(b"R",3))]));
    hash_only_live_payload: &format!("{ESCAPE}bytes b=build(4,'tag');bytes saved=keccak(b);
        b=build(2,'new');halt concat(saved,keccak(b));"),0 =>
        Returned(bytes(&[Keccak256::digest(built(b"tag",4)).to_vec(),Keccak256::digest(built(b"new",2)).to_vec()].concat()));
    dynamic_address_and_status: "fn f(uint n)->(address who,bytes data,bool ok){
        if(n==0){return (caller(),'a',true);}(address a,bytes b,bool c)=f(n-1);
        return (a,concat(b,'b'),!c);} (address a,bytes b,bool c)=f(3);halt concat(bytes(a),concat(b,bytes(c)));",0 =>
        Returned(bytes(&[runtime::USER.to_vec(),b"abbb".to_vec(),vec![0]].concat()));
}

#[test]
fn early_return_selects_original_or_frame_owned_data() {
    let src="fn pick(bytes b,uint n)->bytes{bytes temp=concat('!',b);if(n==0){return b;}
        if(n==1){return temp;}return pick(temp,n-1);}
        bytes a=pick('x',callvalue());bytes b=pick('q',3);halt concat(a,b);";
    run(src,&[(0,Returned(bytes(b"x!!!q"))),(1,Returned(bytes(b"!x!!!q"))),(4,Returned(bytes(b"!!!!x!!!q")))]);
}

#[test]
fn recursive_array_decode_and_reencode_preserves_wire_snapshot() {
    let raw=encode(&[Token::Array(vec![Token::Uint(9.into())])]);
    let src=format!("fn extend(bytes b,uint n)->bytes{{if(n==0){{return b;}}
        uint[] xs=(uint256[]).decode(b);push(xs,n);return extend((uint256[]).encode(xs),n-1);}}
        bytes raw={};bytes result=extend(raw,3);halt concat(raw,result);",literal(&raw));
    let extended=encode(&[Token::Array([9u64,3,2,1].map(|n|Token::Uint(n.into())).to_vec())]);
    run(&src,&[(0,Returned(bytes(&[raw,extended].concat())))]);
}

#[test]
fn variable_length_and_alignment_boundaries() {
    for n in [0,1,19,20,21,31,32,33,63,64,65,255,256,257,1024,4096] {
        let seed=(0..n).map(|i|(i*37+17) as u8).collect::<Vec<_>>();
        let src=format!("{ESCAPE}bytes seed={};bytes x=build(callvalue(),seed);
            bytes y=build(1,'!');halt concat(x,y);",payload(&seed));
        let cases=[0,1,3].map(|depth|(depth,Returned(bytes(&[built(&seed,depth),built(b"!",1)].concat()))));
        run(&src,&cases);
    }
}
