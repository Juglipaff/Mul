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

fn payload(data: &[u8]) -> String {
    if data.len()==20 {format!("slice({}00,0,20)",literal(data))} else {literal(data)}
}

fn triangle(n: u128) -> u128 {n*(n+1)/2}

fn matrix(rows: &[Vec<u128>]) -> Vec<u8> {
    sequence(&rows.iter().map(|row|words(row)).collect::<Vec<_>>())
}

const SUM: &str="fn sum(uint n)->uint{if(n==0){return 0;}return n+sum(n-1);}";
const TAIL: &str="fn fold(uint n,uint acc)->uint{if(n==0){return acc;}return fold(n-1,acc+n);}";
const MUTUAL: &str="fn even(uint n)->bool{if(n==0){return true;}return odd(n-1);}
    fn odd(uint n)->bool{if(n==0){return false;}return even(n-1);}";
const TREE: &str="fn tree(uint n)->uint{if(n==0){return 1;}
    uint left=tree(n-1);uint right=tree(n-1);return left+right+1;}";
const NESTED: &str="fn leaf(uint x)->uint{if(x%2==0){return x+1;}x=x+2;return x;}
    fn middle(uint x)->uint{uint saved=x+3;uint child=leaf(x);return saved+child;}
    fn outer(uint x)->uint{uint saved=x+5;uint child=middle(x);return saved+child;}";
const ESCAPE: &str="fn build(uint n,bytes seed)->bytes{
    if(n==0){return seed;}bytes child=build(n-1,seed);return concat(child,bytes(n));}";

fn built(seed: &[u8], n: u128) -> Vec<u8> {
    let mut data=seed.to_vec();
    data.extend((1..=n).flat_map(word));
    data
}

mod frames {
    use super::*;

