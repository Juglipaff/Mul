#[path = "common/runtime.rs"]
mod runtime;

use ethabi::{Token, encode};
use revm::primitives::hex;
use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};
use sha3::{Digest, Keccak256};

fn num(n: u128) -> Token {
    Token::Uint(n.into())
}

fn word(n: u128) -> Vec<u8> {
    encode(&[num(n)])
}

fn bytes(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(),data.to_vec()].concat()
}

fn literal(data: &[u8]) -> String {
    format!("0x{}",hex::encode(data))
}

fn compile(source: &str) -> Vec<u8> {
    mulc::compile(source).unwrap_or_else(|e| panic!("rejected {source}: {e:#}"))
}

fn check(source: &str, input: u128, expected: Outcome) {
    assert_eq!(execute(&compile(source),input),expected,"{source} with callvalue={input}");
}

fn counter(body: &str) -> String {
    format!("fn tick()->uint{{
        (bool ok,bytes data)=call({},0,0x);
        if(!ok){{revert 'counter';}}
        return uint(data);
    }} {body}",literal(&runtime::COUNTER))
}

macro_rules! cases {
    ($($name:ident: $source:expr, $input:expr => $result:expr;)+) => {$(
        #[test]
        fn $name() {
            check($source,$input,$result);
        }
    )+};
}

mod lifetimes {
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
}

mod boundaries {
    use super::*;

