use super::*;

cases! {
    local_copy_is_independent: "uint a=callvalue();uint b=a;a=a+3;b=b*5;halt a*100+b;", 7 => Returned(word(1035));
    initializer_survives_later_work: "uint a=uint(bytes(callvalue()+1));uint b=uint(bytes(a*3));uint c=uint(bytes(b-1));halt a*10000+b*100+c;", 3 => Returned(word(41211));
    nested_block_writes_outer: "uint x=callvalue();uint y=x;{uint a=x+1;{uint b=a*2;x=b+y;}y=a;}halt x*100+y;", 3 => Returned(word(1104));
    repeated_name_in_siblings: "uint s=0;{uint x=callvalue();s=x;}{bytes x=bytes(s+1);s=s*10+uint(x);}halt s;", 4 => Returned(word(45));
    narrow_values_after_full_word: "uint x=~callvalue();bool b=false;address a=caller();{uint y=x+2;b=y==0;}halt uint(b)+uint(a==caller())*10+uint(x==~callvalue())*100;", 1 => Returned(word(111));
    signed_data_stays_negative: "sint x= -sint(callvalue());{bytes b=bytes(x);if(sint(b)!=x){revert;}}uint y=uint(bytes(callvalue()+1));halt x+sint(y);", 9 => Returned(word(1));
    saved_blob_after_reassignment: "bytes a=concat('x',bytes(callvalue()));bytes b=a;a=concat(a,'!');halt concat(b,a);", 9 =>
        Returned(bytes(&[b"x".to_vec(),word(9),b"x".to_vec(),word(9),vec![33]].concat()));
    escaping_inner_dynamic_value: "bytes out=0x;{bytes x=concat('a',bytes(callvalue()));out=slice(x,1,32);}{bytes y=concat('b',out);if(len(y)!=33){revert;}}halt out;", 5 => Returned(bytes(&word(5)));
    pending_read_during_self_update: "uint[] xs=[2,5,9];xs[callvalue()]=xs[0]+xs[1]*xs[2];halt xs[1]*100+xs[2];", 1 => Returned(word(4709));
    nested_copy_on_write: "uint[][] x=[[2,3],[7,11]];uint[][] y=x;y[1][0]=x[0][1]*y[1][1];push(y[0],y[1][0]);halt x[1][0]*1000+len(x[0])*100+y[0][2];", 0 => Returned(word(7233));
    alias_after_pop: "uint[] x=[5,9,13];uint[] y=x;pop(x);push(x,y[1]+y[2]);halt x[2]*100+y[2];", 0 => Returned(word(2213));
    struct_path_and_old_snapshot: "struct S {bytes data;uint n;}S[] xs=[S('a',3),S('b',7)];S old=xs[1];xs[1].data=concat(xs[0].data,old.data);xs[1].n=len(xs[1].data);halt old.n*100+xs[1].n;", 1 => Returned(word(702));
    both_digest_inputs_live: "bytes a=concat('a',bytes(callvalue()));bytes b=concat('b',bytes(callvalue()));halt (a!=b)&&(a==concat('a',bytes(callvalue())));", 23 => Returned(vec![1]);
    computed_revert_keeps_blob: "bytes saved=concat('failure',bytes(callvalue()));{uint n=uint(bytes(callvalue()+5));if(n>4){revert saved;}}halt;", 2 => Reverted(bytes(&[b"failure".to_vec(),word(2)].concat()));
    first_trap_wins: "fn fail()->uint{revert 'late';}uint[] a=[1];halt a[callvalue()]+fail();", 1 => Reverted(vec![]);
    first_revert_wins: "fn fail()->uint{revert 'early';}uint[] a=[1];halt fail()+a[callvalue()];", 1 => Reverted(bytes(b"early"));
    nested_loop_exits: "uint i=0;uint s=0;while{if(i==3){break;}i=i+1;uint j=0;while{j=j+1;if(j==2){continue;}if(j>3){break;}uint t=uint(bytes(i*10+j));s=s+t;}}halt s;", 0 => Returned(word(132));
    carried_pointer_and_scalar: "bytes b=0x;uint i=0;while{if(i==callvalue()){break;}i=i+1;if(i%2==0){continue;}bytes tmp=concat(b,bytes(i));b=tmp;}halt b;", 5 =>
        Returned(bytes(&[word(1),word(3),word(5)].concat()));
    condition_recomputed_after_backedge: "uint[] a=[4,3,2,1];uint i=0;while{if(a[i]==callvalue()){break;}uint x=a[i];a[i]=x*2;i=i+1;}halt a[0]*100+a[1]*10+a[i];", 2 => Returned(word(862));
}

#[test]
fn asymmetric_joins_preserve_updates_and_untouched_values() {
    let source = "uint x=callvalue();uint y=x+10;bytes b='a';
        if(x==0){uint p=uint(bytes(y));x=p+1;}
        else if(x==1){bytes q=concat(b,'bc');b=q;y=y+len(b);}
        else{uint[] a=[x,y];x=a[1];y=a[0];}
        uint z=uint(bytes(x+y));halt z*1000+x*100+y*10+len(b);";
    let code = compile(source);
    for (input,x,y,len) in [(0,11,10,1),(1,1,14,3),(5,15,5,1)] {
        assert_eq!(execute(&code,input),Returned(word((x+y)*1000+x*100+y*10+len)));
    }
}

#[test]
fn wide_live_set_after_many_expired_scopes() {
    for width in [1usize,8,33,80] {
        let mut source = String::new();
        for i in 0..width {
            source.push_str(&format!("uint v{i}=callvalue()+{i};"));
        }
        source.push_str("uint sum=0;");
        source.push_str(&"{uint scratch=uint(bytes(callvalue()));sum=sum+scratch;}".repeat(16));
        for i in (0..width).rev() {
            source.push_str(&format!("sum=sum+v{i}*{};",i+1));
        }
        source.push_str("halt sum;");
        let expected = 16*7+(0..width as u128).map(|i| (7+i)*(i+1)).sum::<u128>();
        check(&source,7,Returned(word(expected)));
    }
}