    cases! {
        live_operands_on_both_sides: &format!("{SUM}uint x=callvalue();
        halt (x+3)*sum(x)+sum(x+1)*(x+1);"),4 => Returned(word(7*10+15*5));
        child_used_as_next_argument: &format!("{SUM}halt sum(sum(callvalue()))+sum(2);"),3 => Returned(word(24));
        noncommutative_unwind: "fn walk(uint n)->uint{if(n==0){return 7;}
        uint left=n*100;uint child=walk(n-1);return left-child;}halt walk(callvalue());",4 => Returned(word(207));
        nested_locals_and_pending_values: &format!("{NESTED}fn combine(uint n)->uint{{
        uint a=outer(n);uint b=outer(n+1);return 100*a+b+n;}}halt combine(4);"),0 =>
            Returned(word(21*100+25+4));
        deep_tail_rotation: "fn rotate(uint n,uint x,uint y,uint z)->uint{
        if(n==0){return x*100+y*10+z;}return rotate(n-1,y,z,x);}halt rotate(callvalue(),1,2,3);",31 =>
            Returned(word(231));
        same_actual_in_multiple_slots: "fn swap(uint n,uint a,uint b)->uint{
        if(n==0){return 100*a+b;}a=a+1;return swap(n-1,b,a);}halt swap(3,callvalue(),callvalue());",7 =>
            Returned(word(809));
        tail_and_non_tail_together: &format!("{TAIL}fn walk(uint n)->uint{{
        if(n==0){{return 0;}}uint x=fold(n,0);return x+walk(n-1);}}halt walk(callvalue());"),5 =>
            Returned(word(35));
        mutual_unwind_preserves_locals: "fn a(uint n)->uint{if(n==0){return 1;}uint x=10*n;return x+b(n-1);}
        fn b(uint n)->uint{if(n==0){return 2;}uint y=n;return y+a(n-1);}halt a(4);",0 => Returned(word(65));
        mutual_different_arities: "fn a(uint n,uint x)->uint{if(n==0){return x;}return b(n-1,x,2);}
        fn b(uint n,uint x,uint k)->uint{if(n==0){return x+k;}return a(n-1,x*k);}
        halt a(callvalue(),5);",5 => Returned(word(22));
        changing_return_widths: "fn choose(uint n)->address{if(n==0){return caller();}if(flag(n-1)){return self();}return caller();}
        fn flag(uint n)->bool{if(n==0){return true;}return choose(n-1)==caller();}
        address a=choose(1);bool b=flag(2);halt concat(bytes(a),bytes(b));",0 =>
            Returned(bytes(&[runtime::VM.to_vec(),vec![0]].concat()));
        wrapping_full_word: "fn f(uint n,uint x)->uint{if(n==0){return x;}return f(n-1,x+1);}
        halt f(3,~callvalue());",0 => Returned(word(2));
        signed_unwind: "fn f(uint n,sint x)->sint{if(n==0){return x;}return f(n-1,x-sint(1))+sint(n);}
        halt f(3,-5);",0 => Returned([vec![255;31],vec![254]].concat());
        zero_argument_nested: &format!("{SUM}fn read()->uint{{uint x=callvalue();return sum(x)+x;}}
        halt read()*10+read();"),4 => Returned(word(154));
        early_return_inside_loop: "fn seek(uint n)->uint{uint i=0;while{if(i==n){return i;}
        if(i==3){return 10+seek(n-3);}i=i+1;}}halt seek(callvalue())+seek(2);",8 => Returned(word(24));
        explicit_and_implicit_void: "fn check(uint n){if(n==0){return;}check(n-1);if(n%2==0){return;}}
        fn parent(uint n)->uint{uint x=n+7;check(n);return x;}halt parent(9);",0 => Returned(word(16));
        recursive_tuple_unpack: "fn pair(uint n)->(uint x,uint y){if(n==0){return (1,2);}
        (uint a,uint b)=pair(n-1);return (b,a+b);} (uint l,uint r)=pair(5);halt l*100+r;",0 =>
            Returned(word(1321));
        multiple_tuple_calls_keep_first_results: "fn split(uint n)->(uint x,uint y,bool odd){
        if(n==0){return (0,0,false);}(uint a,uint b,bool bit)=split(n-1);
        return (a+n,b+1,!bit);} (uint x,uint y,bool p)=split(4);(uint z,uint w,bool q)=split(3);
        if(p||!q){revert;}halt [x,y,z,w];",0 => Returned(words(&[10,4,6,3]));
        tuple_reordering_and_parameter_overwrite: "fn cycle(uint n,uint x,uint y)->(uint p,uint q){
        if(n==0){return (x,y);}(uint a,uint b)=cycle(n-1,y,x+1);return (b,a);}
        (uint u,uint v)=cycle(3,5,9);halt [u,v];",0 => Returned(words(&[7,10]));
        active_outer_loop_survives_reentry: &format!("{SUM}uint i=0;uint total=0;while{{if(i==7){{break;}}
        i=i+1;if(i%2==0){{continue;}}total=total+sum(i);if(i==5){{break;}}}}halt total;"),0 => Returned(word(22));
    }

    #[test]
    fn base_case_and_recursive_paths_share_one_binary() {
        let cases=[0,1,2,3,8,16,32,64].map(|n|(n,Returned(word(triangle(n)))));
        run(&format!("{SUM}halt sum(callvalue());"),&cases);
        run(&format!("{TAIL}halt fold(callvalue(),0);"),&cases);
    }

    #[test]
    fn odd_even_cycles_enter_from_both_sides() {
        let cases=[0,1,2,7,8,31,32].map(|n|(n,Returned(bytes(&[(n%2==0) as u8,(n%2==1) as u8]))));
        run(&format!("{MUTUAL}halt concat(bytes(even(callvalue())),bytes(odd(callvalue())));"),&cases);
    }

    #[test]
    fn siblings_resume_the_right_continuation() {
        let cases=(0..=5).map(|n|(n,Returned(word((1u128<<(n+1))-1)))).collect::<Vec<_>>();
        run(&format!("{TREE}halt tree(callvalue());"),&cases);
    }

    #[test]
    fn imported_recursive_helper_resumes_local_caller() {
        let src="import m from 'sum.mul';fn twice(uint x)->uint{
        uint left=m.sum(x);uint right=m.sum(x+1);return left*100+right;}halt twice(callvalue());";
        let code=linked(src,&[("sum.mul",&format!("export {SUM}"))]);
        assert_eq!(execute(&code,5),Returned(word(1521)));
    }
}

mod escapes {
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
}

mod effects {
    use super::*;

