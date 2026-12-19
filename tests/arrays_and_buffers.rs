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

mod behavior {
    use super::*;
    use sha3::{Digest,Keccak256};

    cases! {
        empty_growth: "uint[] a=uint[]();push(a,callvalue());push(a,0);halt a;", 7 => Returned(words(&[7,0]));
        pop_to_empty: "uint[] a=[1,2];pop(a);pop(a);halt a;", 0 => Returned(words(&[]));
        reuse_after_pop: "uint[] a=[1,2,3];pop(a);pop(a);push(a,callvalue());halt a;", 5 => Returned(words(&[1,5]));
        self_read_before_growth: "uint[] a=[7];push(a,a[len(a)-1]+len(a));push(a,a[0]+a[1]);halt a;", 0 => Returned(words(&[7,8,15]));
        indexed_read_modify_write: "uint[] a=[2,3,5];a[callvalue()]=a[0]+a[callvalue()];halt a;", 1 => Returned(words(&[2,5,5]));
        full_width_elements: "uint[] a=[0];a[0]=~callvalue();push(a,1<<255);halt a;", 0 =>
            Returned(sequence(&[vec![255;32],[vec![128],vec![0;31]].concat()]));
        signed_elements: "sint[] xs=[-1,-2];pop(xs);push(xs,-sint(callvalue()));halt xs;", 3 =>
            Returned(sequence(&[vec![255;32],[vec![255;31],vec![253]].concat()]));
        bool_elements: "bool[] a=[true,false];push(a,!a[0]);a[1]=true;halt a;", 0 =>
            Returned(sequence(&[vec![1],vec![1],vec![0]]));
        address_elements: "address[] a=[caller()];push(a,self());push(a,a[0]);pop(a);halt a;", 0 =>
            Returned(sequence(&[runtime::USER.to_vec(),runtime::VM.to_vec()]));
        mixed_dynamic_widths: "bytes[] a=['a',0x,'long'];a[0]='bigger';a[2]=0x;push(a,0x00ff);halt a;", 0 =>
            Returned(blobs(&[b"bigger",b"",b"",&[0,255]]));
        fixed_array_shrinking_fields: "bytes[3] a=['abc','def','ghi'];a[0]=0x;a[1]='longer';halt a;", 0 =>
            Returned(bytes(&[bytes(b""),bytes(b"longer"),bytes(b"ghi")].concat()));
        adjacent_values_survive_growth: "bytes pre='L';uint[] a=[3];bytes post='R';uint n=callvalue();
        push(a,n);push(a,7);pop(a);halt concat(pre,concat(bytes(a[1]),post));", 8 =>
            Returned(bytes(&[vec![76],word(8),vec![82]].concat()));
        independent_interleaved_arrays: "uint[] a=[2];uint[] b=[7];push(a,b[0]);push(b,a[0]);pop(a);push(a,b[1]);halt concat(a,b);", 0 =>
            Returned(words(&[2,2,7,2]));
        snapshot_before_append: "uint[] a=[1,2];uint[] old=a;push(a,3);old[1]=9;halt concat(old,a);", 0 => Returned(words(&[1,9,1,2,3]));
        snapshot_before_pop: "uint[] a=[3,5];uint[] old=a;pop(a);push(a,7);halt concat(a,old);", 0 => Returned(words(&[3,7,3,5]));
        snapshot_before_write: "uint[] a=[2,4];uint[] b=a;uint[] c=b;a[0]=1;b[1]=3;halt concat(concat(a,b),c);", 0 =>
            Returned(words(&[1,4,2,3,2,4]));
        reassignment_releases_only_new_owner: "uint[] a=[1,2];uint[] b=a;a=[9];push(b,a[0]);a[0]=8;halt concat(b,a);", 0 =>
            Returned(words(&[1,2,9,8]));
        repeated_inner_reference: "uint[] row=[1,2];uint[][] grid=[row,row];push(grid[0],3);grid[1][0]=7;halt grid;", 0 =>
            Returned(sequence(&[words(&[1,2,3]),words(&[7,2])]));
        nested_append_from_sibling: "uint[][] a=[[1],[2,3]];push(a,a[1]);pop(a[1]);push(a[2],4);halt a;", 0 =>
            Returned(sequence(&[words(&[1]),words(&[2]),words(&[2,3,4])]));
        nested_struct_snapshot: "struct Row {uint[] cells;bytes label;}Row x=Row([1],'x');Row[] a=[x,x];
        push(a[0].cells,7);a[1].label='yy';halt a;", 0 =>
            Returned(sequence(&[bytes(&[words(&[1,7]),bytes(b"x")].concat()),bytes(&[words(&[1]),bytes(b"yy")].concat())]));
        struct_field_replacement: "struct S {bytes[] values;uint tag;}S a=S(['x','y'],7);S b=a;
        pop(a.values);push(b.values,'z');a.values[0]='q';halt concat(a.values,b.values);", 0 =>
            Returned(blobs(&[b"q",b"x",b"y",b"z"]));
        self_concat_array: "uint[] a=[1,2];a=concat(a,a);a[1]=8;halt a;", 0 => Returned(words(&[1,8,1,2]));
        concat_empty_copy: "uint[] a=[5,6];uint[] b=concat(uint[](),a);b[0]=0;push(a,9);halt concat(a,b);", 0 =>
            Returned(words(&[5,6,9,0,6]));
        concat_nested_is_independent: "uint[][] a=[[3]];uint[][] b=concat(a,a);push(b[0],5);a[0][0]=9;halt concat(a,b);", 0 =>
            Returned(sequence(&[words(&[9]),words(&[3,5]),words(&[3])]));
        overlapping_slices: "uint[] a=[1,2,3,4];uint[] b=slice(a,0,3);uint[] c=slice(a,1,3);
        b[1]=0;c[0]=9;a[1]=7;halt concat(a,concat(b,c));", 0 => Returned(words(&[1,7,3,4,1,0,3,9,3,4]));
        full_slice_snapshot: "uint[] a=[3,4];uint[] b=slice(a,0,len(a));pop(b);a[0]=7;halt concat(a,b);", 0 =>
            Returned(words(&[7,4,3]));
        slice_to_self_then_append: "uint[] a=[1,2,3];a=slice(a,1,2);push(a,a[0]);halt a;", 0 => Returned(words(&[2,3,2]));
        fixed_slice_can_grow: "uint[3] a=[8,9,10];uint[] b=slice(a,1,2);push(b,11);a[1]=3;halt b;", 0 => Returned(words(&[9,10,11]));
        empty_slice_can_grow: "uint[] a=[2];uint[] b=slice(a,1,0);push(b,4);halt concat(a,b);", 0 => Returned(words(&[2,4]));
        nested_slice_copy: "uint[][] a=[[4],[5,6]];uint[][] b=slice(a,1,1);pop(b[0]);a[1][0]=8;halt concat(a,b);", 0 =>
            Returned(sequence(&[words(&[4]),words(&[8,6]),words(&[5])]));
        bytes_self_append: "bytes b=0x00ff;bytes old=b;b=concat(b,b);b=concat(b,old);halt b;", 0 => Returned(bytes(&[0,255,0,255,0,255]));
        bytes_prepend: "bytes b='cd';b=concat('ab',b);b=concat(0x,b);halt b;", 0 => Returned(bytes(b"abcd"));
        byte_slice_snapshot: "bytes b='abcde';bytes c=slice(b,1,3);b=concat(slice(b,3,2),b);halt concat(c,b);", 0 => Returned(bytes(b"bcddeabcde"));
        chained_slice: "halt slice(slice('abcdefgh',2,5),1,3);", 0 => Returned(bytes(b"def"));
        append_utf8_bytes: "bytes b='я';b=concat(b,'🦀');halt slice(b,1,3);", 0 => Returned(bytes(&[0x8f,0xf0,0x9f]));
        logical_equality_after_pop: "uint[] a=[1,2,3];pop(a);uint[] b=[1,2];halt a==b;", 0 => Returned(vec![1]);
        hash_only_live_payload: "bytes a='abcdef';a=slice(a,1,2);a=concat(a,'!');halt keccak(a);", 0 =>
            Returned(bytes(&Keccak256::digest(b"bc!")));
        abi_after_pop: "uint[] a=[7,8,9];pop(a);a[0]=callvalue();halt (uint256[]).encode(a);", 5 =>
            Returned(bytes(&ethabi::encode(&[ethabi::Token::Array(vec![ethabi::Token::Uint(5.into()),ethabi::Token::Uint(8.into())])])));
        composite_revert: "bytes[] xs=['x','y'];pop(xs);push(xs,'zz');revert xs;", 0 => Reverted(blobs(&[b"x",b"zz"]));
    }

