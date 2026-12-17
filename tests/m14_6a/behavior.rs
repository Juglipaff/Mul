use super::*;
use sha3::{Digest, Keccak256};

macro_rules! cases {
    ($($name:ident: $src:literal, $value:expr => $result:expr;)+) => {$(
        #[test]
        fn $name() {
            run($src, $value, $result);
        }
    )+};
}

cases! {
    old_and_new_bindings_live_across_scopes: "bytes x=bytes(callvalue());bytes saved=x;
        {bytes t=concat(x,'a');x=slice(t,1,32);}
        {bytes t=concat(x,'b');x=slice(t,1,32);}
        halt concat(saved,x);", 17 => Returned(bytes(&[word(17),word(17)[2..].to_vec(),b"ab".to_vec()].concat()));
    retained_interior_slice: "bytes a='left';bytes mid=0x;bytes z='right';
        {bytes tmp=concat(a,z);mid=slice(tmp,2,4);}
        z=concat(z,'!');halt concat(a,concat(mid,z));", 0 => Returned(bytes(b"leftftriright!"));
    overlapping_lifetimes: "bytes b='abcdef';bytes x=slice(b,1,4);bytes y=slice(b,2,4);
        b=concat(y,x);halt concat(x,concat(b,y));", 0 => Returned(bytes(b"bcdecdefbcdecdef"));
    nested_array_snapshot: "bytes[][] a=[['a'],['b']];bytes[][] saved=a;
        {bytes t=concat(a[0][0],a[1][0]);push(a[0],t);a[1][0]=concat(t,'!');}
        halt concat(saved[0],concat(a[0],a[1]));", 0 =>
        Returned(blobs(&[b"a".to_vec(),b"a".to_vec(),b"ab".to_vec(),b"ab!".to_vec()]));
    struct_escape: "struct Row {bytes key;bytes[] data;}Row r=Row('k',['a']);Row before=r;
        {bytes x=concat(r.key,r.data[0]);r=Row(x,[r.key,x]);}
        r.data[0]='b';halt concat(before.data,concat(r.data,[r.key]));", 0 =>
        Returned(blobs(&[b"a".to_vec(),b"b".to_vec(),b"ka".to_vec(),b"ka".to_vec()]));
    array_of_views_keeps_all_generations: "bytes[] a=bytes[]();uint i=0;
        while{if(i==callvalue()){break;}bytes b=concat('!',bytes(i));push(a,slice(b,1,32));i=i+1;}
        halt a;", 6 => Returned(blobs(&(0..6).map(word).collect::<Vec<_>>()));
    tuple_alias_detaches: "fn pair(bytes[] v)->(bytes[] p,bytes[] q){push(v,'z');return (v,v);}
        bytes[] xs=['x'];(bytes[] a,bytes[] b)=pair(xs);a[0]='a';b[1]='b';halt concat(xs,concat(a,b));", 0 =>
        Returned(blobs(&[b"x".to_vec(),b"a".to_vec(),b"z".to_vec(),b"x".to_vec(),b"b".to_vec()]));
    return_escapes_branch: "fn pick(bytes b,uint n)->bytes{
        if(n==0){bytes x=concat(b,'a');return slice(x,1,2);}return concat(b,'b');}
        bytes x=pick('xy',0);bytes y=pick('xy',1);halt concat(x,y);", 0 => Returned(bytes(b"yaxyb"));
    recursive_live_parent: "fn f(uint n)->bytes{if(n==0){return 'z';}
        bytes saved=bytes(n);bytes child=f(n-1);return concat(child,saved);}
        halt f(3);", 0 => Returned(bytes(&[vec![122],word(1),word(2),word(3)].concat()));
    carry_across_continue_and_break: "bytes out='x';uint i=0;while{
        bytes t=concat(out,bytes(i));i=i+1;if(i==4){out=t;break;}
        if(i%2==1){out=t;continue;}out=slice(t,0,1);}halt out;", 0 =>
        Returned(bytes(&[vec![120],word(2),word(3)].concat()));
    inner_break_preserves_outer_temporary: "uint i=0;bytes x=0x;while{if(i==3){break;}
        bytes a=bytes(i);uint j=0;while{bytes t=concat(a,bytes(j));if(j==2){x=t;break;}j=j+1;}
        x=concat(x,a);i=i+1;}halt x;", 0 => Returned(bytes(&[word(2),word(2),word(2)].concat()));
    old_and_new_hash_inputs: "bytes first=keccak('a');bytes next=keccak(concat(first,'b'));
        halt concat(next,first);", 0 => {
            let a=Keccak256::digest(b"a").to_vec();
            let b=Keccak256::digest([a.clone(),vec![98]].concat()).to_vec();
            Returned(bytes(&[b,a].concat()))
        };
    caller_keeps_first_argument: "fn join(bytes a,bytes b)->bytes{return concat(a,b);}
        halt join(concat('L',bytes(callvalue())),concat(bytes(callvalue()+1),'R'));", 7 =>
        Returned(bytes(&[vec![76],word(7),word(8),vec![82]].concat()));
    retained_reply_across_success_and_failure: "(bool ok,bytes first)=call($echo,0,'saved');
        (bool failed,bytes reason)=call($fail,0,concat(first,'!'));
        (bool finalOk,bytes last)=call($echo,0,'new');if(!ok||failed||!finalOk){revert;}
        halt concat(first,concat(reason,last));", 0 => Returned(bytes(b"savedsaved!new"));
    counter_call_order: "bytes saved=0x;uint i=0;uint total=0;
        while{if(i==5){break;}(bool ok,bytes data)=call($counter,0,bytes(i));if(!ok){revert;}
        if(i==1){saved=data;}total=total*10+uint(data);i=i+1;}halt total*10+uint(saved);", 0 =>
        Returned(word(123452));
    short_circuit_skips_effect: "fn tick()->bytes{(bool ok,bytes x)=call($counter,0,0x);return x;}
        bytes a=tick();if(uint(a)==1||uint(tick())==2){halt concat(a,tick());}revert;", 0 =>
        Returned(bytes(&[word(1),word(2)].concat()));
    empty_after_dirty_storage: "bytes b='start';uint i=0;while{if(i==4){break;}
        bytes tmp=concat(b,bytes(i));b=slice(tmp,len(tmp),0);i=i+1;}halt b;", 0 => Returned(bytes(&[]));
    revert_escapes_nested_scope: "bytes why='bad';{bytes b=concat(why,bytes(callvalue()));
        {bytes x=concat(b,'!');revert x;}}", 9 => Reverted(bytes(&[b"bad".to_vec(),word(9),vec![33]].concat()));
    late_width_failure: "uint i=0;uint sum=0;while{if(i==5){break;}
        bytes b=slice(bytes(i),0,32-i/4);sum=sum+uint(b);i=i+1;}halt sum;", 0 => Reverted(vec![]);
    late_bounds_failure: "uint i=0;uint total=0;while{if(i==5){break;}
        bytes b=concat('abc',bytes(i));total=total+len(slice(b,i,32));i=i+1;}halt total;", 0 => Reverted(vec![]);
    late_division_failure: "uint i=0;uint total=0;while{if(i==5){break;}
        bytes b=bytes(4-i);total=total+100/uint(b);i=i+1;}halt total;", 0 => Reverted(vec![]);
}