    cases! {
        effects_on_descent_and_unwind: &counter("fn walk(uint n)->uint[]{
        uint before=tick();if(n==0){return [before];}uint[] child=walk(n-1);
        push(child,before);push(child,tick());return child;}halt walk(3);"),0 =>
            Returned(words(&[4,3,5,2,6,1,7]));
        left_to_right_nested_arguments: &counter("fn rec(uint n)->uint{
        if(n==0){return tick();}return rec(n-1)*10+tick();}
        fn join(uint a,uint b,uint c)->uint{return 1000*a+10*b+c;}
        halt join(rec(1),rec(1),tick());"),0 => Returned(word(12345));
        unused_result_still_runs: &counter("fn f(uint n)->uint{uint v=tick();if(n==0){return v;}
        return f(n-1);}f(3);halt tick();"),0 => Returned(word(5));
        unused_tuple_slot_still_runs: &counter("fn f(uint n)->(uint left,uint right){
        if(n==0){return (tick(),tick());}(uint a,uint b)=f(n-1);return (a,tick());}
        (uint x,uint y)=f(3);halt x*10+tick();"),0 => Returned(word(16));
        siblings_preserve_effect_order: &counter("fn f(uint n)->uint{if(n==0){return tick();}
        uint x=f(n-1);uint y=f(n-1);return x*10+y;}halt f(2);"),0 => Returned(word(154));
        break_and_continue_skip_only_untaken_calls: &counter("fn f(uint n){if(n==0){return;}tick();f(n-1);}
        uint i=0;while{if(i==5){break;}i=i+1;if(i%2==0){continue;}f(2);}halt tick();"),0 => Returned(word(7));
        short_circuit_skips_recursive_call: &counter("fn check(uint n)->bool{if(n==0){return tick()>0;}
        return check(n-1);}if(callvalue()==0||check(3)){halt tick();}revert;"),0 => Returned(word(1));
        early_return_stops_unwind_effects: &counter("fn run(uint n)->uint{if(n==2){return tick();}
        uint x=run(n-1);return x*10+tick();}halt run(4);"),0 => Returned(word(123));
        halt_in_deepest_child: "fn stop(uint n)->uint{if(n==0){halt 'done';}return 10+stop(n-1);}
        uint x=stop(4);revert x;",0 => Returned(bytes(b"done"));
        dynamic_revert_escapes_all_frames: "fn stop(bytes b,uint n)->uint{if(n==0){revert b;}
        return 1+stop(concat(b,'!'),n-1);}halt stop('bad',3);",0 => Reverted(bytes(b"bad!!!"));
        first_failing_sibling_aborts_expression: "fn fail(bytes b,uint n)->uint{if(n==0){revert b;}
        return fail(b,n-1);}halt fail('left',2)+fail('right',4);",0 => Reverted(bytes(b"left"));
        unwind_failure_precedes_caller: "fn f(uint n)->uint{if(n==0){return 3;}
        uint x=f(n-1);if(n==2){revert 'child';}return x;}uint v=f(4);revert 'caller';",0 =>
            Reverted(bytes(b"child"));
    }

    guarded! {
        deepest_division: "fn walk(uint n,uint d)->uint{if(n==0){return 18/d;}
        return 1+walk(n-1,d);}halt walk(4,callvalue());",2 => word(13),0;
        discarded_recursive_failure: "fn f(uint n,uint[] a)->uint{if(n==0){return a[callvalue()];}
        return f(n-1,a);}f(4,[7]);halt 8;",0 => word(8),1;
        bounds_after_child_return: "fn get(uint n)->uint{if(n==0){return callvalue();}return get(n-1);}
        uint[] a=[4,5];halt a[get(3)];",1 => word(5),2;
        checked_cast_after_return: "fn data(uint n)->bytes{if(n==0){return slice(bytes(uint(9)),0,callvalue());}
        return data(n-1);}halt uint(data(4));",32 => word(9),31;
        late_mutation_failure: "fn consume(uint[] a,uint n)->uint{if(n==0){return len(a);}
        pop(a);return consume(a,n-1);}halt consume([1,2],callvalue());",2 => word(0),3;
        invalid_returned_abi: "fn load(uint n)->bytes{if(n==0){return bytes(callvalue());}
        return load(n-1);}halt (bool).decode(load(3));",1 => vec![1],2;
        narrow_check_during_unwind: "fn unpack(uint n)->uint{if(n==0){return callvalue();}
        uint v=unpack(n-1);bytes wire=(uint8).encode(v);return uint(wire);}halt unpack(3);",255 => word(255),256;
    }

    #[test]
    fn recursive_replies_survive_later_external_calls() {
        let src=format!("fn walk(bytes b,uint n)->bytes{{
        (bool ok,bytes reply)=call({},0,b);if(!ok){{revert;}}if(n==0){{return reply;}}
        bytes child=walk(concat(b,'!'),n-1);return concat(reply,child);}}
        bytes out=walk('x',3);(bool ok,bytes last)=call({},0,'end');
        if(ok){{revert;}}halt concat(out,last);",literal(&runtime::ECHO),literal(&runtime::FAIL));
        run(&src,&[(0,Returned(bytes(b"xx!x!!x!!!end")))]);
    }

    #[test]
    fn child_forwards_exact_revert_payload() {
        let src=format!("fn walk(bytes b,uint n)->uint{{if(n!=0){{return walk(concat(b,'!'),n-1);}}
        (bool ok,bytes data)=call({},0,b);if(!ok){{revert data;}}return 0;}}
        halt walk('bad',4);",literal(&runtime::FAIL));
        run(&src,&[(0,Reverted(bytes(b"bad!!!!")))]);
    }
}

mod properties {
    use super::*;
    use proptest::prelude::*;
    use sha3::{Digest,Keccak256};
    use std::fmt::Write;

    fn data() -> impl Strategy<Value=Vec<u8>> {
        prop_oneof![0usize..128,prop::sample::select(vec![0usize,1,19,20,21,31,32,33,63,64,65,255,256,257])]
            .prop_flat_map(|n|prop::collection::vec(any::<u8>(),n))
    }