    #[test]
    fn prefix_and_payload_cross_word_and_byte_boundaries() {
        for n in [0usize,1,19,20,31,32,33,63,64,65,255,256,257,1024,4096] {
            let data: Vec<_> = (0..n).map(|i| (i*73+19) as u8).collect();
            let src = format!("bytes a={};bytes b=concat(0xff,a);b=concat(b,0x00);halt slice(b,1,callvalue());",literal(&data));
            run(&src,&[(n as u128,Returned(bytes(&data))),((n+1) as u128,Returned(bytes(&[data,vec![0]].concat())))]);
        }
    }

    #[test]
    fn element_counts_cross_single_byte_boundary() {
        for n in [255usize,256,257] {
            let values: Vec<_> = (0..n as u128).collect();
            let src = format!("uint[] xs={};push(xs,999);pop(xs);halt xs;",array(&values));
            run(&src,&[(0,Returned(words(&values)))]);
        }
    }
}

mod boundaries {
    use super::*;

    guarded! {
        pop_exact_length: "uint[] a=[1,2];uint i=0;while{if(i==callvalue()){break;}pop(a);i=i+1;}halt a;", 2 => words(&[]), 3;
        read_after_pop: "uint[] a=[7,8];pop(a);halt a[callvalue()];", 0 => word(7), 1;
        write_after_pop: "uint[] a=[7,8];pop(a);a[callvalue()]=9;halt a;", 0 => words(&[9]), 1;
        write_after_growth: "uint[] a=uint[]();push(a,1);push(a,2);push(a,3);a[callvalue()]=4;halt a;", 2 => words(&[1,2,4]), 3;
        copy_has_own_bound: "uint[] a=[5];uint[] b=a;push(a,7);halt b[callvalue()];", 0 => word(5), 1;
        nested_write: "uint[][] a=[[2],[3,4]];pop(a[1]);a[1][callvalue()]=7;halt a[1];", 0 => words(&[7]), 1;
        outer_index_checked: "uint[][] a=[[3]];push(a[callvalue()],7);halt a[0];", 0 => words(&[3,7]), 1;
        inner_pop_checked: "uint[][] a=[[3],uint[]()];pop(a[callvalue()]);halt a[0];", 0 => words(&[]), 1;
        discarded_slice_still_checked: "bytes b='abc';bytes x=slice(b,callvalue(),0);halt 1;", 3 => word(1), 4;
        full_width_write_index: "uint[] a=[3];a[callvalue()]=7;halt a;", 0 => words(&[7]), 1u128<<32;
        scaled_length_overflow: "uint[] a=[3];halt slice(a,0,callvalue());", 1 => words(&[3]), 1u128<<64;
        zero_count_at_end: "uint[] a=[3];pop(a);halt slice(a,callvalue(),0);", 0 => words(&[]), 1;
        inner_slice_bounds: "bytes b='abcdef';halt slice(slice(b,1,3),1,callvalue());", 2 => bytes(b"cd"), 3;
        stale_tail_inaccessible: "bytes b='abcdef';b=slice(b,0,2);b=concat(b,'x');halt slice(b,2,callvalue());", 1 => bytes(b"x"), 2;
        branch_shrink: "uint[] a=[1,2];if(callvalue()>0){pop(a);}halt a[1];", 0 => word(2), 1;
        replacement_invalidates_bound: "uint[] a=[1,2];if(callvalue()>0){a=uint[]();}a[0]=7;halt a;", 0 => words(&[7,2]), 1;
        zero_trip_skips_failure: "uint[] a=uint[]();while{if(callvalue()==0){break;}pop(a);break;}halt a;", 0 => words(&[]), 1;
    }