    cases! {
        earlier_arguments_survive_nested_calls: "fn inc(uint n)->uint{return n+1;}
        fn pack(uint a,uint b,uint c)->uint{return a*100+b*10+c;}
        halt pack(inc(1),inc(inc(2)),inc(inc(inc(3))));", 0 => Returned(word(246));
        tuple_results_survive_next_call: "fn f(uint n)->(uint a,uint b){return (n+1,n*2);}
        (uint a,uint b)=f(3);(uint c,uint d)=f(a+b);halt a*1000000+b*10000+c*100+d;", 0 => Returned(word(4061120));
        tuple_return_evaluation_order: &counter("fn pair()->(uint a,uint b){return (tick(),tick());}
        (uint a,uint b)=pair();pair();halt a*100+b*10+tick();"), 0 => Returned(word(125));
        unused_results_keep_effects: &counter("uint x=tick();tick();tick();halt x*10+tick();"), 0 => Returned(word(14));
        void_return_restores_caller: &counter("fn visit(uint x){if(x>0){tick();return;}tick();tick();}
        uint x=tick();visit(x);visit(0);halt x*10+tick();"), 0 => Returned(word(15));
        mixed_tuple_and_discarded_results: "fn f(uint n)->(bytes x,bool b,address a){return (bytes(n),n>2,caller());}
        (bytes data,bool ok,address who)=f(4);f(0);halt uint(data)+10*uint(ok)+100*uint(who==caller());", 0 => Returned(word(114));
        dynamic_result_survives_sibling: "fn f(bytes x)->bytes{bytes y=concat(x,'!');return y;}
        halt concat(f('abc'),f(f('d')));", 0 => Returned(bytes(b"abc!d!!"));
        call_by_value: "fn change(uint[] xs)->uint{xs[0]=xs[0]+1;push(xs,xs[0]);return xs[2];}
        uint[] a=[7,9];uint n=change(a);halt a[0]*100+len(a)*10+n;", 0 => Returned(word(728));
        recursive_left_operand: "fn f(uint n)->uint{if(n==0){return 1;}uint k=uint(bytes(n+1));return k*f(n-1);}
        uint saved=callvalue()+3;halt saved+f(callvalue());", 6 => Returned(word(5049));
        recursive_sibling_results: "fn fib(uint n)->uint{if(n<2){return n;}return fib(n-1)+fib(n-2);}halt fib(callvalue());", 7 => Returned(word(13));
        mutual_frames: "fn a(uint n)->uint{if(n==0){return 1;}uint x=n*2;return b(n-1)+x;}
        fn b(uint n)->uint{if(n==0){return 2;}uint y=n*3;return a(n-1)+y;}halt a(4);", 0 => Returned(word(25));
        dynamic_recursion: "fn f(bytes b,uint n)->bytes{if(n==0){return b;}bytes old=b;
        bytes child=f(concat(b,'x'),n-1);return concat(child,old);}halt f('a',3);", 0 => Returned(bytes(b"axxxaxxaxa"));
        recursive_nonlocal_revert: "fn f(uint n)->uint{bytes saved=bytes(n);if(n==1){revert saved;}return n+f(n-1);}halt 10+f(5);", 0 => Reverted(bytes(&word(1)));
        recursive_nonlocal_halt: "fn f(uint n)->uint{if(n==1){halt bytes(n);}return n+f(n-1);}revert f(4);", 0 => Returned(bytes(&word(1)));
        branch_call_count: &counter("uint x=tick();bool b=(x==1 || tick()>1) && tick()==2;halt x*100+uint(b)*10+tick();"), 0 => Returned(word(113));
        nested_index_before_rhs: &counter("uint[][] x=[[7,8],[9,10]];x[tick()-1][tick()-1]=tick()*10+tick();
        halt x[0][1]*10+tick();"), 0 => Returned(word(345));
        indexed_push: &counter("uint[][] a=[[7],[8]];push(a[tick()-1],tick()+a[1][0]);halt a[0][1]*10+tick();"), 0 => Returned(word(103));
        tuple_decode_survives_encode: "bytes b=(uint256,bytes,bool).encode(callvalue(),'abc',true);
        (uint n,bytes data,bool flag)=(uint256,bytes,bool).decode(b);
        bytes other=(bytes,uint256).encode(data,n+1);if(!flag){revert;}halt other;", 9 =>
            Returned(bytes(&encode(&[Token::Bytes(b"abc".to_vec()),num(10)])));
        nested_abi_arrays: "uint[] xs=[2,5,7];bytes b=(uint256[],bytes).encode(xs,'tag');
        (uint[] ys,bytes tag)=(uint256[],bytes).decode(b);ys[1]=xs[0]+len(tag);push(ys,xs[2]);
        halt (bytes,uint256[],uint256).encode(tag,ys,len(xs));", 0 =>
            Returned(bytes(&encode(&[Token::Bytes(b"tag".to_vec()),Token::Array(vec![num(2),num(5),num(7),num(7)]),num(3)])));
        two_external_payloads: &format!("(bool a,bytes x)=call({},0,'abc');(bool b,bytes y)=call({},0,'xyz');
        if(!a || b){{revert;}}halt concat(x,y);",literal(&runtime::ECHO),literal(&runtime::FAIL)), 0 => Returned(bytes(b"abcxyz"));
        old_return_data_after_new_call: &format!("(bool ok,bytes old)=call({},0,bytes(callvalue()));
        call({},0,'other');if(!ok){{revert;}}halt uint(old)+callvalue();",literal(&runtime::ECHO),literal(&runtime::ECHO)), 7 => Returned(word(14));
        creation_status_and_address: &format!("(bool ok,address a)=create(callvalue(),0x60015ff3);
        call({},0,bytes(a));if(!ok){{revert;}}halt balance(a)+extcodesize(a);",literal(&runtime::ECHO)), 8 => Returned(word(9));
        hash_survives_second_hash: "bytes a=keccak('abc');bytes b=keccak('def');halt concat(a,b);", 0 =>
            Returned(bytes(&[Keccak256::digest(b"abc").to_vec(),Keccak256::digest(b"def").to_vec()].concat()));
    }

    #[test]
    fn guards_revert_even_when_results_are_discarded_or_overwritten() {
        for body in [
            "uint[] a=[1];x=a[callvalue()];",
            "bytes b='abc';x=uint(b);",
            "uint[] a=uint[]();pop(a);",
            "slice('abc',callvalue(),3);",
            "bytes b=(uint8).encode(x+255);",
            "bool ok=(bool).decode(bytes(x+1));",
            "bytes b=concat((bytes).encode('abc'),0x00);bytes d=(bytes).decode(b);",
            "x=9/(x-1);",
        ] {
            check(&format!("uint x=callvalue();{body}x=0;halt x;"),1,Reverted(vec![]));
        }
    }

    #[test]
    fn prior_valid_decode_does_not_supply_missing_or_aliased_tail_data() {
        let valid = encode(&[Token::Bytes(vec![1,2]),Token::Bytes(vec![3])]);
        let mut alias = valid.clone();
        alias[32..64].copy_from_slice(&word(64));
        let mut padding = valid.clone();
        *padding.last_mut().unwrap() = 1;
        let mut huge = valid.clone();
        huge[64..96].fill(255);
        let mut trailing = valid.clone();
        trailing.extend(word(0));
        for invalid in [alias,padding,huge,trailing,valid[..valid.len()-32].to_vec()] {
            let source = format!("(bytes a,bytes b)=(bytes,bytes).decode({});
            (bytes c,bytes d)=(bytes,bytes).decode({});
            halt concat(concat(a,c),concat(b,d));",literal(&valid),literal(&invalid));
            check(&source,0,Reverted(vec![]));
        }
    }

    #[test]
    fn recursive_serializer_resumes_at_next_sibling_with_parent_fields_intact() {
        fn node(n: u128, children: &[Vec<u8>]) -> Vec<u8> {
            let mut data = word(n);
            data.extend((children.len() as u32).to_le_bytes());
            data.extend(children.concat());
            data.push((n%2==1) as u8);
            bytes(&data)
        }
        let source = "struct Tree {uint n;Tree[] kids;bool flag;}
        Tree leaf=Tree(3,Tree[](),true);
        Tree branch=Tree(2,[leaf],false);
        Tree root=Tree(callvalue(),[branch,leaf],true);
        {bytes scratch=bytes(root.n);if(uint(scratch)!=1){revert;}}
        halt root;";
        let leaf = node(3,&[]);
        let branch = node(2,std::slice::from_ref(&leaf));
        check(source,1,Returned(node(1,&[branch,leaf])));
    }

    #[test]
    fn many_pending_function_arguments_survive_later_nested_calls() {
        for n in [2usize,8,17,32] {
            let join = |parts: Vec<String>| parts.join(",");
            let params = join((0..n).map(|i| format!("uint p{i}")).collect());
            let args = join((0..n).map(|i| format!("inc(inc(callvalue()+{i}))")).collect());
            let terms = (0..n).rev().map(|i| format!("p{i}*{}",i+1)).collect::<Vec<_>>().join("+");
            let source = format!("fn inc(uint x)->uint{{return x+1;}}
            fn weighted({params})->uint{{return {terms};}}halt weighted({args});");
            let expected = (0..n as u128).map(|i| (i+7)*(i+1)).sum();
            check(&source,5,Returned(word(expected)));
        }
    }

    #[test]
    fn live_subexpressions_keep_order_inside_abi_arguments() {
        let source = counter("halt (uint256,bytes,uint256,bool).encode(
        tick()*10+tick(),concat(bytes(tick()),bytes(tick())),tick()+tick(),tick()==7);");
        let payload = Token::Bytes([word(3),word(4)].concat());
        check(&source,0,Returned(bytes(&encode(&[num(12),payload,num(11),Token::Bool(true)]))));
    }
}

mod properties {
    use super::*;
    use proptest::prelude::*;

    fn blob() -> impl Strategy<Value=Vec<u8>> {
        prop_oneof![
            prop::collection::vec(any::<u8>(),0..80),
            prop::sample::select(vec![0usize,1,19,20,31,32,33,63,64,65])
                .prop_flat_map(|n| prop::collection::vec(any::<u8>(),n))
        ]
    }

    fn abi_list(xs: &[u128]) -> Token {
        Token::Array(xs.iter().copied().map(num).collect())
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 40, failure_persistence: None, ..Default::default() })]

        #[test]
        fn generated_live_intervals_match_snapshot_model(
            seed in 0u128..1000, edits in prop::collection::vec((0usize..5,0usize..5,0u8..4,1u128..50),1..23)
        ) {
            let mut state = [0u128;5];
            let mut source = String::new();
            for (i,x) in state.iter_mut().enumerate() {
                *x = seed+i as u128;
                source.push_str(&format!("uint v{i}=callvalue()+{i};"));
            }
            for (dst,src,op,k) in edits {
                let (a,b) = (state[dst],state[src]);
                let (rhs,result) = match op {
                    0 => ("a+b+k",a+b+k),
                    1 => ("a^(b+k)",a^(b+k)),
                    2 => ("(a+k)%k+b", (a+k)%k+b),
                    _ => ("b+k",b+k),
                };
                source.push_str(&format!("{{uint a=v{dst};uint b=uint(bytes(v{src}));uint k={k};v{dst}={rhs};}}"));
                state[dst] = result;
            }
            source.push_str("halt (uint256,uint256,uint256,uint256,uint256).encode(v0,v1,v2,v3,v4);");
            check(&source,seed,Returned(bytes(&encode(&state.map(num)))));
        }

        #[test]
        fn branch_pressure_does_not_change_live_through_values(
            seed in 0u128..100, flags in prop::collection::vec(any::<bool>(),1..13)
        ) {
            let mut source = String::from("uint x=callvalue();uint y=x+1;uint z=x+2;");
            let (mut x,mut y,z) = (seed,seed+1,seed+2);
            for flag in flags {
                let key = if flag {seed} else {seed+1};
                source.push_str(&format!("if(callvalue()=={key}){{uint a=uint(bytes(y+z));x=x+a;}}
                else{{uint[] a=[x,y];y=a[0]+a[1];}}"));
                if flag { x += y+z; } else { y += x; }
            }
            source.push_str("halt (uint256,uint256,uint256).encode(x,y,z);");
            check(&source,seed,Returned(bytes(&encode(&[num(x),num(y),num(z)]))));
        }

        #[test]
        fn loop_carried_state_matches_host(n in 0u128..24, skip in 2u128..7, stop in 1u128..25) {
            let source = format!("uint i=0;uint a=1;uint b=2;while{{if(i==callvalue()){{break;}}
            i=i+1;if(i=={stop}){{break;}}if(i%{skip}==0){{continue;}}
            uint old=uint(bytes(a));a=b+i;b=old+b;}}halt (uint256,uint256,uint256).encode(a,b,i);");
            let (mut a,mut b) = (1,2);
            for i in 1..=n.min(stop-1) {
                if i%skip!=0 { (a,b) = (b+i,a+b); }
            }
            check(&source,n,Returned(bytes(&encode(&[num(a),num(b),num(n.min(stop))]))));
        }

        #[test]
        fn generated_array_updates_keep_original_snapshot(
            edits in prop::collection::vec((0usize..4,0usize..4,1u128..64),1..12)
        ) {
            let original = [5u128,11,17,23];
            let mut current = original;
            let mut source = String::from("uint[] a=[5,11,17,23];uint[] b=a;");
            for (i,j,k) in edits {
                source.push_str(&format!("b[uint(bytes(uint({i})))]=b[{j}]+a[{i}]+{k};"));
                current[i] = current[j]+original[i]+k;
            }
            source.push_str("halt (uint256[],uint256[]).encode(a,b);");
            check(&source,0,Returned(bytes(&encode(&[abi_list(&original),abi_list(&current)]))));
        }

        #[test]
        fn varying_payloads_survive_nested_calls(a in blob(), b in blob(), c in blob()) {
            let source = format!("fn join(bytes x,bytes y)->bytes{{return concat(x,y);}}
            bytes a={};bytes b={};bytes c={};halt join(join(a,b),join(c,a));",literal(&a),literal(&b),literal(&c));
            check(&source,0,Returned(bytes(&[a.clone(),b,c,a].concat())));
        }

        #[test]
        fn decode_keeps_dynamic_tails_live_across_another_decode(a in blob(), b in blob(), n in any::<u64>()) {
            let input = encode(&[Token::Bytes(a.clone()),num(n.into()),Token::Bytes(b.clone())]);
            let source = format!("(bytes a,uint x,bytes b)=(bytes,uint256,bytes).decode({});
            (uint y,bytes c)=(uint256,bytes).decode((uint256,bytes).encode(x+1,b));
            halt (bytes,uint256,bytes,uint256,bytes).encode(c,x,a,y,b);",literal(&input));
            let expected = encode(&[Token::Bytes(b.clone()),num(n.into()),Token::Bytes(a),num(n as u128+1),Token::Bytes(b)]);
            check(&source,0,Returned(bytes(&expected)));
        }

        #[test]
        fn call_order_and_discarded_results_match_counter(pattern in prop::collection::vec(any::<bool>(),1..13)) {
            let mut body = String::from("uint sum=0;");
            let mut expected = 0;
            for (i,keep) in pattern.iter().enumerate() {
                if *keep {
                    body.push_str("{uint t=tick();sum=sum*17+t;}");
                    expected = expected*17+i as u128+1;
                } else {
                    body.push_str("tick();");
                }
            }
            body.push_str("halt sum*17+tick();");
            check(&counter(&body),0,Returned(word(expected*17+pattern.len() as u128+1)));
        }

        #[test]
        fn recursion_preserves_each_callers_snapshot(depth in 0u128..12, seed in 1u128..100) {
            let source = format!("fn f(uint n,uint x)->uint{{if(n==0){{return x;}}
            uint saved=uint(bytes(x+n));uint child=f(n-1,x+2);return child*3+saved;}}
            halt f(callvalue(),{seed});");
            let mut expected = seed+2*depth;
            for level in (0..depth).rev() {
                expected = expected*3+seed+level+depth;
            }
            check(&source,depth,Returned(word(expected)));
        }

        #[test]
        fn temporary_width_changes_preserve_all_output_bits(n in any::<u128>(), flip in any::<bool>()) {
            let source = format!("uint x=~callvalue();address who=caller();bool flag={flip};
            {{bytes tmp=bytes(x);if(uint(tmp)!=x){{revert;}}}}
            {{bytes tmp=bytes(flag);flag=bool(tmp);}}
            {{bytes tmp=bytes(who);who=address(tmp);}}
            halt (uint256,address,bool).encode(x,who,flag);");
            let expected = encode(&[Token::Uint(!ethabi::Uint::from(n)),Token::Address(runtime::USER.into()),Token::Bool(flip)]);
            check(&source,n,Returned(bytes(&expected)));
        }

        #[test]
        fn prior_work_cannot_hide_traps(n in 1usize..10, bad in 3u128..50) {
            let body = "{uint tmp=uint(bytes(x));x=tmp+1;}".repeat(n);
            let source = format!("uint x=1;uint[] xs=[2,3,4];{body}x=xs[callvalue()];halt x;");
            check(&source,bad,Reverted(vec![]));
        }
    }
}

mod performance {
    use super::*;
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
        baseline: BTreeMap<String,Cost>,
    }

    fn fixture() -> &'static Fixture {
        static FIXTURE: OnceLock<Fixture> = OnceLock::new();
        FIXTURE.get_or_init(|| {
            let (env, imports) = Env::fixture();
            let cases = workloads::all(&env).into_iter().map(|c| (c.name.clone(),c)).collect();
            let baseline = include_str!("fixtures/benchmark_baseline.txt").lines().skip(1).map(|line| {
                let mut fields = line.split_ascii_whitespace();
                let name = fields.next().unwrap().to_owned();
                let cost = Cost(std::array::from_fn(|_| fields.next().unwrap().parse().unwrap()));
                assert!(fields.next().is_none());
                (name,cost)
            }).collect();
            Fixture {env,imports,cases,baseline}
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

        fn bound(self, name: &str, limits: [u64;6]) {
            let failures: Vec<_> = self.0.into_iter().zip(limits).enumerate().filter_map(|(i,(actual,max))| {
                (actual>max).then(|| format!("{} {actual} exceeds {max}",FIELDS[i]))
            }).collect();
            assert!(failures.is_empty(),"{name}: {}",failures.join(", "));
        }

        fn peak(self) -> u64 {
            self.0[5]
        }
    }

    fn measure(source: &str, value: u128, expected: u128) -> Cost {
        let case = Case {
            name: source.to_string(),source: source.to_string(),value,expected:word(expected),
            native:vec![],hand:vec![],revert:false,calls:0,
        };
        let code = compile(source);
        Cost::read(&fixture().env.measure(&case,"Mul",Some(&code)).0)
    }

    fn profile(name: &str) -> (Cost,Cost,Cost) {
        use mulc::{lexer::lex,parser::parse,sema::analyze,codegen::generate_typed};
        let f = fixture();
        let case = &f.cases[name];
        let ast = parse(&lex(&case.source).unwrap(),case.source.len()).unwrap();
        let typed = analyze(&ast,"main.mul",&f.imports).unwrap_or_else(|e| panic!("{name}: {e}"));
        let code = generate_typed(&typed).unwrap();
        let (actual,effects) = f.env.measure(case,"Mul",Some(&code));
        let (hand,reference) = f.env.measure(case,"handwritten",Some(&case.hand));
        let (_,native) = f.env.measure(case,"Solidity",None);
        assert_eq!(effects,reference,"{name} handwritten effects");
        assert_eq!(effects,native,"{name} Solidity effects");
        (Cost::read(&actual),f.baseline[name],Cost::read(&hand))
    }

    macro_rules! reductions {
        ($($test:ident: $case:literal;)+) => {$(
            #[test]
            fn $test() {
                let (current,baseline,_) = profile($case);
                let [tx,gas,size,calldata,steps,peak] = baseline.0;
                current.bound($case,[tx,gas*101/100,size*96/100,calldata*98/100,steps*101/100,peak*85/100]);
            }
        )+};
    }

    reductions! {
        hash_and_wrap: "hashBlob/32";
        slice_and_return: "middle/32";
        abi_tuple: "pair/32";
        array_mutation: "array_update/1";
        append_and_hash: "append_words/1";
        dynamic_array_encoding: "grow/1";
        token_read: "reads/1";
        token_transfer: "transfer";
        rollback: "rollback";
        read_then_transfer: "half";
        batch_submission: "batch/1";
        dynamic_swap: "swap_v2";
        tuple_swap: "swap_v3";
    }

    #[test]
    fn direct_stack_expressions_remain_close_to_handwritten_v1() {
        for name in ["identity","affine","affine_folded"] {
            let (current,_,hand) = profile(name);
            let slack = [800,700,16,192,240,64];
            current.bound(name,std::array::from_fn(|i| hand.0[i]+slack[i]));
        }
    }

    fn growth(name: &str, small: Cost, large: Cost, allowed: u64) {
        assert!(large.peak()<=small.peak()+allowed,
            "{name}: peak frame bytes {} -> {}, allowed growth {allowed}",small.peak(),large.peak());
    }

    fn scoped(n: usize, value: u128) -> Cost {
        let body = "{uint tmp=callvalue();sum=sum+tmp;}".repeat(n);
        measure(&format!("uint sum=0;{body}halt sum;"),value,value*n as u128)
    }

    #[test]
    fn expired_scalars_do_not_accumulate_in_memory() {
        growth("sibling scopes",scoped(2,7),scoped(64,7),128);
    }

    #[test]
    fn scalar_scope_growth_pays_for_work_without_per_scope_storage() {
        let small = scoped(2,7);
        let large = scoped(66,7);
        let per_scope = [21_000,20_000,120,900,6_200];
        let mut limits = small.0;
        for (i,n) in per_scope.into_iter().enumerate() {
            limits[i] += n*64;
        }
        limits[5] = u64::MAX;
        large.bound("64 additional scalar scopes",limits);
    }

    fn repeated(body: &str, n: usize, input: u128, expected: u128) -> Cost {
        let source = format!("uint x=callvalue();{}halt x;",body.repeat(n));
        measure(&source,input,expected)
    }

    #[test]
    fn payload_growth_does_not_include_expired_conversion_temporaries() {
        let body = "x=uint(bytes(x+1));";
        growth("word conversions",repeated(body,2,9,11),repeated(body,18,9,27),16*64+256);
    }

    #[test]
    fn repeated_index_reads_need_no_additional_heap() {
        let sample = |n:usize| {
            let body = "x=x+a[callvalue()];".repeat(n);
            measure(&format!("uint[] a=[3,7,11];uint x=0;{body}halt x;"),1,n as u128*7)
        };
        growth("indexed reads",sample(2),sample(32),192);
    }

    #[test]
    fn call_arguments_and_discarded_results_expire_at_statement_end() {
        let sample = |n:usize| {
            let body = "pair(x,x+1);".repeat(n);
            measure(&format!("fn pair(uint a,uint b)->(uint p,uint q){{return (b,a);}}
            uint x=callvalue();{body}halt x;"),7,7)
        };
        growth("discarded tuples",sample(2),sample(24),192);
    }

    #[test]
    fn tuple_bindings_expire_together_at_scope_exit() {
        let sample = |n:usize| {
            let body = "{(uint a,uint b)=pair(callvalue());x=x+a+b;}".repeat(n);
            measure(&format!("fn pair(uint n)->(uint p,uint q){{return (n,n+1);}}
            uint x=0;{body}halt x;"),2,n as u128*5)
        };
        growth("tuple bindings",sample(2),sample(20),192);
    }

    fn skipped(body: &str, n: usize) -> Cost {
        let source = format!("uint x=callvalue();if(x==0){{{}}}halt x;",body.repeat(n));
        measure(&source,3,3)
    }

    fn cold_path(body: &str, n: usize) {
        let small = skipped(body,1);
        let large = skipped(body,n);
        let [_,gas,_,_,steps,peak] = small.0;
        large.bound("untaken branch",[u64::MAX,gas+500,u64::MAX,u64::MAX,steps+120,peak+192]);
    }

    macro_rules! skipped_work {
        ($($test:ident: $body:literal;)+) => {$(
            #[test]
            fn $test() {
                cold_path($body,12);
            }
        )+};
    }

    skipped_work! {
        untaken_arithmetic: "{uint a=x+1;uint b=a*3;x=b+1;}";
        untaken_blob_operations: "{bytes b=concat('prefix',bytes(x));x=len(slice(b,1,3));}";
        untaken_array_updates: "{uint[] a=[1,2,3];a[1]=x;push(a,x);pop(a);x=a[1];}";
        untaken_abi_conversion: "{bytes b=(uint256,bytes).encode(x,'abc');(uint n,bytes data)=(uint256,bytes).decode(b);x=n+len(data);}";
        untaken_external_calls: "{(bool ok,bytes b)=call(caller(),0,bytes(x));x=uint(ok)+len(b);}";
    }

    #[test]
    fn recursive_frames_do_not_retain_expired_index_temporaries() {
        let sample = |n:usize| {
            let body = "sum=sum+a[0];".repeat(n);
            let source = format!("fn f(uint n)->uint{{if(n==0){{return 0;}}
            uint[] a=[n];uint sum=0;{body}return sum+f(n-1);}}halt f(callvalue());");
            measure(&source,8,n as u128*36)
        };
        growth("recursive saves",sample(1),sample(9),1024);
    }

    #[test]
    fn fixed_loop_body_has_constant_non_heap_footprint() {
        let source = "uint[] a=[3,4];uint i=0;uint x=0;while{if(i==callvalue()){break;}
        uint y=a[i%2];i=i+1;if(y==3){continue;}x=x+y;}halt x;";
        growth("loop iterations",measure(source,2,4),measure(source,64,128),64);
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 16, max_shrink_iters: 12, failure_persistence: None, ..Default::default() })]

        #[test]
        fn generated_disjoint_scopes_have_bounded_peak(
            n in 10usize..48, value in 0u128..1000
        ) {
            growth("generated scopes",scoped(1,value),scoped(n,value),128);
        }

        #[test]
        fn generated_cold_branches_scale_with_maximum_live_work(
            kinds in prop::collection::vec(0u8..4,3..10), copies in 3usize..7
        ) {
            let mut group = String::new();
            for kind in kinds {
                group.push_str(match kind {
                    0 => "{uint t=x+1;x=t*2;}",
                    1 => "{bytes b=bytes(x);x=uint(b);}",
                    2 => "{uint[] a=[x,1];x=a[0];}",
                    _ => "{bytes b=(uint256).encode(x);x=(uint256).decode(b);}",
                });
            }
            cold_path(&group,copies);
        }

        #[test]
        fn generated_wide_live_sets_pay_only_for_live_words(
            width in 2usize..25, rounds in 8usize..25
        ) {
            let sample = |n:usize| {
                let mut source = String::from("uint total=0;");
                for i in 0..width {
                    source.push_str(&format!("uint v{i}=callvalue()+{i};"));
                }
                source.push_str(&"{uint t=callvalue();total=total+t;}".repeat(n));
                for i in 0..width {
                    source.push_str(&format!("total=total+v{i};"));
                }
                source.push_str("halt total;");
                let w = width as u128;
                measure(&source,5,5*(w+n as u128)+w*(w-1)/2)
            };
            growth("live set",sample(1),sample(rounds),128);
        }
    }

    mod budget_checks {
        include!("common/budgets.rs");

        fn violations(input: &Value, caps: [u64;6]) -> String {
            let cost = super::Cost::read(input);
            match std::panic::catch_unwind(|| cost.bound("sample",caps)) {
                Ok(()) => String::new(),
                Err(err) => {
                    let message = err.downcast_ref::<String>().expect("budget diagnostic");
                    assert!(message.contains("sample"));
                    message.clone()
                }
            }
        }
    }
}