    proptest! {
        #![proptest_config(ProptestConfig {cases:24,max_shrink_iters:20,failure_persistence:None,..Default::default()})]

        #[test]
        fn equivalent_recursive_tail_and_iterative_sums(n in 0u128..49, seed in 0u128..1000) {
            let expected=word(seed+triangle(n));
            let recursive=format!("{SUM}halt {seed}+sum(callvalue());");
            let tail=format!("{TAIL}halt fold(callvalue(),{seed});");
            let iterative=format!("uint n=callvalue();uint total={seed};while{{if(n==0){{break;}}total=total+n;n=n-1;}}halt total;");
            for src in [recursive,tail,iterative] {
                run(&src,&[(n,Returned(expected.clone()))]);
            }
        }

        #[test]
        fn pending_arithmetic_survives_unwind(n in 0u128..13, factor in 1u128..8, seed in 0u128..100000) {
            let src=format!("fn f(uint n)->uint{{if(n==0){{return {seed};}}
            uint x=n*n+1;uint child=f(n-1);return x+child*{factor}+n;}}halt f(callvalue());");
            let expected=(1..=n).fold(seed,|a,i|i*i+1+a*factor+i);
            run(&src,&[(n,Returned(word(expected)))]);
        }

        #[test]
        fn full_width_values_cross_even_and_odd_depths(x in any::<[u8;32]>(), depth in 0u128..20) {
            let src=format!("fn f(uint x,uint n)->uint{{if(n==0){{return x;}}return ~f(x,n-1);}}
            halt f(uint({}),callvalue());",literal(&x));
            let expected=if depth%2==0 {x} else {x.map(|b|!b)};
            run(&src,&[(depth,Returned(expected.to_vec()))]);
        }

        #[test]
        fn alternating_mutual_recursion_matches_parity(n in 0u128..40) {
            run(&format!("{MUTUAL}halt even(callvalue());"),&[(n,Returned(vec![u8::from(n%2==0)]))]);
            run(&format!("{MUTUAL}halt odd(callvalue());"),&[(n,Returned(vec![u8::from(n%2!=0)]))]);
        }

        #[test]
        fn sequential_depth_schedule_preserves_each_result(depths in prop::collection::vec(0u128..9,1..9)) {
            let mut src=format!("{SUM}uint[] result=uint[]();");
            for n in &depths {write!(src,"push(result,sum({n}));").unwrap();}
            src.push_str("halt result;");
            let expected=depths.into_iter().map(triangle).collect::<Vec<_>>();
            run(&src,&[(0,Returned(words(&expected)))]);
        }

        #[test]
        fn recursive_parameter_permutation(xs in prop::collection::vec(0u128..1000,2..8), n in 0usize..10) {
            let names=(0..xs.len()).map(|i|format!("v{i}")).collect::<Vec<_>>();
            let params=names.iter().map(|s|format!("uint {s}")).collect::<Vec<_>>().join(",");
            let mut rotated=names.clone();
            rotated.rotate_left(1);
            let args=xs.iter().map(u128::to_string).collect::<Vec<_>>().join(",");
            let src=format!("fn spin(uint n,{params})->uint[]{{if(n==0){{return [{}];}}
            return spin(n-1,{});}}halt spin(callvalue(),{args});",names.join(","),rotated.join(","));
            let mut expected=xs;
            let k=n%expected.len();
            expected.rotate_left(k);
            run(&src,&[(n as u128,Returned(words(&expected)))]);
        }

        #[test]
        fn repeated_dynamic_calls_keep_both_results(seed in data(), left in 0u128..7, right in 0u128..7) {
            let src=format!("{ESCAPE}bytes src={};bytes a=build({left},src);
            bytes b=build({right},src);halt [b,src,a];",payload(&seed));
            run(&src,&[(0,Returned(blobs(&[&built(&seed,right),&seed,&built(&seed,left)])))]);
        }

        #[test]
        fn payload_returned_from_middle_frame(seed in data(), depth in 1u128..10, stop in 0u128..12) {
            let src=format!("fn f(bytes b,uint n)->bytes{{if(n==0||n=={stop}){{return b;}}
            bytes next=concat(b,bytes(n));return f(next,n-1);}}halt f({},callvalue());",payload(&seed));
            let mut expected=seed;
            for i in (1..=depth).rev() {
                if i==stop {break;}
                expected.extend(word(i));
            }
            run(&src,&[(depth,Returned(bytes(&expected)))]);
        }