#[test]
fn imported_function_result_outlives_local_storage() {
    let src = "import m from 'part.mul';bytes a=m.take('ab');bytes b=m.take('cd');halt concat(a,b);";
    let lib = "export fn take(bytes b)->bytes{bytes tmp=concat('!',b);return slice(tmp,1,len(b));}";
    let ir = checked(src, &[("part.mul",lib)]);
    let code = mulc::codegen::generate_typed(&ir).unwrap();
    assert_eq!(execute(&code,0), Returned(bytes(b"abcd")));
}

#[test]
fn canonical_padding_stays_zero_after_dirty_payload() {
    for n in [0,1,19,20,31,32,33,63,64,65,255,256,257,1024] {
        let data = pattern(n);
        let src = format!("bytes x={};bytes out=0x;uint i=0;
            while{{if(i==2){{break;}}bytes tmp={};if(i==1){{tmp=x;}}
            out=(bytes,uint256).encode(tmp,i);i=i+1;}}halt out;",blob(&data),blob(&[255;1057]));
        let wire = ethabi::encode(&[ethabi::Token::Bytes(data),ethabi::Token::Uint(1u64.into())]);
        run(&src,0,Returned(bytes(&wire)));
    }
}

#[test]
fn malformed_tail_after_valid_decode_still_reverts() {
    let good = ethabi::encode(&[ethabi::Token::Bytes(vec![7])]);
    for at in [0,31,63,65,95] {
        let mut bad = good.clone();
        bad[at] = 255;
        let src = format!("bytes raw={};uint i=0;uint sum=0;while{{if(i==2){{break;}}
            bytes data=(bytes).decode(raw);sum=sum+len(data);raw={};i=i+1;}}halt sum;",
            blob(&good),blob(&bad));
        run(&src,0,Reverted(vec![]));
    }
}