    cases! {
        wrapped_slice_end: "bytes a='abc';halt slice(a,~callvalue(),2);", 0 => Reverted(vec![]);
        wrapped_array_count: "uint[] a=[1,2];halt slice(a,1,~callvalue());", 0 => Reverted(vec![]);
        huge_scaled_index: "uint[] a=[0];a[1<<251]=7;halt a;", 0 => Reverted(vec![]);
        empty_pop_even_when_replaced: "uint[] a=uint[]();pop(a);a=[7];halt a;", 0 => Reverted(vec![]);
        invalid_write_before_revert: "uint[] a=[1];a[1]=3;revert 'later';", 0 => Reverted(vec![]);
        empty_slice_invalid_rhs: "uint[] a=[1];push(a,a[1]);halt a;", 0 => Reverted(vec![]);
        discarded_growth_preserves_effect: &counter("uint[] a=uint[]();push(a,tick());pop(a);halt tick();"), 0 => Returned(word(2));
        literal_order: &counter("uint[] a=[tick(),tick(),tick()];push(a,tick());halt a;"), 0 => Returned(words(&[1,2,3,4]));
        nested_write_order: &counter("uint[][] a=[[0,0],[0,0]];a[tick()-1][tick()-1]=tick();push(a[0],tick());halt a[0];"), 0 =>
            Returned(words(&[0,3,4]));
        nested_push_order: &counter("uint[][] a=[[3],[4]];push(a[tick()-1],tick());push(a[0],tick());halt a[0];"), 0 =>
            Returned(words(&[3,2,3]));
        nested_pop_once: &counter("uint[][] a=[[1,2],[3]];pop(a[tick()-1]);push(a[0],tick());halt a[0];"), 0 => Returned(words(&[1,2]));
        slice_order: &counter("bytes b=slice('abcde',tick(),tick());halt concat(b,bytes(tick()));"), 0 =>
            Returned(bytes(&[b"bc".to_vec(),word(3)].concat()));
        concat_order: &counter("bytes b=concat(bytes(tick()),concat(bytes(tick()),bytes(tick())));halt b;"), 0 =>
            Returned(bytes(&[word(1),word(2),word(3)].concat()));
        short_circuit: &counter("uint[] a=uint[]();if(callvalue()!=0&&a[tick()]==1){halt 0;}halt tick();"), 0 => Returned(word(1));
        branch_snapshots: "uint[] a=[2];uint[] b=a;if(callvalue()>0){push(b,7);}else{push(a,4);}push(a,9);halt concat(a,b);", 1 =>
            Returned(words(&[2,9,2,7]));
        loop_continue_break: "uint[] a=uint[]();uint i=0;while{i=i+1;if(i==2){continue;}push(a,i);if(i==callvalue()){break;}}halt a;", 5 =>
            Returned(words(&[1,3,4,5]));
        loop_snapshots: "uint[] a=uint[]();uint[][] history=uint[][]();uint i=0;while{if(i==3){break;}
        push(history,a);push(a,i);i=i+1;}halt history;", 0 =>
            Returned(sequence(&[words(&[]),words(&[0]),words(&[0,1])]));
        alternating_growth_and_shrink: "uint[] a=[0];uint i=0;while{if(i==callvalue()){break;}
        push(a,i);a[0]=a[0]+a[1];pop(a);i=i+1;}halt a;", 6 => Returned(words(&[15]));
        function_mutates_own_argument: "fn grow(uint[] xs)->uint[]{xs[0]=7;push(xs,9);return xs;}
        uint[] a=[2];uint[] b=grow(a);push(a,4);halt concat(a,b);", 0 => Returned(words(&[2,4,7,9]));
        same_argument_twice: "fn f(uint[] a,uint[] b)->uint[]{push(a,5);b[0]=7;return concat(a,b);}
        uint[] x=[1];halt concat(f(x,x),x);", 0 => Returned(words(&[1,5,7,1]));
        sibling_tuple_results: "fn f(uint[] a)->(uint[] left,uint[] right){return (a,a);}
        (uint[] x,uint[] y)=f([1,2]);push(x,4);pop(y);halt concat(x,y);", 0 => Returned(words(&[1,2,4,1]));
        recursive_snapshots: "fn f(uint[] xs,uint n)->uint[]{if(n==0){return xs;}push(xs,n);
        uint[] child=f(xs,n-1);return concat(child,xs);}halt f(uint[](),3);", 0 =>
            Returned(words(&[3,2,1,3,2,1,3,2,3]));
        nested_failure_bubbles: "fn fail()->uint{revert 'bad';}uint[] a=[1];push(a,fail());halt a;", 0 => Reverted(bytes(b"bad"));
        early_halt_preserves_value: "fn stop(uint[] xs)->uint{push(xs,4);halt xs;}uint[] a=[7];a[0]=stop(a);revert;", 0 =>
            Returned(words(&[7,4]));
    }

    #[test]
    fn imported_function_preserves_caller_snapshot() {
        let src = "import lib from 'seq.mul';uint[] a=[3,4];uint[] b=lib.rotate(a);a[0]=9;halt concat(a,b);";
        let code = linked(src,&[("seq.mul","export fn rotate(uint[] xs)->uint[]{
        uint first=xs[0];xs=slice(xs,1,len(xs)-1);push(xs,first);return xs;}")]);
        assert_eq!(execute(&code,0),Returned(words(&[9,4,4,3])));
    }

    #[test]
    fn downstream_data_survives_later_calls_and_reassignment() {
        let src = format!("bytes b='ab';b=concat(b,'c');(bool ok,bytes first)=call({},0,b);
        b=concat(b,'d');(bool failed,bytes second)=call({},0,b);
        if(!ok||failed){{revert 'status';}}halt concat(second,first);",literal(&runtime::ECHO),literal(&runtime::FAIL));
        run(&src,&[(0,Returned(bytes(b"abcdabc")))]);
    }

    #[test]
    fn decoded_array_and_original_wire_bytes_are_independent() {
        let raw = ethabi::encode(&[ethabi::Token::Array(vec![ethabi::Token::Uint(7.into())])]);
        let src = format!("bytes raw={};uint[] a=(uint256[]).decode(raw);uint[] old=a;
        a[0]=8;push(a,9);uint[] fresh=(uint256[]).decode(raw);halt concat(a,concat(old,fresh));",literal(&raw));
        run(&src,&[(0,Returned(words(&[8,9,7,7])))]);
    }
}

mod properties {
    use super::*;
    use proptest::prelude::*;
    use sha3::{Digest,Keccak256};
    use std::fmt::Write;

    fn payload() -> impl Strategy<Value=Vec<u8>> {
        prop_oneof![
            2 => prop::sample::select(vec![0usize,1,19,20,31,32,33,63,64,65,255,256,257]),
            3 => 0usize..129,
        ].prop_flat_map(|n| prop::collection::vec(any::<u8>(),n))
    }

    fn values() -> impl Strategy<Value=Vec<u128>> {
        prop::collection::vec(any::<u128>(),0..10)
    }

    fn range(n: usize, a: usize, b: usize) -> (usize,usize) {
        let start = a%(n+1);
        (start,b%(n-start+1))
    }

    fn histories(steps: &[(u8,usize,u16)]) -> (String,Vec<u8>) {
        let mut src = String::from("uint[] a=uint[]();uint[] b=uint[]();uint[][] history=uint[][]();");
        let mut a = Vec::new();
        let mut b = Vec::new();
        let mut snapshots = Vec::new();
        for &(op,index,value) in steps {
            let v = u128::from(value);
            match op {
                0 if !a.is_empty() => {
                    src.push_str("pop(a);");
                    a.pop();
                }
                1 if !a.is_empty() => {
                    let i = index%a.len();
                    write!(src,"a[{i}]={v};").unwrap();
                    a[i]=v;
                }
                2 => {
                    src.push_str("b=a;");
                    b=a.clone();
                }
                3 => {
                    src.push_str("a=b;");
                    a=b.clone();
                }
                4 => {
                    let (i,n) = range(a.len(),index,value as usize);
                    write!(src,"a=slice(a,{i},{n});").unwrap();
                    a=a[i..i+n].to_vec();
                }
                5 if a.len()+b.len()<=16 => {
                    src.push_str("a=concat(a,b);");
                    a.extend_from_slice(&b);
                }
                6 => {
                    write!(src,"push(b,{v});").unwrap();
                    b.push(v);
                }
                _ => {
                    write!(src,"push(a,{v});").unwrap();
                    a.push(v);
                }
            }
            src.push_str("push(history,a);push(history,b);");
            snapshots.extend([words(&a),words(&b)]);
        }
        src.push_str("halt history;");
        (src,sequence(&snapshots))
    }

    proptest! {
        #![proptest_config(ProptestConfig {cases:32, failure_persistence:None, ..Default::default()})]

        #[test]
        fn operation_history_matches_vector_snapshots(steps in prop::collection::vec((0u8..10,any::<usize>(),any::<u16>()),1..12)) {
            let (src,expected) = histories(&steps);
            run(&src,&[(0,Returned(expected))]);
        }

        #[test]
        fn push_pop_restore_complete_value(xs in values(), tail in values()) {
            let mut src = format!("uint[] a={};",array(&xs));
            for n in &tail { write!(src,"push(a,{n});").unwrap(); }
            for _ in &tail { src.push_str("pop(a);"); }
            src.push_str("halt a;");
            run(&src,&[(0,Returned(words(&xs)))]);
        }

        #[test]
        fn runtime_pop_count(xs in values(), extra in 0usize..12) {
            let src = format!("uint[] a={};uint i=0;while{{if(i==callvalue()){{break;}}pop(a);i=i+1;}}halt a;",array(&xs));
            let good = extra%(xs.len()+1);
            run(&src,&[(good as u128,Returned(words(&xs[..xs.len()-good]))),((xs.len()+1) as u128,Reverted(vec![]))]);
        }

        #[test]
        fn fixed_and_dynamic_writes(xs in prop::collection::vec(any::<u128>(),1..10), k in any::<usize>(), v in any::<u128>()) {
            let i = k%xs.len();
            let mut expected = xs.clone();
            expected[i]=v;
            for size in [String::new(),xs.len().to_string()] {
                let src = format!("uint[{size}] a={};a[callvalue()]={v};halt a;",array(&xs));
                let out = if size.is_empty() { words(&expected) } else { expected.iter().copied().flat_map(word).collect() };
                run(&src,&[(i as u128,Returned(out)),(xs.len() as u128,Reverted(vec![]))]);
            }
        }

        #[test]
        fn nested_snapshot_mutation(xs in values(), v in any::<u128>(), k in 0usize..3) {
            let src = format!("uint[] row={};uint[][] a=[row,row,row];uint[][] old=a;
            push(a[callvalue()],{v});halt concat(old,a);",array(&xs));
            let mut expected = vec![words(&xs);6];
            let mut next = xs;
            next.push(v);
            expected[k+3]=words(&next);
            run(&src,&[(k as u128,Returned(sequence(&expected)))]);
        }

        #[test]
        fn branch_merge_preserves_selected_snapshot(a in values(), b in values(), n in any::<u16>()) {
            let src = format!("uint[] a={};uint[] b={};uint[] c=a;if(callvalue()>0){{c=b;}}
            push(c,{n});halt concat(c,concat(a,b));",array(&a),array(&b));
            for (value,initial) in [(0,&a),(1,&b)] {
                let mut expected = initial.clone();
                expected.push(n.into());
                expected.extend_from_slice(&a);
                expected.extend_from_slice(&b);
                run(&src,&[(value,Returned(words(&expected)))]);
            }
        }

        #[test]
        fn slice_snapshot_and_growth(xs in values(), x in any::<usize>(), y in any::<usize>()) {
            let (start,n) = range(xs.len(),x,y);
            let src = format!("uint[] a={};uint[] b=slice(a,callvalue(),{n});push(a,7);push(b,9);halt concat(a,b);",array(&xs));
            let expected = [&xs[..],&[7],&xs[start..start+n],&[9]].concat();
            run(&src,&[(start as u128,Returned(words(&expected))),((xs.len()-n+1) as u128,Reverted(vec![]))]);
        }

        #[test]
        fn arrays_split_and_rejoin(xs in values(), k in any::<usize>()) {
            let i = k%(xs.len()+1);
            let src = format!("uint[] a={};uint i=callvalue();halt concat(slice(a,0,i),slice(a,i,len(a)-i));",array(&xs));
            run(&src,&[(i as u128,Returned(words(&xs)))]);
        }

        #[test]
        fn byte_ranges_match_rust(data in payload(), x in any::<usize>(), y in any::<usize>()) {
            let (i,n) = range(data.len(),x,y);
            let src = format!("bytes a={};halt slice(a,callvalue(),{n});",literal(&data));
            run(&src,&[(i as u128,Returned(bytes(&data[i..i+n]))),((data.len()-n+1) as u128,Reverted(vec![]))]);
        }

        #[test]
        fn repeated_byte_operations(data in payload(), steps in prop::collection::vec((any::<bool>(),any::<u8>(),any::<u8>()),1..14)) {
            let mut src = format!("bytes a={};bytes old=a;",literal(&data));
            let mut out = data.clone();
            for (append,x,y) in steps {
                if append {
                    write!(src,"a=concat(a,{});",literal(&[x,y])).unwrap();
                    out.extend([x,y]);
                } else {
                    let (i,n) = range(out.len(),x.into(),y.into());
                    write!(src,"a=slice(a,{i},{n});").unwrap();
                    out=out[i..i+n].to_vec();
                }
            }
            src.push_str("halt concat(a,old);");
            out.extend(data);
            run(&src,&[(0,Returned(bytes(&out)))]);
        }

        #[test]
        fn byte_array_replacement_preserves_all_other_elements(items in prop::collection::vec(payload(),1..7), x in any::<usize>(), replacement in payload()) {
            let mut src = String::from("bytes[] a=bytes[]();");
            for (i,item) in items.iter().enumerate() {
                write!(src,"bytes v{i}={};push(a,v{i});",literal(item)).unwrap();
            }
            write!(src,"bytes[] old=a;bytes next={};a[callvalue()]=next;halt concat(old,a);",literal(&replacement)).unwrap();
            let i = x%items.len();
            let mut result: Vec<_> = items.iter().map(|v|bytes(v)).collect();
            result.extend_from_within(..);
            result[items.len()+i]=bytes(&replacement);
            run(&src,&[(i as u128,Returned(sequence(&result)))]);
        }

        #[test]
        fn byte_loop_hash_matches_concatenation(data in payload(), n in 0usize..13) {
            let src = format!("bytes step={};bytes b=0x;uint i=0;while{{if(i==callvalue()){{break;}}
            b=concat(b,step);i=i+1;}}halt keccak(b);",literal(&data));
            run(&src,&[(n as u128,Returned(bytes(&Keccak256::digest(data.repeat(n)))))]);
        }

        #[test]
        fn array_abi_encoding_uses_live_elements(xs in values(), ys in values()) {
            let src = format!("uint[] a={};uint[] b={};a=concat(a,b);push(a,42);pop(a);halt (uint256[]).encode(a);",array(&xs),array(&ys));
            let tokens = xs.into_iter().chain(ys).map(|n|ethabi::Token::Uint(n.into())).collect();
            run(&src,&[(0,Returned(bytes(&ethabi::encode(&[ethabi::Token::Array(tokens)]))))]);
        }

        #[test]
        fn effectful_push_and_pop_count(n in 0u128..10) {
            let src = counter("uint[] a=uint[]();uint i=0;while{if(i==callvalue()){break;}
            push(a,tick());if(i%2==1){pop(a);}i=i+1;}push(a,tick());halt a;");
            let expected: Vec<_> = (1..=n).step_by(2).chain([n+1]).collect();
            run(&src,&[(n,Returned(words(&expected)))]);
        }

        #[test]
        fn high_bits_cannot_wrap_into_live_region(xs in prop::collection::vec(any::<u128>(),1..7), bit in 32u32..256, low in 0usize..7) {
            let src = format!("uint[] a={};uint i=(1<<{bit})+callvalue();a[i]=9;halt a;",array(&xs));
            run(&src,&[((low%xs.len()) as u128,Reverted(vec![]))]);
        }

        #[test]
        fn external_echo_of_sliced_buffer(a in payload(), b in payload()) {
            let src = format!("bytes a={};bytes b={};bytes joined=concat(a,b);
            (bool ok,bytes out)=call({},0,slice(joined,callvalue(),len(b)));if(!ok){{revert;}}halt out;",
                literal(&a),literal(&b),literal(&runtime::ECHO));
            run(&src,&[(a.len() as u128,Returned(bytes(&b)))]);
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

    fn measure(source: &str, value: u128, expected: &[u8]) -> (Cost,engine::Effects) {
        let case = Case {
            name:source.into(),source:source.into(),value,expected:expected.to_vec(),
            native:vec![],hand:vec![],revert:false,calls:0,
        };
        let code = compile(source);
        let (metrics,effects) = fixture().env.measure(&case,"Mul",Some(&code));
        (Cost::read(&metrics),effects)
    }

    fn within(name: &str, actual: Cost, control: Cost, allowance: [u64;6]) {
        let cap = Cost(std::array::from_fn(|i| control.0[i]+allowance[i]));
        let issues = actual.excess(cap);
        assert!(issues.is_empty(),"{name}: {}\nactual {actual:?}, reference {control:?}",issues.join(", "));
    }

    fn equivalent(source: &str, control: &str, value: u128, expected: Vec<u8>, allowance: [u64;6]) {
        let (actual,effects) = measure(source,value,&expected);
        let (baseline,reference) = measure(control,value,&expected);
        assert_eq!(effects,reference,"{source}");
        within(source,actual,baseline,allowance);
    }

    #[test]
    fn benchmark_effects_and_regression_limits() {
        use mulc::{lexer::lex,parser::parse,sema::analyze,codegen::generate_typed};
        let f = fixture();
        let mut failures = vec![];
        let mut count = 0;
        for row in include_str!("fixtures/benchmark_baseline.txt").lines().skip(1) {
            let mut columns = row.split_ascii_whitespace();
            let name = columns.next().unwrap();
            let baseline = Cost(std::array::from_fn(|_| columns.next().unwrap().parse().unwrap()));
            let case = &f.cases[name];
            let ast = parse(&lex(&case.source).unwrap(),case.source.len()).unwrap();
            let typed = analyze(&ast,"main.mul",&f.imports).unwrap_or_else(|e| panic!("{name}: {e}"));
            let code = generate_typed(&typed).unwrap();
            let (_,native) = f.env.measure(case,"Solidity",None);
            let (manual,reference) = f.env.measure(case,"handwritten",Some(&case.hand));
            let (actual,effects) = f.env.measure(case,"Mul",Some(&code));
            assert_eq!(effects,reference,"{name}: V1 effects");
            assert_eq!(effects,native,"{name}: Solidity effects");
            let family = name.split('/').next().unwrap();
            let percent = match family {
                "pair" => 65,
                "array_literal" => 55,
                "reads" | "transfer" | "half" | "rollback" => 30,
                "batch" | "swap_v2" | "swap_v3" => 20,
                "grow" | "array_update" | "append_words" => 45,
                "middle" => 35,
                _ => 0,
            };
            let hand = Cost::read(&manual);
            let limit = Cost(std::array::from_fn(|i| {
                let old = baseline.0[i];
                if percent==0 { old+old.div_ceil(100) }
                else if i==5 { old }
                else { old-old.saturating_sub(hand.0[i])*percent/100 }
            }));
            let errors = Cost::read(&actual).excess(limit);
            if !errors.is_empty() { failures.push(format!("{name}: {}",errors.join(", "))); }
            count+=1;
        }
        assert_eq!(count,88);
        assert_eq!(f.cases.len(),count);
        assert!(failures.is_empty(),"{}",failures.join("\n"));
    }


    const GROW: &str = "uint[] xs=uint[]();uint i=0;while{if(i==callvalue()){break;}
    push(xs,i);i=i+1;}halt xs;";
    const APPEND: &str = "bytes b=0x;uint i=0;while{if(i==callvalue()){break;}
    b=concat(b,bytes(i));i=i+1;}halt b;";
    const REPLACE: &str = "uint[] xs=[0,1,2,3,4,5,6,7];uint i=0;while{if(i==callvalue()){break;}
    xs[3]=i;i=i+1;}halt xs;";
    const CHURN: &str = "uint[] xs=[7];uint i=0;uint sum=0;while{if(i==callvalue()){break;}
    push(xs,i);sum=sum+xs[1];pop(xs);i=i+1;}halt sum;";

    fn range_words(n: u128) -> Vec<u8> {
        words(&(0..n).collect::<Vec<_>>())
    }

    fn range_bytes(n: u128) -> Vec<u8> {
        bytes(&(0..n).flat_map(word).collect::<Vec<_>>())
    }

    fn overwritten(n: u128) -> Vec<u8> {
        words(&[0,1,2,if n==0 {3} else {n-1},4,5,6,7])
    }

    fn sum(n: u128) -> Vec<u8> {
        word(n*n.saturating_sub(1)/2)
    }

    fn scaling(source: &str, expected: fn(u128)->Vec<u8>, n: u128, gas: u64, peak: u64) {
        let (base,_) = measure(source,0,&expected(0));
        let (actual,_) = measure(source,n,&expected(n));
        let count = n as u64;
        let execution = 24000+gas*count;
        within(source,actual,base,[execution,execution,0,0,execution/3,512+peak*count]);
    }

    #[test]
    fn growth_has_bounded_cost_per_new_word() {
        for n in [1,8,16,32,64,96] { scaling(GROW,range_words,n,65000,192); }
    }

    #[test]
    fn byte_append_has_bounded_cost_per_word() {
        for n in [1,8,16,32,64,96] { scaling(APPEND,range_bytes,n,72000,192); }
    }

    #[test]
    fn overwrites_have_bounded_live_storage() {
        for n in [1,8,16,32,64] { scaling(REPLACE,overwritten,n,65000,0); }
    }

    #[test]
    fn push_pop_pairs_have_bounded_live_storage() {
        for n in [1,8,16,32,64] { scaling(CHURN,sum,n,135000,0); }
    }

    fn update_cost(len: usize, rounds: u128) {
        let mut items: Vec<_> = (0..len as u128).collect();
        let source = format!("uint[] a={};uint i=0;while{{if(i==callvalue()){{break;}}
        a[i%len(a)]=i+17;i=i+1;}}halt a;",array(&items));
        let (base,_) = measure(&source,0,&words(&items));
        for i in 0..rounds { items[i as usize%len]=i+17; }
        let (actual,_) = measure(&source,rounds,&words(&items));
        let gas = 25000+rounds as u64*85000;
        within(&source,actual,base,[gas,gas,0,0,gas/3,512]);
    }

    #[test]
    fn write_cost_does_not_scale_with_array_length() {
        for n in [1,4,16,32,64,128] { update_cost(n,16); }
    }

    #[test]
    fn growing_with_one_live_snapshot_keeps_old_payload() {
        let src = "uint[] a=[8,9];uint[] old=a;uint i=0;while{if(i==callvalue()){break;}
        push(a,i);i=i+1;}halt concat(old,a);";
        scaling(src,|n|words(&[vec![8,9,8,9],(0..n).collect()].concat()),48,75000,224);
    }

    #[test]
    fn two_independent_accumulators_grow_linearly() {
        let src = "uint[] a=uint[]();uint[] b=uint[]();uint i=0;while{if(i==callvalue()){break;}
        push(a,i);push(b,i+1);i=i+1;}halt concat(a,b);";
        scaling(src,|n|words(&(0..n).chain(1..=n).collect::<Vec<_>>()),48,120000,416);
    }

    #[test]
    fn pop_does_not_copy_each_remaining_prefix() {
        let mut xs: Vec<_> = (0..64).collect();
        let src = format!("uint[] a={};uint i=0;while{{if(i==callvalue()){{break;}}pop(a);i=i+1;}}halt a;",array(&xs));
        let (base,_) = measure(&src,0,&words(&xs));
        xs.truncate(8);
        let (actual,_) = measure(&src,56,&words(&xs));
        within(&src,actual,base,[3500000,3500000,0,0,1060000,512]);
    }

    fn literal_cost(xs: &[u128]) {
        let src = format!("uint[] a={};halt a;",array(xs));
        let cap = 2500+xs.len() as u64*40;
        let gas = 175000+xs.len() as u64*3000;
        let limit = Cost([21000+gas+cap*16+1000,gas,cap,cap*16+1000,gas/3,1536+xs.len() as u64*128]);
        let (actual,_) = measure(&src,0,&words(xs));
        within(&src,actual,limit,[0;6]);
    }

    #[test]
    fn literal_construction_has_small_marginal_cost() {
        for n in [1,8,16,32,64,128] { literal_cost(&(0..n).collect::<Vec<_>>()); }
    }

    fn middle(data: &[u8]) {
        let start = data.len()/4;
        let n = data.len()/2;
        let src = format!("bytes b={};halt slice(b,{start},{n});",literal(data));
        let case = Case {name:"middle".into(),source:src.clone(),value:0,
            expected:bytes(&data[start..start+n]),native:vec![],hand:hand::blob("middle",data),revert:false,calls:0};
        let env = &fixture().env;
        let (manual,reference) = env.measure(&case,"handwritten",Some(&case.hand));
        let (actual,effects) = env.measure(&case,"Mul",Some(&compile(&src)));
        assert_eq!(effects,reference);
        within(&src,Cost::read(&actual),Cost::read(&manual),[36000,30000,512,6000,9200,512]);
    }

    #[test]
    fn middle_slice_near_handwritten_cost() {
        for n in [0,1,19,20,31,32,33,63,64,65,256,1024,4096] {
            middle(&(0..n).map(|i|(i*73+19) as u8).collect::<Vec<_>>());
        }
    }

    const IDENTITY: [u64;6] = [9000,7200,144,1800,2200,224];

    #[test]
    fn full_byte_slice_near_identity() {
        equivalent("bytes b=bytes(callvalue());halt slice(b,0,len(b));",
            "bytes b=bytes(callvalue());halt b;",42,bytes(&word(42)),IDENTITY);
    }

    #[test]
    fn empty_byte_concat_near_identity() {
        for expr in ["concat(b,0x)","concat(0x,b)"] {
            equivalent(&format!("bytes b=bytes(callvalue());halt {expr};"),
                "bytes b=bytes(callvalue());halt b;",33,bytes(&word(33)),IDENTITY);
        }
    }

    #[test]
    fn empty_array_concat_near_identity() {
        for expr in ["concat(a,uint[]())","concat(uint[](),a)"] {
            equivalent(&format!("uint[] a=[1,callvalue()];halt {expr};"),
                "uint[] a=[1,callvalue()];halt a;",9,words(&[1,9]),IDENTITY);
        }
    }

    #[test]
    fn full_array_slice_near_identity() {
        equivalent("uint[] a=[callvalue(),2,3];halt slice(a,0,len(a));",
            "uint[] a=[callvalue(),2,3];halt a;",17,words(&[17,2,3]),IDENTITY);
    }

    #[test]
    fn adjacent_slices_reassemble_original() {
        equivalent("bytes b=bytes(callvalue());halt concat(slice(b,0,11),slice(b,11,21));",
            "bytes b=bytes(callvalue());halt b;",19,bytes(&word(19)),[42000,35000,650,7000,10500,448]);
    }

    #[test]
    fn nested_constant_ranges_near_single_slice() {
        equivalent("bytes b=bytes(callvalue());halt slice(slice(b,4,28),20,8);",
            "bytes b=bytes(callvalue());halt slice(b,24,8);",123,bytes(&word(123)[24..]),IDENTITY);
    }

    fn hash_pool() -> Vec<u8> {
        (0..544).map(|i| (i*73+17) as u8).collect()
    }

    fn chunk_overhead(width: usize, split: usize) -> [i128;6] {
        static PROGRAMS: OnceLock<(Vec<u8>,Vec<u8>)> = OnceLock::new();
        let (chunks,flat)=PROGRAMS.get_or_init(|| {
            let prefix=format!("bytes pool={};uint n=callvalue()/1024;uint k=callvalue()%1024;",
                literal(&hash_pool()));
            (compile(&format!("{prefix}halt uint(keccak(concat(slice(pool,0,k),slice(pool,k,n-k))));")),
             compile(&format!("{prefix}halt uint(keccak(slice(pool,0,n)));")))
        });
        let case=Case {name:format!("hash split {split}/{width}"),source:String::new(),
            value:(width*1024+split) as u128,expected:Keccak256::digest(&hash_pool()[..width]).to_vec(),
            hand:vec![],native:vec![],revert:false,calls:0};
        let (actual,effects)=fixture().env.measure(&case,"joined",Some(chunks));
        let (control,reference)=fixture().env.measure(&case,"flat",Some(flat));
        assert_eq!(effects,reference);
        let (a,b)=(Cost::read(&actual),Cost::read(&control));
        std::array::from_fn(|i|i128::from(a.0[i])-i128::from(b.0[i]))
    }

    fn chunk_growth(width: usize, split: usize) {
        static FIXED: OnceLock<[i128;6]> = OnceLock::new();
        let fixed=FIXED.get_or_init(||chunk_overhead(0,0));
        let delta=chunk_overhead(width,split);
        let words=width.div_ceil(32) as i128;
        let bounds=[2048+256*words,2048+256*words,0,0,768+96*words,96+64*words];
        for i in 0..6 {
            assert!(delta[i]-fixed[i]<=bounds[i],
                "split {split}/{width} {}: signed delta {delta:?}, fixed {fixed:?}",FIELDS[i]);
        }
    }

    #[test]
    fn marginal_hash_cost_excludes_fixed_chunk_preparation() {
        for width in [0,1,31,32,33,63,64,65,128,256,512] {
            for split in [0,width/2,width] {
                chunk_growth(width,split);
            }
        }
    }

    struct HashPrograms {
        flat: Vec<u8>,
        nested: Vec<u8>,
        retained: Vec<u8>,
        framed: Vec<u8>,
        wrapped: Vec<u8>,
    }

    impl HashPrograms {
        fn new() -> Self {
            let prefix=format!("bytes pool={};uint start=callvalue()%16;uint n=(callvalue()/16)%1024;",
                literal(&hash_pool()));
            let nested="slice(slice(pool,start,n+7),7,n)";
            Self {
                flat:compile(&format!("{prefix}halt uint(keccak(slice(pool,start+7,n)));")),
                nested:compile(&format!("{prefix}halt uint(keccak({nested}));")),
                retained:compile(&format!("{prefix}bytes saved={nested};uint digest=uint(keccak(saved));
                    if(callvalue()>=16384){{halt concat(bytes(digest),saved);}}halt digest;")),
                framed:compile(&format!("{prefix}halt keccak({nested});")),
                wrapped:compile(&format!("{prefix}halt bytes(uint(keccak({nested})));")),
            }
        }

        fn compare(&self, start: usize, n: usize) {
            let pool=hash_pool();
            let window=&pool[start+7..start+7+n];
            let digest=Keccak256::digest(window).to_vec();
            let value=(n*16+start) as u128;
            let run=|name:&str,code:&[u8],value:u128,expected:Vec<u8>| {
                let case=Case {name:format!("{name} {start}/{n}"),source:String::new(),value,expected,
                    native:vec![],hand:vec![],revert:false,calls:0};
                let (metrics,effects)=fixture().env.measure(&case,"Mul",Some(code));
                (Cost::read(&metrics),effects)
            };
            let (flat,reference)=run("flat",&self.flat,value,digest.clone());
            let (nested,effects)=run("nested",&self.nested,value,digest.clone());
            assert_eq!(effects,reference);
            let (retained,effects)=run("retained",&self.retained,value,digest.clone());
            assert_eq!(effects,reference);
            run("saved window",&self.retained,value+16384,
                bytes(&[digest.as_slice(),window].concat()));
            let (framed,effects)=run("framed",&self.framed,value,bytes(&digest));
            assert_eq!(effects,reference);
            let (wrapped,effects)=run("wrapped",&self.wrapped,value,bytes(&digest));
            assert_eq!(effects,reference);
            within("nested range",nested,flat,[60_000,50_000,800,10_000,15_000,256]);
            within("digest wrapping",wrapped,framed,[35_000,30_000,400,5_000,9_000,192]);
            assert!(nested.0[1]<=retained.0[1] && nested.0[5]<=retained.0[5],
                "window {start}/{n}: hash-only {nested:?} vs retained {retained:?}");
        }
    }

    #[test]
    fn runtime_hashes_at_padding_boundaries() {
        let programs=HashPrograms::new();
        for n in [0,1,31,32,33,63,64,65,127,128,129,256,512] {
            for start in [0,15] {
                programs.compare(start,n);
            }
        }
    }

    #[test]
    fn malformed_runtime_hash_ranges_revert_after_transfer() {
        let env=&fixture().env;
        let prefix=format!("address token={:#x};
            (bool ok,bytes reply)=call(token,0,concat(0xa9059cbb,(address,uint256).encode(caller(),7)));
            if(!ok){{revert 'failed';}}
            bytes pool={};uint n=callvalue();",env.asset,literal(&hash_pool()));
        for (expression,invalid) in [
            ("slice(slice(pool,0,n),4,2)",[5,545]),
            ("slice(slice(pool,1,5),0,n)",[6,544]),
        ] {
            let source=format!("{prefix}halt uint(keccak({expression}));");
            let code=compile(&source);
            for value in invalid.into_iter().chain([1u128<<64]) {
                let case=Case {name:expression.into(),source:source.clone(),value,expected:vec![],
                    native:vec![],hand:vec![],revert:true,calls:1};
                let (metrics,_)=env.measure(&case,"Mul",Some(&code));
                assert_eq!(metrics["logs"],0);
                assert_eq!(metrics["storage_changes"],0);
            }
        }
    }

    #[test]
    fn late_bounds_failure_rolls_back_transfer() {
        let env = &fixture().env;
        let src = format!("address token={:#x};uint[] a=[1,2];pop(a);
        (bool ok,bytes reply)=call(token,0,concat(0xa9059cbb,(address,uint256).encode(caller(),7)));
        if(!ok){{revert 'failed';}}a[callvalue()]=9;halt a;",env.asset);
        let code = compile(&src);
        for (value,expected,revert) in [(0,words(&[9]),false),(1,vec![],true)] {
            let case = Case {name:"transfer then write".into(),source:src.clone(),value,expected,
                native:vec![],hand:vec![],revert,calls:1};
            let (metrics,_) = env.measure(&case,"Mul",Some(&code));
            assert_eq!(metrics["logs"].as_u64(),Some(if revert {0} else {1}));
            if !revert { assert!(metrics["storage_changes"].as_u64().unwrap()>0); }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases:16, max_shrink_iters:12, failure_persistence:None, ..Default::default() })]

        #[test]
        fn arbitrary_chunk_overhead(width in 0usize..=544, split in 0usize..=544) {
            chunk_growth(width,split%(width+1));
        }

        #[test]
        fn arbitrary_runtime_hash_windows(start in 0usize..16, n in 0usize..=512) {
            static PROGRAMS: OnceLock<HashPrograms> = OnceLock::new();
            PROGRAMS.get_or_init(HashPrograms::new).compare(start,n);
        }

        #[test]
        fn arbitrary_growth(n in 1u128..65) {
            scaling(GROW,range_words,n,65000,192);
        }

        #[test]
        fn arbitrary_byte_append(n in 1u128..65) {
            scaling(APPEND,range_bytes,n,72000,192);
        }

        #[test]
        fn arbitrary_overwrites(len in 1usize..65, rounds in 1u128..33) {
            update_cost(len,rounds);
        }

        #[test]
        fn arbitrary_push_pop_cycles(n in 1u128..49) {
            scaling(CHURN,sum,n,135000,0);
        }

        #[test]
        fn arbitrary_literals(xs in prop::collection::vec(any::<u128>(),1..65)) {
            literal_cost(&xs);
        }

        #[test]
        fn arbitrary_slice_vs_handwritten(data in prop::collection::vec(any::<u8>(),0..1025)) {
            middle(&data);
        }

        #[test]
        fn arbitrary_identity_concat(v in 0u128..100000, left in any::<bool>()) {
            let expr = if left {"concat(0x,b)"} else {"concat(b,0x)"};
            equivalent(&format!("bytes b=bytes(callvalue());halt {expr};"),
                "bytes b=bytes(callvalue());halt b;",v,bytes(&word(v)),IDENTITY);
        }
    }

    mod budget_checks {
        include!("common/cost.rs");
    }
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