        #[test]
        fn mixed_tuple_slots_survive_later_recursion(seed in data(), n in 0u128..9) {
            let src=format!("{SUM}fn f(uint n,bytes b)->(bytes data,uint total,bool flag){{
            if(n==0){{return (b,0,true);}}(bytes x,uint s,bool ok)=f(n-1,b);
            return (concat(x,bytes(n)),s+n,!ok);}}
            (bytes data,uint total,bool flag)=f(callvalue(),{});
            uint extra=sum(4);halt concat(data,concat(bytes(total+extra),bytes(flag)));",payload(&seed));
            let expected=[built(&seed,n),word(triangle(n)+10),vec![u8::from(n%2==0)]].concat();
            run(&src,&[(n,Returned(bytes(&expected)))]);
        }

        #[test]
        fn recursive_array_results_are_independent(xs in prop::collection::vec(any::<u128>(),0..9), n in 0u128..9) {
            let src=format!("fn grow(uint[] a,uint n)->uint[]{{if(n==0){{return a;}}
            push(a,n);return grow(a,n-1);}}uint[] a={};uint[] b=grow(a,callvalue());
            uint[] c=b;push(a,99);push(b,17);halt [a,b,c];",array(&xs));
            let mut child=xs.clone();
            child.extend((1..=n).rev());
            let mut old=xs;
            old.push(99);
            let mut edited=child.clone();
            edited.push(17);
            run(&src,&[(n,Returned(matrix(&[old,edited,child])))]);
        }

        #[test]
        fn retained_digest_and_sibling_bytes(seed in data(), n in 0u128..7) {
            let src=format!("{ESCAPE}bytes a=build(callvalue(),{});bytes h=keccak(a);
            bytes b=build(2,'z');halt concat(h,concat(b,a));",payload(&seed));
            let a=built(&seed,n);
            let expected=[Keccak256::digest(&a).to_vec(),built(b"z",2),a].concat();
            run(&src,&[(n,Returned(bytes(&expected)))]);
        }

        #[test]
        fn bounds_checked_in_correct_frame(len in 1usize..10, depth in 0u128..9) {
            let xs=(1..=len as u128).collect::<Vec<_>>();
            let src=format!("fn lookup(uint n,uint[] a)->uint{{if(n==0){{return a[callvalue()];}}
            return n+lookup(n-1,a);}}halt lookup({depth},{});",array(&xs));
            run(&src,&[((len-1) as u128,Returned(word(len as u128+triangle(depth)))),(len as u128,Reverted(vec![]))]);
        }

        #[test]
        fn effectful_call_tree_runs_every_leaf(depth in 0u128..5) {
            let src=counter("fn f(uint n)->uint{if(n==0){return tick();}return f(n-1)+f(n-1);}
            uint total=f(callvalue());halt [total,tick()];");
            let leaves=1u128<<depth;
            run(&src,&[(depth,Returned(words(&[triangle(leaves),leaves+1])))]);
        }

        #[test]
        fn exact_revert_at_arbitrary_depth(seed in data(), depth in 0u128..7) {
            let src=format!("fn f(uint n,bytes b)->uint{{if(n==0){{revert b;}}
            return 1+f(n-1,concat(b,'!'));}}halt f(callvalue(),{});",payload(&seed));
            let mut expected=seed;
            expected.extend(vec![33;depth as usize]);
            run(&src,&[(depth,Reverted(bytes(&expected)))]);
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
            name:format!("function frames, value {value}, calls {calls}"),source:src.into(),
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

    const COUNTS: &[u128]=&[1,2,4,8,16];
    const SLACK: u64=4*32;
    const LEVEL_GAS: u64=28_000;

    fn measure(code: &[u8], src: &str, n: u128, expected: Vec<u8>, calls: usize) -> Cost {
        let case=Case {name:format!("frames n={n}: {src}"),source:src.into(),value:n,expected,calls,
            revert:false,hand:vec![],native:vec![]};
        Cost::read(&fixture().env.measure(&case,"Mul",Some(code)).0)
    }

    fn memory(src: &str, sizes: &[u128], expected: impl Fn(u128)->Vec<u8>, per_unit: u64, slack: u64) {
        let code=compile(src);
        let peaks=sizes.iter().map(|&n|measure(&code,src,n,expected(n),0).0[5]).collect::<Vec<_>>();
        for (&n,&peak) in sizes.iter().zip(&peaks) {
            let cap=peaks[0]+slack+per_unit*(n-sizes[0]) as u64;
            assert!(peak<=cap,"n={n}: {peak} B exceeds {cap} B; {sizes:?} -> {peaks:?}\n{src}");
        }
    }

    fn plateau(src: &str, sizes: &[u128], expected: impl Fn(u128)->Vec<u8>) {
        memory(src,sizes,expected,0,SLACK);
    }

    fn sites(defs: &str, init: &str, step: &str, exit: &str, count: usize) -> String {
        let mut src=format!("{defs}{init}");
        for i in 0..count {src.push_str(&format!("if(callvalue()>{i}){{{step}}}"));}
        src.push_str(exit);
        src
    }

    fn repeat(defs: &str, expr: &str, count: usize) -> String {
        sites(defs,"uint total=0;",&format!("total=total+{expr};"),"halt total;",count)
    }

    fn looped(defs: &str, expr: &str) -> String {
        format!("{defs}uint total=0;uint i=0;while{{if(i==callvalue()){{break;}}
        total=total+{expr};i=i+1;}}halt total;")
    }

    fn per_call(src: &str, sizes: &[u128], expected: impl Fn(u128)->Vec<u8>, gas: u64) {
        let code=compile(src);
        let mut prev=measure(&code,src,sizes[0],expected(sizes[0]),0);
        for pair in sizes.windows(2) {
            let n=pair[1];
            let current=measure(&code,src,n,expected(n),0);
            let budget=gas*(n-pair[0]) as u64;
            relative(&format!("{} to {n}: {src}",pair[0]),current,prev,[budget,budget,0,0,budget/3,u32::MAX as u64]);
            prev=current;
        }
    }

    #[test]
    fn benchmark_recursive_depth_32_transaction_target() {target("recursive/32",1_000_000);}

    #[test]
    fn benchmark_references_preserve_all_sum_results() {
        for name in ["recursive","sum","sum_calls"] {
            for n in [0,1,4,16,32] {workload(&format!("{name}/{n}"),None);}
        }
    }

    #[test]
    fn benchmark_recursive_marginal_cost() {
        let mut previous=workload("recursive/0",None);
        let mut last=0;
        for n in [1u64,4,16,32] {
            let current=workload(&format!("recursive/{n}"),None);
            let delta=n-last;
            relative(&format!("recursive/{last} to {n}"),current,previous,
                [LEVEL_GAS*delta,LEVEL_GAS*delta,0,0,9_000*delta,256+128*delta]);
            last=n;
            previous=current;
        }
    }

    #[test]
    fn benchmark_recursive_base_case_remains_small() {
        check("base case",workload("recursive/0",None),Cost([100_000,65_000,2304,16_000,20_000,1280]));
    }

    #[test]
    fn benchmark_previous_targets_still_hold() {
        for (case,limit) in [("sum_calls/32",700_000),("grow/32",600_000),("array_update/32",700_000),
            ("append_words/32",600_000),("reads/16",500_000),("transfer",90_000),("swap_v2",600_000),
            ("swap_v3",300_000),("batch/8",1_500_000)] {
            target(case,limit);
        }
    }

    #[test]
    fn constant_depth_nested_calls_release_each_frame() {
        plateau(&repeat(NESTED,"outer(4)",16),COUNTS,|n|word(21*n));
    }

    #[test]
    fn repeated_recursion_reuses_the_same_depth() {
        plateau(&repeat(SUM,"sum(8)",16),COUNTS,|n|word(36*n));
    }

    #[test]
    fn alternating_depths_reuse_high_water_mark() {
        let mut src=format!("{SUM}uint total=sum(12);");
        for i in 0..16 {
            src.push_str(&format!("if(callvalue()>{i}){{total=total+sum({});}}",i%6));
        }
        src.push_str("halt total;");
        plateau(&src,&[0,1,4,8,16],|n|word(triangle(12)+(0..n).map(|i|triangle(i%6)).sum::<u128>()));
    }

    #[test]
    fn mutual_recursion_reuses_completed_siblings() {
        plateau(&repeat(MUTUAL,"uint(even(8))",16),COUNTS,word);
    }

    #[test]
    fn branching_call_tree_scales_with_depth_not_node_count() {
        memory(&format!("{TREE}halt tree(callvalue());"),&[1,2,3,4,5,6,7,8],
            |n|word((1u128<<(n+1))-1),224,320);
    }

    #[test]
    fn recursion_uses_bounded_storage_per_live_level() {
        memory(&format!("{SUM}halt sum(callvalue());"),&[0,1,4,16,32,64,128],
            |n|word(triangle(n)),128,256);
    }

    #[test]
    fn tail_calls_keep_constant_workspace() {
        plateau(&format!("{TAIL}halt fold(callvalue(),7);"),&[1,8,32,64,128,256],|n|word(7+triangle(n)));
    }

    #[test]
    fn mutually_tail_recursive_calls_keep_constant_workspace() {
        memory(&format!("{MUTUAL}halt even(callvalue());"),&[2,8,32,64,128],
            |n|vec![u8::from(n%2==0)],0,256);
    }

    #[test]
    fn recursive_calls_inside_loop_keep_constant_workspace() {
        plateau(&looped(SUM,"sum(4)"),&[1,8,32,64],|n|word(10*n));
    }

    #[test]
    fn loop_preserves_live_caller_data_and_last_result() {
        let src=format!("{ESCAPE}bytes seed='caller';bytes last=0x;uint i=0;uint total=0;
        while{{if(i==callvalue()){{break;}}last=build(2,seed);total=total+len(last);i=i+1;}}
        halt concat(seed,concat(last,bytes(total)));");
        memory(&src,&[1,4,8,16,32],|n|bytes(&[b"caller".to_vec(),built(b"caller",2),word(70*n)].concat()),0,256);
    }

    #[test]
    fn early_return_does_not_retain_scratch() {
        let src=repeat("fn work(uint n)->uint{bytes b=concat(bytes(n),'x');if(n==0){return len(b);}
        uint child=work(n-1);return len(b)+child;}","work(4)",16);
        plateau(&src,COUNTS,|n|word(165*n));
    }

    #[test]
    fn repeated_void_calls_reclaim_frames() {
        let src=sites("fn visit(uint n){if(n==0){return;}visit(n-1);if(n>10){revert;}}",
            "uint total=0;","visit(4);total=total+1;","halt total;",16);
        plateau(&src,COUNTS,word);
    }

    #[test]
    fn caller_owned_bytes_survive_repeated_returns() {
        let src=sites("fn choose(bytes b,uint n)->bytes{if(n==0){return b;}return choose(b,n-1);}",
            "bytes seed='caller';bytes last=0x;","last=choose(seed,5);","halt concat(seed,last);",16);
        plateau(&src,COUNTS,|_|bytes(b"callercaller"));
    }

    #[test]
    fn returned_bytes_reclaim_superseded_results() {
        let src=sites(ESCAPE,"bytes last=0x;","last=build(3,'x');","halt last;",16);
        memory(&src,COUNTS,|_|bytes(&built(b"x",3)),0,256);
    }

    #[test]
    fn two_independent_live_dynamic_results() {
        let src=sites(ESCAPE,"bytes saved=build(3,'left');bytes last=0x;",
            "last=build(2,'right');","halt concat(saved,last);",16);
        memory(&src,COUNTS,|_|bytes(&[built(b"left",3),built(b"right",2)].concat()),0,256);
    }

    #[test]
    fn retained_payload_growth_tracks_only_live_result_and_depth() {
        let src=format!("{ESCAPE}halt build(callvalue(),'x');");
        memory(&src,&[1,4,8,16,32,48],|n|bytes(&built(b"x",n)),256,512);
    }

    #[test]
    fn discarded_tuple_children_do_not_accumulate() {
        let src=sites("fn both(uint n)->(bytes first,uint second){
        if(n==0){return ('x',1);}(bytes b,uint k)=both(n-1);return (concat(b,'!'),k+n);}",
            "uint total=0;","(bytes unused,uint x)=both(4);total=total+x;","halt total;",16);
        memory(&src,COUNTS,|n|word(11*n),0,256);
    }

    #[test]
    fn returned_composite_keeps_only_live_children() {
        let src=sites("struct R {uint[] cells;bytes memo;}
        fn make(uint n)->R{if(n==0){return R([7],'x');}R r=make(n-1);push(r.cells,n);
        r.memo=concat(r.memo,'!');return r;}",
            "R last=R(uint[](),0x);","last=make(3);","halt last;",12);
        let result=bytes(&[words(&[7,1,2,3]),bytes(b"x!!!")].concat());
        memory(&src,&[1,2,4,8,12],|_|result.clone(),0,512);
    }

    #[test]
    fn large_temporary_per_callee_is_reclaimed() {
        let payload=vec![0xab;4096];
        let defs=format!("fn digest(uint x)->bytes{{bytes tmp=concat({},bytes(x));return keccak(tmp);}}
        fn consume(uint x)->uint{{bytes h=digest(x);if(len(h)!=32){{revert;}}return len(h);}}",literal(&payload));
        let src=repeat(&defs,"consume(5)",12);
        memory(&src,&[1,2,4,8,12],|n|word(32*n),0,256);
    }

    #[test]
    fn repeated_dynamic_tuple_preserves_mixed_results() {
        let src=sites("fn make(uint n)->(bytes data,bool ok,uint[] ids){
        if(n==0){return ('r',true,[7]);}(bytes b,bool ok,uint[] a)=make(n-1);
        push(a,n);return (concat(b,'!'),!ok,a);}",
            "uint total=0;","(bytes x,bool ok,uint[] ids)=make(3);if(ok){revert;}total=total+len(x)+ids[3];",
            "halt total;",12);
        memory(&src,&[1,2,4,8,12],|n|word(7*n),0,512);
    }

    #[test]
    fn recursive_execution_cost_is_bounded_per_level() {
        per_call(&format!("{SUM}halt sum(callvalue());"),&[1,4,8,16,32,64],|n|word(triangle(n)),LEVEL_GAS);
    }

    #[test]
    fn tail_execution_cost_is_bounded_per_level() {
        per_call(&format!("{TAIL}halt fold(callvalue(),0);"),&[1,4,16,32,64,128],|n|word(triangle(n)),28_000);
    }

    #[test]
    fn nested_call_chain_has_bounded_marginal_overhead() {
        per_call(&looped(NESTED,"outer(4)"),&[1,4,16,32,64],|n|word(21*n),130_000);
    }

    #[test]
    fn recursive_sum_and_loop_have_comparable_cost() {
        let recursive=workload("recursive/32",None);
        let iterative=workload("sum/32",None);
        relative("recursion vs loop",recursive,iterative,[320_000,315_000,1800,18_000,98_000,4608]);
    }

    #[test]
    fn live_outer_value_survives_nested_call_and_return() {
        let src=format!("{SUM}fn combine(uint x)->uint{{uint saved=x*3;return saved+sum(x);}}
        halt combine(callvalue());");
        for n in [0,1,8,32] {
            let expected=word(3*n+triangle(n));
            let measured=sample(&src,n,&expected,0).0;
            let reference=sample(&format!("{SUM}halt 3*callvalue()+sum(callvalue());"),n,&expected,0).0;
            relative("wrapper around recursive call",measured,reference,[85_000,75_000,1200,12_000,23_000,448]);
        }
    }

    #[test]
    fn nested_call_replies_survive_frame_reuse() {
        let src=format!("fn ask(uint n)->bytes{{(bool ok,bytes b)=call({IDENTITY},0,bytes(n));
        if(!ok){{revert;}}if(n==0){{return b;}}bytes child=ask(n-1);return concat(b,child);}}
        halt ask(callvalue());");
        for n in [0u128,1,4,8] {
            let expected=bytes(&(0..=n).rev().flat_map(word).collect::<Vec<_>>());
            let actual=sample(&src,n,&expected,n as usize+1).0;
            assert!(actual.0[5]<=2048+512*n as u64,"reply lifetime at depth {n}: {actual:?}");
        }
    }

    fn transfer(rollback: bool) {
        let name=if rollback {"rollback"} else {"transfer"};
        let exit=if rollback {"revert;"} else {"halt result;"};
        let src=format!("import t from 'Asset.json';
        fn send(address asset,uint n,uint amount)->uint{{
            if(n==0){{(bool ok,bytes data)=call(asset,0,t.transfer(address,uint256).encode(caller(),amount));
                if(!ok){{revert;}}return uint(data);}}
            uint child=send(asset,n-1,amount);if(child!=1){{revert;}}return child;
        }}uint result=send({:#x},5,callvalue());{exit}",fixture().env.asset);
        workload(name,Some(&src));
    }

    #[test]
    fn deep_transfer_preserves_exact_calls_logs_and_storage() {transfer(false);}

    #[test]
    fn caller_revert_rolls_back_deep_transfer() {transfer(true);}

    proptest! {
        #![proptest_config(ProptestConfig {cases:12,max_shrink_iters:12,failure_persistence:None,..Default::default()})]

        #[test]
        fn arbitrary_fixed_depth_schedule(depth in 1u128..12, count in 3usize..17) {
            let src=repeat(SUM,&format!("sum({depth})"),count);
            plateau(&src,&[1,2,count as u128],|n|word(n*triangle(depth)));
        }

        #[test]
        fn arbitrary_tail_depth(depth in 4u128..129, seed in 0u128..1000) {
            let src=format!("{TAIL}halt fold(callvalue(),{seed});");
            plateau(&src,&[1,depth],|n|word(seed+triangle(n)));
        }

        #[test]
        fn arbitrary_sibling_tree_depth(depth in 3u128..8) {
            memory(&format!("{TREE}halt tree(callvalue());"),&[1,depth],
                |n|word((1u128<<(n+1))-1),224,320);
        }

        #[test]
        fn arbitrary_dynamic_result_size(width in prop::sample::select(vec![0usize,1,20,31,32,33,64,65,257]),
            depth in 1u128..6, count in 3usize..10) {
            let data=vec![0x7b;width];
            let src=sites(ESCAPE,&format!("bytes seed={};bytes result=0x;",payload(&data)),
                &format!("result=build({depth},seed);"),"halt result;",count);
            memory(&src,&[1,count as u128],|_|bytes(&built(&data,depth)),0,512+width as u64);
        }

        #[test]
        fn arbitrary_non_tail_depth_cost(n in 3u128..50) {
            per_call(&format!("{SUM}halt sum(callvalue());"),&[1,n],|depth|word(triangle(depth)),LEVEL_GAS);
        }

        #[test]
        fn arbitrary_nested_loop_invocations(n in 3u128..65) {
            plateau(&looped(NESTED,"outer(4)"),&[1,n],|count|word(21*count));
        }
    }

    mod budget_checks {
        include!("common/cost.rs");
    }
}

