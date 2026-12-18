mod common;
#[path = "common/runtime.rs"]
mod runtime;

use common::Workspace;
use mulc::{codegen, compile, lexer, parser, sema};
use runtime::{execute, Outcome, Outcome::{Returned, Reverted}};
use std::collections::BTreeMap;
use std::fs;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn word(n: u128) -> Vec<u8> {
    let mut bytes = vec![0; 16];
    bytes.extend(n.to_be_bytes());
    bytes
}

fn signed(n: i128) -> Vec<u8> {
    let mut bytes = vec![if n < 0 { 255 } else { 0 }; 16];
    bytes.extend(n.to_be_bytes());
    bytes
}

fn prefix(n: usize, data: &[u8]) -> Vec<u8> {
    let mut result = u32::try_from(n).unwrap().to_le_bytes().to_vec();
    result.extend(data);
    result
}

fn bytes(data: &[u8]) -> Vec<u8> {
    prefix(data.len(), data)
}

fn literal(data: &[u8]) -> String {
    format!("0x{}", revm::primitives::hex::encode(data))
}

fn program(source: &str) -> mulc::ast::Program {
    let tokens = lexer::lex(source).unwrap_or_else(|e| panic!("invalid lexer fixture {source:?}: {e}"));
    parser::parse(&tokens, source.len()).unwrap_or_else(|e| panic!("invalid parser fixture {source:?}: {e}"))
}

fn emit(source: &str, imports: &[(&str, &str)]) -> Vec<u8> {
    let files: BTreeMap<_, _> = imports.iter()
        .map(|(file, text)| (file.to_string(), text.to_string())).collect();
    let ast = program(source);
    let analysis = sema::analyze(&ast, "main.mul", &files)
        .unwrap_or_else(|e| panic!("expected semantic acceptance of {source:?}: {e}"));
    let code = codegen::generate_typed(&analysis)
        .unwrap_or_else(|e| panic!("accepted program failed generation {source:?}: {e:#}"));
    assert!(!code.is_empty(), "empty bytecode for {source:?}");
    code
}

fn expect(source: &str, value: u128, expected: Outcome) {
    let code = compile(source).unwrap_or_else(|e| panic!("rejected {source:?}: {e:#}"));
    assert_eq!(execute(&code, value), expected, "{source} with callvalue={value}");
}

fn rejected(source: &str, kind: sema::ErrorKind) {
    let ast = program(source);
    let err = sema::analyze(&ast, "main.mul", &BTreeMap::new()).unwrap_err();
    assert_eq!(err.kind, kind, "{source}: {err}");
    assert!(source.get(err.span).is_some());
    assert!(compile(source).is_err(), "CLI pipeline accepted {source}");
}

fn isolated(dir: &Workspace, mut command: Command) -> Output {
    let mut child = command.current_dir(&dir.0)
        .stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("compiler exceeded 15 seconds");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.code().is_some(), "abnormal exit: {output:?}");
    assert!(!String::from_utf8_lossy(&output.stderr).contains("panicked at"), "{output:?}");
    output
}

fn child_compile(source: &str) -> Vec<u8> {
    let dir = Workspace::new();
    fs::write(dir.0.join("main.mul"), source).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_mulc"));
    command.args(["main.mul", "out.bin"]);
    let output = isolated(&dir, command);
    assert!(output.status.success(), "{source}: {output:?}");
    let code = fs::read(dir.0.join("out.bin")).unwrap();
    assert!(!code.is_empty());
    code
}

macro_rules! cases {
    ($($name:ident: $source:expr, $input:expr => $expected:expr);+ $(;)?) => {
        $(
            #[test]
            fn $name() {
                expect($source, $input, $expected);
            }
        )+
    };
}

mod effects {
    use super::*;

    pub(super) fn counter(body: &str) -> String {
        format!("fn tick()->uint {{
        (bool ok,bytes data)=call({},0,0x);
        if(!ok){{revert 'counter';}}
        return uint(data);
    }}
    {body}", literal(&runtime::COUNTER))
    }

    cases! {
        array_length_evaluates_elements: &counter("uint n=len([tick(),tick()]); halt n*10+tick();"), 0 => Returned(word(23));
        fixed_array_length_evaluates_producer: &counter("fn pair()->uint[2]{return [tick(),tick()];} uint n=len(pair()); halt tick();"), 0 => Returned(word(3));
        hash_length_evaluates_operand: &counter("uint n=len(keccak(bytes(tick()))); halt n+tick();"), 0 => Returned(word(34));
        blockhash_length_evaluates_operand: &counter("uint n=len(blockhash(tick())); halt tick();"), 0 => Returned(word(2));
        codehash_length_evaluates_operand: &counter("fn target()->address{tick();return self();} uint n=len(extcodehash(target())); halt tick();"), 0 => Returned(word(2));
        constant_parent_keeps_child_effect: &counter("uint x=(len([tick()])+1)*3; halt x+tick();"), 0 => Returned(word(8));
        folded_comparison_keeps_effect: &counter("if(len([tick()])==1){halt tick();}revert;"), 0 => Returned(word(2));
        folded_operand_keeps_required_lhs: &counter("bool b=len([tick()])==1 || tick()>0; halt tick();"), 0 => Returned(word(2));
        skipped_and_has_no_effect: &counter("bool b=false && tick()>0; halt tick();"), 0 => Returned(word(1));
        skipped_or_has_no_effect: &counter("bool b=true || tick()>0; halt tick();"), 0 => Returned(word(1));
        required_rhs_runs_once: &counter("bool b=callvalue()==0 && tick()>0; halt tick();"), 0 => Returned(word(2));
        discarded_call_keeps_effect: &counter("tick(); tick(); halt tick();"), 0 => Returned(word(3));
        binary_left_before_right: &counter("halt tick()*10+tick();"), 0 => Returned(word(12));
        call_arguments_left_to_right: &counter("fn f(uint x,uint y)->uint{return x*10+y;} halt f(tick(),tick());"), 0 => Returned(word(12));
        nested_calls_do_not_repeat_arguments: &counter("fn twice(uint x)->uint{return x+x;} halt twice(tick())*10+tick();"), 0 => Returned(word(22));
        struct_fields_left_to_right: &counter("struct P {uint x;uint y;} P p=P(tick(),tick()); halt p.x*10+p.y;"), 0 => Returned(word(12));
        array_elements_left_to_right: &counter("uint[] a=[tick(),tick()]; halt a[0]*10+a[1];"), 0 => Returned(word(12));
        tuple_return_left_to_right: &counter("fn pair()->(uint a,uint b){return (tick(),tick());} (uint x,uint y)=pair(); halt x*10+y;"), 0 => Returned(word(12));
        assignment_index_before_rhs: &counter("uint[] a=[0,0]; a[tick()-1]=tick(); halt a[0]*10+tick();"), 0 => Returned(word(23));
        push_index_before_value: &counter("uint[][] a=[[0],[0]];push(a[tick()-1],tick());halt a[0][1]*10+tick();"), 0 => Returned(word(23));
        pop_evaluates_index_once: &counter("uint[][] a=[[1,2],[3,4]];pop(a[tick()-1]);halt len(a[0])*10+tick();"), 0 => Returned(word(12));
        abi_arguments_in_source_order: &counter("bytes b=(uint256,uint256).encode(tick(),tick());(uint x,uint y)=(uint256,uint256).decode(b);halt x*10+y;"), 0 => Returned(word(12));
        folded_length_keeps_divisor_check: "halt len([1/callvalue()]);", 0 => Reverted(vec![]);
        folded_length_keeps_modulo_check: "halt len([1%callvalue()]);", 0 => Reverted(vec![]);
        folded_length_keeps_cast_check: "halt len([uint(slice('abc',0,callvalue()))]);", 2 => Reverted(vec![]);
        folded_length_keeps_index_check: "uint[] a=[7]; halt len([a[callvalue()]]);", 1 => Reverted(vec![]);
        folded_length_keeps_slice_check: "halt len(keccak(slice('abc',callvalue(),1)));", 3 => Reverted(vec![]);
        folded_length_keeps_abi_check: "halt len(keccak((uint8).encode(callvalue())));", 256 => Reverted(vec![]);
        folded_length_keeps_explicit_revert: "fn f()->uint{revert 'stop';} halt len([f()]);", 0 => Reverted(bytes(b"stop"));
        folded_length_keeps_nested_halt: "fn f()->uint{halt 77;} halt len([f()]);", 0 => Returned(word(77));
        first_failure_wins: "fn a()->uint{revert 'left';}fn b()->uint{revert 'right';} halt a()+b();", 0 => Reverted(bytes(b"left"));
        unused_branch_does_not_revert: "if(callvalue()==0){halt 7;} halt len([1/callvalue()]);", 0 => Returned(word(7));
        short_circuit_skips_bad_index: "uint[] a=uint[](); halt true || a[0]==1;", 0 => Returned(vec![1]);
        eager_bitwise_and_keeps_revert: "halt false & (1/callvalue()==0);", 0 => Reverted(vec![]);
        fold_inside_loop_preserves_each_iteration: &counter("uint i=0;while{if(i==callvalue()){break;}i=i+len([tick()]);} halt tick();"), 4 => Returned(word(5));
    }

    #[test]
    fn same_fold_candidate_succeeds_or_reverts_at_runtime() {
        let code = emit("halt len([100/callvalue()]);", &[]);
        assert_eq!(execute(&code, 10), Returned(word(1)));
        assert_eq!(execute(&code, 0), Reverted(vec![]));
    }
}

mod composites {
    use super::*;

    pub(super) const NODE: &str = "struct Node {uint id; Node[] children;}";

    pub(super) fn node(id: u128, children: &[Vec<u8>]) -> Vec<u8> {
        bytes(&[word(id), prefix(children.len(), &children.concat())].concat())
    }

    pub(super) fn tree(body: &str) -> Vec<u8> {
        child_compile(&format!("{NODE} {body}"))
    }

    #[test]
    fn recursive_leaf_has_finite_serialization() {
        let code = tree("halt Node(callvalue(),Node[]());");
        assert_eq!(execute(&code, 9), Returned(node(9, &[])));
    }

    #[test]
    fn recursive_tree_preserves_siblings_and_depth() {
        let code = tree("Node leaf=Node(3,Node[]()); Node branch=Node(2,[leaf]);
        halt Node(1,[branch,Node(4,Node[]())]);");
        let branch = node(2, &[node(3, &[])]);
        assert_eq!(execute(&code, 0), Returned(node(1, &[branch, node(4, &[])])));
    }

    #[test]
    fn recursive_value_in_revert_uses_same_layout() {
        let code = tree("revert Node(1,[Node(2,Node[]())]);");
        assert_eq!(execute(&code, 0), Reverted(node(1, &[node(2, &[])])));
    }

    #[test]
    fn recursive_equality_compares_all_descendants() {
        let code = tree("Node a=Node(1,[Node(2,Node[]())]);
        Node b=Node(1,[Node(callvalue(),Node[]())]); halt a==b;");
        assert_eq!(execute(&code, 2), Returned(vec![1]));
        assert_eq!(execute(&code, 3), Returned(vec![0]));
    }

    #[test]
    fn recursive_equality_distinguishes_child_count() {
        let code = tree("Node a=Node(1,Node[]());Node b=a;push(b.children,a);halt a!=b;");
        assert_eq!(execute(&code, 0), Returned(vec![1]));
    }

    #[test]
    fn recursive_copy_mutation_preserves_original_descendant() {
        let code = tree("Node a=Node(1,[Node(2,Node[]())]); Node b=a;
        b.children[0].id=9; push(b.children,Node(3,Node[]())); halt a;");
        assert_eq!(execute(&code, 0), Returned(node(1, &[node(2, &[])])));
    }

    #[test]
    fn recursive_array_return_has_count_then_framed_elements() {
        let code = tree("Node[] xs=Node[]();push(xs,Node(5,Node[]()));halt xs;");
        assert_eq!(execute(&code, 0), Returned(prefix(1, &node(5, &[]))));
    }

    #[test]
    fn mutually_recursive_field_layout_terminates_at_empty_sequence() {
        let code = child_compile("struct A {B b;} struct B {A[] back;} halt A(B(A[]()));");
        assert_eq!(execute(&code, 0), Returned(bytes(&bytes(&prefix(0, &[])))));
    }

    #[test]
    fn recursive_functions_can_traverse_recursive_values() {
        let code = tree("fn sum(Node n)->uint{
        uint total=n.id; uint i=0;
        while{if(i==len(n.children)){break;} total=total+sum(n.children[i]); i=i+1;}
        return total;
    }
    Node x=Node(1,[Node(2,[Node(3,Node[]())]),Node(4,Node[]())]); halt sum(x);");
        assert_eq!(execute(&code, 0), Returned(word(10)));
    }

    #[test]
    fn serialization_uses_runtime_depth() {
        let code = tree("Node root=Node(0,Node[]()); uint i=0;
        while{if(i==callvalue()){break;} i=i+1; root=Node(i,[root]);} halt root;");
        for depth in [0, 1, 4, 9] {
            let mut expected = node(0, &[]);
            for id in 1..=depth {
                expected = node(id, &[expected]);
            }
            assert_eq!(execute(&code, depth), Returned(expected));
        }
    }

    cases! {
        dynamic_locals_across_continue_and_break: "uint i=0; bytes out=0x;
        while{bytes part=concat('abc',out); if(i==callvalue()){break;}
        i=i+1; if(i%2==0){continue;} out=concat(out,slice(part,0,1));} halt out;", 7 => Returned(bytes(b"aaaa"));
        nested_return_preserves_dynamic_arguments: "fn f(bytes x,uint n)->bytes{
        if(n==0){return x;} bytes suffix=slice(x,0,1);
        return concat(f(concat(x,'b'),n-1),suffix);}
        halt f('a',callvalue());", 4 => Returned(bytes(b"abbbbaaaa"));
        fixed_array_of_dynamic_structs: "struct S {bytes b;} S[2] a=[S('a'),S('bc')]; halt a;", 0 =>
            Returned(bytes(&[bytes(&bytes(b"a")),bytes(&bytes(b"bc"))].concat()));
        independent_copies_after_nested_pop: "uint[][] a=[[1,2],[3]];uint[][] b=a;pop(b[0]);halt a[0][1];", 0 => Returned(word(2));
        array_update_reads_old_rhs: "bytes[] a=['a','bc'];a[0]=concat(a[1],a[0]);halt a[0];", 0 => Returned(bytes(b"bca"));
        dynamic_tuple_across_recursive_calls: "fn f(uint n,bytes b)->(uint k,bytes out){
        if(n==0){return (1,b);} (uint x,bytes y)=f(n-1,concat(b,'x'));return (x+1,y);}
        (uint steps,bytes data)=f(callvalue(),0x); halt steps*10+len(data);", 5 => Returned(word(65));
    }
}

mod pipeline {
    use super::*;
    use sema::ErrorKind::*;

    pub(super) fn linked(source: &str, imports: &[(&str,&str)], input: u128, expected: Outcome) {
        let generated = emit(source, imports);
        let dir = Workspace::new();
        for &(path, text) in imports {
            let path = dir.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        fs::write(dir.0.join("main.mul"), source).unwrap();
        let result = dir.run(&["main.mul","out.bin"]);
        assert!(result.status.success(), "{source}: {result:?}");
        let published = fs::read(dir.0.join("out.bin")).unwrap();
        assert_eq!(execute(&generated,input),expected,"direct pipeline");
        assert_eq!(execute(&published,input),expected,"published binary");
    }

    #[test]
    fn normalized_imports_share_nominal_type_identity() {
        linked("import a from 'lib/types.mul';import b from './lib/../lib/types.mul';
        a.Box x=b.Box(callvalue());halt a.get(x);", &[
            ("lib/types.mul","export struct Box {uint n;} export fn get(Box b)->uint{return b.n;}"),
        ], 23, Returned(word(23)));
    }

    #[test]
    fn identical_export_names_do_not_cross_link() {
        linked("import a from 'a.mul';import b from 'b.mul';halt a.run(1)*10+b.run(1);", &[
            ("a.mul","fn step(uint x)->uint{return x+1;}export fn run(uint x)->uint{return step(x);}"),
            ("b.mul","fn step(uint x)->uint{return x+2;}export fn run(uint x)->uint{return step(x);}"),
        ],0,Returned(word(23)));
    }

    #[test]
    fn imported_overload_resolves_by_full_qualified_type() {
        linked("import a from 'a.mul'; import b from 'b.mul'; import c from 'c.mul';
        halt c.pick(a.S(1))*10+c.pick(b.S(1));", &[
            ("a.mul","export struct S {uint n;}"),
            ("b.mul","export struct S {uint n;}"),
            ("c.mul","import first from 'a.mul';import second from 'b.mul';
            export fn pick(first.S x)->uint{return 1;} export fn pick(second.S x)->uint{return 2;}"),
        ],0,Returned(word(12)));
    }

    #[test]
    fn qualified_nested_arrays_link_across_files() {
        linked("import m from 'lib/m.mul';import t from 'types.mul';
        t.S[] xs=[t.S(7),t.S(8)]; halt m.select(xs,callvalue());", &[
            ("lib/m.mul","import t from '../types.mul';export fn select(t.S[] xs,uint i)->uint{return xs[i].n;}"),
            ("types.mul","export struct S {uint n;}"),
        ],1,Returned(word(8)));
    }

    #[test]
    fn later_failed_overload_cannot_change_argument_types() {
        for declarations in [
            "fn f(uint x,bool y)->uint{return x;} fn f(sint x,bytes y)->uint{return 99;}",
            "fn f(sint x,bytes y)->uint{return 99;} fn f(uint x,bool y)->uint{return x;}",
        ] {
            let source = format!("{declarations} halt f(7,true);");
            assert_eq!(execute(&emit(&source,&[]),0),Returned(word(7)));
        }
    }

    #[test]
    fn overload_resolution_does_not_depend_on_return_context() {
        rejected("fn f(uint x)->bool{return true;}fn f(sint x)->uint{return 0;}bool b=f(1);", AmbiguousOverload);
    }

    #[test]
    fn ambiguous_twenty_byte_literal_needs_context() {
        rejected("fn f(address a){}fn f(bytes b){} f(0x00112233445566778899aabbccddeeff00112233);", AmbiguousOverload);
    }

    #[test]
    fn nested_mutation_requires_a_writable_root() {
        for source in [
            "struct S {uint[] a;} push(S(uint[]()).a,1);",
            "fn rows()->uint[][]{return [[1]];}pop(rows()[0]);",
            "push([[1]][0],2);",
        ] {
            rejected(source, TypeMismatch);
        }
    }

    #[test]
    fn self_referential_types_have_no_finite_abi_signature() {
        rejected("struct S {S[] children;} S x=S(S[]()); halt (S).encode(x);", InvalidAbiType);
    }

    #[test]
    fn invalid_non_dynamic_type_cycles_are_diagnostics() {
        for source in [
            "struct A {A selfRef;}",
            "struct A {B[2] bs;}struct B {A a;}",
            "struct A {B b;}struct B {C c;}struct C {A a;}",
        ] {
            rejected(source, RecursiveType);
        }
    }

    #[test]
    fn overdeep_expression_fails_cleanly_and_preserves_output() {
        let dir = Workspace::new();
        let source = format!("halt {}1{};", "(".repeat(256), ")".repeat(256));
        fs::write(dir.0.join("main.mul"),source).unwrap();
        fs::write(dir.0.join("out.bin"),b"previous").unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_mulc"));
        command.args(["main.mul","out.bin"]);
        let result = isolated(&dir,command);
        assert_eq!(result.status.code(),Some(1),"{result:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("main.mul"));
        assert_eq!(fs::read(dir.0.join("out.bin")).unwrap(),b"previous");
    }

    #[test]
    fn many_source_modules_keep_each_import_context() {
        let dir = Workspace::new();
        for i in 0..32 {
            let text = if i==31 {
                "export fn f()->uint{return 1;}".to_owned()
            } else {
                format!("import m from 'm{}.mul'; export fn f()->uint{{return m.f()+1;}}",i+1)
            };
            fs::write(dir.0.join(format!("m{i}.mul")),text).unwrap();
        }
        fs::write(dir.0.join("main.mul"),"import m from 'm0.mul'; halt m.f();").unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_mulc"));
        command.args(["main.mul","out.bin"]);
        let result = isolated(&dir,command);
        assert!(result.status.success(),"{result:?}");
        let code = fs::read(dir.0.join("out.bin")).unwrap();
        assert_eq!(execute(&code,0),Returned(word(32)));
    }
}

mod arithmetic {
    use super::*;

    pub(super) const MAX: &str = "115792089237316195423570985008687907853269984665640564039457584007913129639935";
    pub(super) const MIN: &str = "-57896044618658097711785492504343953926634992332820282019728792003956564819968";
    pub(super) const SIGNED_MAX: &str = "57896044618658097711785492504343953926634992332820282019728792003956564819967";

    fn minimum() -> Vec<u8> {
        let mut out = vec![0;32];
        out[0] = 128;
        out
    }

    pub(super) fn equivalent(folded: &str, dynamic: &str, value: u128, expected: Outcome) {
        let static_code = emit(folded, &[]);
        let runtime_code = emit(dynamic, &[]);
        assert_eq!(execute(&static_code,value),expected,"constant case {folded}");
        assert_eq!(execute(&runtime_code,value),expected,"runtime case {dynamic}");
    }

    #[test]
    fn unsigned_wrap_at_256_bits() {
        equivalent(&format!("halt {MAX}+1;"), &format!("halt {MAX}+callvalue();"),1,Returned(word(0)));
        equivalent("halt 0-1;","halt 0-callvalue();",1,Returned(vec![255;32]));
        equivalent(&format!("halt {MAX}*{MAX};"),"uint x=callvalue()-1; halt x*x;",0,Returned(word(1)));
    }

    #[test]
    fn signed_min_divided_by_negative_one_wraps() {
        equivalent(&format!("halt {MIN}/-1;"), &format!("halt {MIN}/-sint(callvalue());"),1,Returned(minimum()));
    }

    #[test]
    fn signed_min_remainder_and_negation() {
        equivalent(&format!("halt {MIN}%-1;"), &format!("halt {MIN}%-sint(callvalue());"),1,Returned(word(0)));
        equivalent(&format!("halt -({MIN});"),"sint x=sint(1<<callvalue()); halt -x;",255,Returned(minimum()));
    }

    #[test]
    fn signed_addition_crosses_sign_bit() {
        equivalent(&format!("sint a={SIGNED_MAX}+1;halt a;"),
            &format!("sint a={SIGNED_MAX}+sint(callvalue());halt a;"),1,Returned(minimum()));
    }

    #[test]
    fn signed_right_shift_is_arithmetic_and_masked() {
        for n in [0u128,1,7,8,255,256,257,511,512] {
            let expected = if n%256>=127 { -1 } else { -129i128 >> (n%256) };
            equivalent(&format!("halt -129>>sint({n});"),"halt -129>>sint(callvalue());",n,Returned(signed(expected)));
        }
    }

    #[test]
    fn zero_divisor_is_a_runtime_revert_even_for_constants() {
        for (literal,dynamic) in [
            ("halt 7/0;","halt 7/callvalue();"),
            ("halt 7%0;","halt 7%callvalue();"),
            ("halt -7/sint(0);","halt -7/sint(callvalue());"),
            ("halt -7%sint(0);","halt -7%sint(callvalue());"),
        ] {
            equivalent(literal,dynamic,0,Reverted(vec![]));
        }
    }

    #[test]
    fn unsigned_division_and_order_preserve_high_bit() {
        let mut half = vec![255;32];
        half[0] = 127;
        equivalent(&format!("halt {MAX}/2;"),"halt (callvalue()-1)/2;",0,Returned(half));
        equivalent(&format!("halt {MAX}>1;"),"halt (callvalue()-1)>1;",0,Returned(vec![1]));
    }

    #[test]
    fn exact_integer_limits_are_distinct_from_out_of_range_literals() {
        use sema::ErrorKind::LiteralOutOfRange;
        rejected("halt 115792089237316195423570985008687907853269984665640564039457584007913129639936;",LiteralOutOfRange);
        rejected("halt -57896044618658097711785492504343953926634992332820282019728792003956564819969;",LiteralOutOfRange);
        rejected("sint x=57896044618658097711785492504343953926634992332820282019728792003956564819968;",LiteralOutOfRange);
    }

    cases! {
        zero_power_zero: "halt callvalue()**0;",0 => Returned(word(1));
        high_power_wrap: "halt 2**callvalue();",256 => Returned(word(0));
        exponent_has_full_width: "halt 2**(1<<callvalue());",8 => Returned(word(0));
        uint_to_signed_reinterpretation: "halt sint(callvalue()-1)<sint(0);",0 => Returned(vec![1]);
        large_slice_index_never_truncates: "halt slice('abc',callvalue(),1);",4294967296 => Reverted(vec![]);
        large_array_index_never_truncates: "uint[] a=[1];halt a[callvalue()];",4294967296 => Reverted(vec![]);
        overflowing_slice_length: "halt slice('abc',1,callvalue()-1);",0 => Reverted(vec![]);
        full_width_slice_end: "halt slice('abc',3,0);",0 => Returned(bytes(b""));
        huge_code_offset_zero_fills: "halt extcodecopy(self(),callvalue(),1);",4294967296 => Returned(bytes(&[0]));
        runtime_short_bytes_cast: "halt uint(0x01);",0 => Reverted(vec![]);
        high_address_is_unsigned: "address a=0xffffffffffffffffffffffffffffffffffffffff;halt a>self();",0 => Returned(vec![1]);
    }
}

mod abi {
    use super::*;
    use ethabi::{encode, Token};

    pub(super) fn decode_bytes(raw: &[u8], expected: Outcome) {
        let source = format!("bytes raw={};bytes b=(bytes).decode(raw);halt b;",literal(raw));
        expect(&source,0,expected);
    }

    fn decode_pair(raw: &[u8], expected: Outcome) {
        let source = format!("bytes raw={};(bytes a,bytes b)=(bytes,bytes).decode(raw);halt concat(a,b);",literal(raw));
        expect(&source,0,expected);
    }

    #[test]
    fn canonical_dynamic_payloads_decode() {
        for data in [vec![],vec![0],vec![255;31],vec![1;32],vec![2;33]] {
            decode_bytes(&encode(&[Token::Bytes(data.clone())]),Returned(bytes(&data)));
        }
    }

    #[test]
    fn decoder_checks_complete_head_and_tail_before_narrowing_offsets() {
        for raw in [
            vec![], vec![0;31], word(32), [word(32),vec![255;32]].concat(),
            [vec![255;32],word(0)].concat(), [word(1u128<<32),word(0)].concat(),
            [word(32),word(1u128<<32)].concat(), [word(32),word(1),vec![1;31]].concat(),
            [word(0),word(0)].concat(), [word(33),vec![0;64]].concat(),
        ] {
            decode_bytes(&raw,Reverted(vec![]));
        }
    }

    #[test]
    fn fixed_bytes_dirty_padding_reverts() {
        let mut raw = encode(&[Token::FixedBytes(vec![0xab,0xcd])]);
        raw[31] = 1;
        expect(&format!("bytes b=(bytes2).decode({});halt b;",literal(&raw)),0,Reverted(vec![]));
    }

    #[test]
    fn address_high_bits_revert() {
        let mut raw = encode(&[Token::Address(runtime::USER.into())]);
        raw[0] = 1;
        expect(&format!("address a=(address).decode({});halt a;",literal(&raw)),0,Reverted(vec![]));
    }

    #[test]
    fn nested_array_offsets_are_relative_to_element_head() {
        let mut raw = encode(&[Token::Array(vec![Token::Bytes(vec![1]),Token::Bytes(vec![2])])]);
        raw[64..96].copy_from_slice(&word(32));
        expect(&format!("bytes[] a=(bytes[]).decode({});halt a;",literal(&raw)),0,Reverted(vec![]));
    }

    #[test]
    fn huge_dynamic_array_count_reverts_before_allocation() {
        let raw = [word(32),vec![255;32]].concat();
        expect(&format!("uint[] a=(uint256[]).decode({});halt a;",literal(&raw)),0,Reverted(vec![]));
    }

    mod canonical_policy {
        use super::*;

        #[test]
        fn dynamic_bytes_reject_nonzero_right_padding() {
            let mut raw = encode(&[Token::Bytes(vec![7])]);
            raw[95] = 1;
            decode_bytes(&raw,Reverted(vec![]));
        }

        #[test]
        fn string_rejects_nonzero_right_padding() {
            let mut raw = encode(&[Token::String("a".into())]);
            raw[65] = 255;
            expect(&format!("bytes s=(string).decode({});halt s;",literal(&raw)),0,Reverted(vec![]));
        }

        #[test]
        fn trailing_full_word_is_not_part_of_tuple() {
            let mut raw = encode(&[Token::Bytes(vec![9])]);
            raw.extend(word(0));
            decode_bytes(&raw,Reverted(vec![]));
        }

        #[test]
        fn gap_before_tail_is_rejected() {
            decode_bytes(&[word(64),word(0),word(0)].concat(),Reverted(vec![]));
        }

        #[test]
        fn aliased_tails_are_rejected() {
            decode_pair(&[word(64),word(64),word(0)].concat(),Reverted(vec![]));
        }

        #[test]
        fn partially_overlapping_tails_are_rejected() {
            decode_pair(&[word(64),word(96),word(32),word(0)].concat(),Reverted(vec![]));
        }

        #[test]
        fn out_of_order_tails_are_rejected() {
            decode_pair(&[word(96),word(64),word(0),word(0)].concat(),Reverted(vec![]));
        }
    }

    fn invalid_abi(data: &str) {
        let source = "import t from 'api.json'; halt;";
        let files = BTreeMap::from([("api.json".to_string(),data.to_string())]);
        let err = sema::analyze(&program(source),"main.mul",&files).unwrap_err();
        assert_eq!(err.kind,sema::ErrorKind::InvalidAbi,"{data}");
    }

    macro_rules! malformed {
        ($($name:ident: $item:literal),+ $(,)?) => {
            $(
                #[test]
                fn $name() {
                    invalid_abi(concat!("[",$item,"]"));
                }
            )+
        };
    }

    malformed! {
        invalid_mutability: r#"{"type":"function","name":"f","stateMutability":"sometimes","inputs":[],"outputs":[]}"#,
        missing_mutability: r#"{"type":"function","name":"f","inputs":[],"outputs":[]}"#,
        empty_function_name: r#"{"type":"function","name":"","stateMutability":"view","inputs":[],"outputs":[]}"#,
        invalid_slot_name_type: r#"{"type":"function","name":"f","stateMutability":"view","inputs":[{"type":"uint256","name":42}],"outputs":[]}"#,
        missing_tuple_components: r#"{"type":"error","name":"Oops","inputs":[{"type":"tuple[]","name":"a"}]}"#,
        invalid_nested_width: r#"{"type":"error","name":"Oops","inputs":[{"type":"tuple","components":[{"name":"x","type":"uint9"}]}]}"#,
        malformed_array_suffix: r#"{"type":"error","name":"Oops","inputs":[{"type":"uint256[bad]"}]}"#,
        invalid_receive_mutability: r#"{"type":"receive","stateMutability":"nonpayable"}"#,
        invalid_constructor_mutability: r#"{"type":"constructor","stateMutability":"view","inputs":[]}"#,
        invalid_event_indexed: r#"{"type":"event","name":"Changed","anonymous":false,"inputs":[{"type":"bool","name":"ok","indexed":5}]}"#,
        invalid_event_anonymous: r#"{"type":"event","name":"Changed","anonymous":1,"inputs":[]}"#,
    }

    #[test]
    fn imported_struct_expansion_matches_tuple_signature_and_independent_encoder() {
        let abi = r#"[{"type":"function","name":"submit","stateMutability":"nonpayable","inputs":[{"type":"tuple[]","name":"xs","components":[{"type":"uint256","name":"id"},{"type":"bytes","name":"data"}]}],"outputs":[]}]"#;
        let imports = [("api.json",abi),("types.mul","export struct Row {uint id;bytes data;}")];
        let mut expected = ethabi::short_signature("submit",&[ethabi::ParamType::Array(Box::new(
            ethabi::ParamType::Tuple(vec![ethabi::ParamType::Uint(256),ethabi::ParamType::Bytes])
        ))]).to_vec();
        expected.extend(encode(&[Token::Array(vec![Token::Tuple(vec![
            Token::Uint(42.into()),Token::Bytes(b"hi".to_vec())
        ])])]));
        for signature in ["types.Row[]","(uint256,bytes)[]"] {
            let source = format!("import t from 'api.json';import types from 'types.mul';
            types.Row[] xs=[types.Row(callvalue(),'hi')];halt t.submit({signature}).encode(xs);");
            super::pipeline::linked(&source,&imports,42,Returned(bytes(&expected)));
        }
    }

    #[test]
    fn error_decode_rejects_wrong_selector() {
        let abi = r#"[{"type":"error","name":"Failed","inputs":[{"name":"n","type":"uint256"}]}]"#;
        let imports = [("e.json",abi)];
        let selector = ethabi::short_signature("Failed",&[ethabi::ParamType::Uint(256)]);
        let mut raw = [selector.to_vec(),word(5)].concat();
        for valid in [true,false] {
            let source = format!("import e from 'e.json';uint n=e.Failed(uint256).decode({});halt n;",literal(&raw));
            let expected = if valid { Returned(word(5)) } else { Reverted(vec![]) };
            assert_eq!(execute(&emit(&source,&imports),0),expected);
            raw[0] ^= 1;
        }
    }

    #[test]
    fn duplicate_canonical_inputs_cannot_be_resolved_by_output_type_or_order() {
        let a = r#"{"type":"function","name":"get","stateMutability":"view","inputs":[{"name":"x","type":"uint"}],"outputs":[{"name":"a","type":"bool"}]}"#;
        let b = r#"{"type":"function","name":"get","stateMutability":"view","inputs":[{"name":"y","type":"uint256"}],"outputs":[{"name":"b","type":"uint256"}]}"#;
        for data in [format!("[{a},{b}]"), format!("[{b},{a}]")] {
            let files = BTreeMap::from([("api.json".to_string(), data)]);
            for body in [
                "halt t.get(uint256).selector;",
                "halt t.get(uint256).encode(3);",
                "bool ok=t.get(uint256).decode(bytes(callvalue()));halt ok;",
            ] {
                let source = format!("import t from 'api.json';{body}");
                let err = sema::analyze(&program(&source), "main.mul", &files).unwrap_err();
                assert_eq!(err.kind, sema::ErrorKind::AmbiguousOverload, "{source}: {err}");
            }
        }
    }

    #[test]
    fn explicit_signature_selects_correct_outputs_in_either_document_order() {
        let small = r#"{"type":"function","name":"get","stateMutability":"view","inputs":[{"name":"x","type":"uint8"}],"outputs":[{"name":"a","type":"bool"}]}"#;
        let large = r#"{"type":"function","name":"get","stateMutability":"view","inputs":[{"name":"x","type":"uint256"}],"outputs":[{"name":"b","type":"uint256"}]}"#;
        for data in [format!("[{small},{large}]"), format!("[{large},{small}]")] {
            let imports = [("api.json", data.as_str())];
            super::pipeline::linked("import t from 'api.json';
            uint n=t.get(uint256).decode(bytes(callvalue()));
            bool ok=t.get(uint8).decode(bytes(uint(1)));
            if(ok){halt n;}revert;", &imports, 999, Returned(word(999)));
            let mut expected = ethabi::short_signature("get", &[ethabi::ParamType::Uint(8)]).to_vec();
            expected.extend(word(7));
            super::pipeline::linked("import t from 'api.json';halt t.get(uint8).encode(callvalue());",
                &imports, 7, Returned(bytes(&expected)));
        }
    }

    #[test]
    fn same_signature_in_separate_abi_namespaces_keeps_distinct_outputs() {
        let imports = [
            ("a.json", r#"[{"type":"function","name":"get","stateMutability":"view","inputs":[],"outputs":[{"name":"a","type":"bool"}]}]"#),
            ("b.json", r#"[{"type":"function","name":"get","stateMutability":"view","inputs":[],"outputs":[{"name":"b","type":"uint256"}]}]"#),
        ];
        super::pipeline::linked("import a from 'a.json';import b from 'b.json';
        bool flag=a.get().decode(bytes(uint(1))); uint n=b.get().decode(bytes(callvalue()));
        if(flag){halt n;}revert;", &imports, 777, Returned(word(777)));
    }
}

mod output {
    use super::*;
    use std::io::Read;
    use std::ffi::OsString;

    fn names(dir: &Workspace) -> Vec<OsString> {
        let mut files: Vec<_> = fs::read_dir(&dir.0).unwrap()
            .map(|e| e.unwrap().file_name()).collect();
        files.sort();
        files
    }

    pub(super) fn replace(previous: &[u8], payload: &[u8]) {
        let dir = Workspace::new();
        let input = dir.0.join("main.mul");
        let output = dir.0.join("out.bin");
        let source = format!("bytes x={}; halt x;", literal(payload));
        fs::write(&input, &source).unwrap();
        fs::write(&output, previous).unwrap();
        let mut reader = fs::File::open(&output).unwrap();
        let before = names(&dir);
        mulc::compile_to_file(&input, &output).unwrap();
        let published = fs::read(&output).unwrap();
        assert_eq!(execute(&published, 0), Returned(bytes(payload)));
        let mut snapshot = vec![];
        reader.read_to_end(&mut snapshot).unwrap();
        assert_eq!(snapshot, previous);
        assert_eq!(names(&dir), before);
        assert_eq!(fs::read(input).unwrap(), source.as_bytes());
    }

    #[test]
    fn open_readers_keep_previous_complete_binary() {
        replace(b"previous", b"new");
    }

    #[test]
    fn replacement_does_not_rewrite_another_directory_entry() {
        let dir = Workspace::new();
        fs::write(dir.0.join("main.mul"), "halt 7;").unwrap();
        let output = dir.0.join("out.bin");
        let archive = dir.0.join("archive.bin");
        fs::write(&output, b"saved").unwrap();
        fs::hard_link(&output, &archive).unwrap();
        let before = names(&dir);
        let result = dir.run(&["main.mul", "out.bin"]);
        assert!(result.status.success(), "{result:?}");
        assert_eq!(fs::read(archive).unwrap(), b"saved");
        assert_eq!(execute(&fs::read(output).unwrap(), 0), Returned(word(7)));
        assert_eq!(names(&dir), before);
    }

    #[test]
    fn destination_directory_survives_publication_failure() {
        let dir = Workspace::new();
        let output = dir.0.join("out.bin");
        fs::create_dir(&output).unwrap();
        fs::write(output.join("saved"), b"original").unwrap();
        fs::write(dir.0.join("main.mul"), "halt 42;").unwrap();
        let before = names(&dir);
        let result = dir.run(&["main.mul", "out.bin"]);
        assert_eq!(result.status.code(), Some(1));
        assert_eq!(names(&dir), before);
        assert_eq!(fs::read(output.join("saved")).unwrap(), b"original");
    }

    #[test]
    fn transitive_input_alias_is_rejected_before_replacement() {
        let dir = Workspace::new();
        fs::write(dir.0.join("main.mul"), "import a from 'a.mul'; halt a.f();").unwrap();
        fs::write(dir.0.join("a.mul"), "import b from 'b.mul'; export fn f()->uint{return b.g();}").unwrap();
        let source = "export fn g()->uint{return 7;}";
        let dependency = dir.0.join("b.mul");
        let output = dir.0.join("out.bin");
        fs::write(&dependency, source).unwrap();
        fs::hard_link(&dependency, &output).unwrap();
        let before = names(&dir);
        let result = dir.run(&["main.mul", "out.bin"]);
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&result.stderr).contains("b.mul"));
        assert!(same_file::is_same_file(&output, &dependency).unwrap());
        assert_eq!(fs::read(dependency).unwrap(), source.as_bytes());
        assert_eq!(names(&dir), before);
    }

    #[cfg(unix)]
    fn interrupted_write(previous: Option<&[u8]>) {
        let dir = Workspace::new();
        let source = format!("halt '{}';", "abcdefgh".repeat(1024));
        assert!(compile(&source).unwrap().len() > 1024);
        fs::write(dir.0.join("main.mul"), &source).unwrap();
        let output = dir.0.join("out.bin");
        if let Some(old) = previous {
            fs::write(&output, old).unwrap();
        }
        let before = names(&dir);
        let mut command = Command::new("/bin/sh");
        command.arg("-c")
            .arg(r#"ulimit -c 0 && trap "" XFSZ && ulimit -f 1 || exit 90
                exec "$1" main.mul out.bin"#)
            .arg("interrupted-write").arg(env!("CARGO_BIN_EXE_mulc"));
        let result = isolated(&dir, command);
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(error.contains("out.bin"), "{error}");
        assert!(result.stdout.is_empty());
        match previous {
            Some(old) => assert_eq!(fs::read(output).unwrap(), old),
            None => assert!(!output.try_exists().unwrap()),
        }
        assert_eq!(names(&dir), before);
        assert_eq!(fs::read(dir.0.join("main.mul")).unwrap(), source.as_bytes());
    }

    #[cfg(unix)]
    #[test]
    fn short_write_keeps_existing_binary_intact() {
        interrupted_write(Some(b"last good binary"));
    }

    #[cfg(unix)]
    #[test]
    fn short_write_never_publishes_incomplete_new_binary() {
        interrupted_write(None);
    }
}

mod properties {
    use super::*;
    use ethabi::{Token, encode};
    use num_bigint::BigUint;
    use proptest::prelude::*;

    fn payload() -> impl Strategy<Value = Vec<u8>> {
        prop_oneof![
            prop::collection::vec(any::<u8>(), 0..80),
            prop::sample::select(vec![0usize, 1, 19, 20, 21, 31, 32, 33, 63, 64, 65])
                .prop_flat_map(|n| prop::collection::vec(any::<u8>(), n)),
        ]
    }

    fn uint_bytes(n: BigUint) -> Vec<u8> {
        let data = n.to_bytes_be();
        let mut result = vec![0; 32 - data.len()];
        result.extend(data);
        result
    }

    fn effect_expression() -> impl Strategy<Value = (String, bool, u128)> {
        prop_oneof![
            Just(("true".to_owned(), true, 0)),
            Just(("false".to_owned(), false, 0)),
            Just(("len([tick()])==1".to_owned(), true, 1)),
            Just(("len(keccak(bytes(tick())))==0".to_owned(), false, 1)),
            Just(("tick()>0".to_owned(), true, 1)),
        ].prop_recursive(4, 24, 2, |inner| {
            (inner.clone(), inner, any::<bool>()).prop_map(|((a, x, i), (b, y, j), and)| {
                let op = if and { "&&" } else { "||" };
                let rhs_needed = x == and;
                (format!("({a} {op} {b})"), if rhs_needed { y } else { x },
                    i + if rhs_needed { j } else { 0 })
            })
        })
    }

    fn array_program(rows: &[Vec<u8>]) -> String {
        let mut source = String::from("bytes[] xs=bytes[]();");
        for (i, row) in rows.iter().enumerate() {
            source.push_str(&format!("bytes v{i}={};push(xs,v{i});", literal(row)));
        }
        source
    }

    fn serialized_rows(rows: &[Vec<u8>]) -> Vec<u8> {
        let items: Vec<_> = rows.iter().map(|row| bytes(row)).collect();
        prefix(rows.len(), &items.concat())
    }

    fn abi_rows(rows: &[Vec<u8>]) -> Vec<u8> {
        encode(&[Token::Array(rows.iter().cloned().map(Token::Bytes).collect())])
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 32,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn full_width_arithmetic_matches_modular_integers(
            a in any::<[u8; 32]>(), b in any::<[u8; 32]>(),
            op in prop::sample::select(vec!["+", "-", "*", "/", "%", "^", "&", "|", "<<", ">>"])
        ) {
            let x = BigUint::from_bytes_be(&a);
            let y = BigUint::from_bytes_be(&b);
            let modulus = BigUint::from(1u8) << 256usize;
            let folded = format!("halt {x} {op} {y};");
            let dynamic = format!("uint x={x}+callvalue();halt x {op} {y};");
            let result = match op {
                "+" => (&x + &y) % &modulus,
                "-" => (&x + &modulus - &y) % &modulus,
                "*" => (&x * &y) % &modulus,
                "/" | "%" if y == BigUint::default() => {
                    arithmetic::equivalent(&folded, &dynamic, 0, Reverted(vec![]));
                    return Ok(());
                }
                "/" => &x / &y,
                "%" => &x % &y,
                "^" => &x ^ &y,
                "&" => &x & &y,
                "|" => &x | &y,
                "<<" => (&x << usize::from(b[31])) % &modulus,
                ">>" => &x >> usize::from(b[31]),
                _ => unreachable!(),
            };
            arithmetic::equivalent(&folded, &dynamic, 0, Returned(uint_bytes(result)));
        }

        #[test]
        fn signed_quotient_and_remainder_truncate_toward_zero(
            a in any::<i64>(), b in any::<i64>().prop_filter("nonzero", |v| *v != 0)
        ) {
            let (x, y) = (i128::from(a), i128::from(b));
            for (op, expected) in [("/", x/y), ("%", x%y)] {
                let folded = format!("halt sint({x}) {op} sint({y});");
                let dynamic = format!("sint x=sint({x})+sint(callvalue());halt x {op} sint({y});");
                arithmetic::equivalent(&folded, &dynamic, 0, Returned(signed(expected)));
            }
        }

        #[test]
        fn boolean_trees_evaluate_only_required_calls((expr, truth, count) in effect_expression()) {
            let source = effects::counter(&format!("if({expr}){{halt tick()+100;}} halt tick();"));
            expect(&source, 0, Returned(word(count + 1 + if truth { 100 } else { 0 })));
        }

        #[test]
        fn array_construction_retains_call_order_and_count(n in 1usize..9) {
            let args = vec!["tick()"; n].join(",");
            let source = effects::counter(&format!("uint[] xs=[{args}];push(xs,tick());halt xs;"));
            let data: Vec<u8> = (1..=n+1).flat_map(|i| word(i as u128)).collect();
            expect(&source, 0, Returned(prefix(n + 1, &data)));
        }

        #[test]
        fn folded_parent_preserves_conditional_failure(n in 1usize..8, index in 0usize..10) {
            let args = (0..n).map(|i| format!("1/(callvalue()-{i})")).collect::<Vec<_>>().join(",");
            let expected = if index < n { Reverted(vec![]) } else { Returned(word(n as u128)) };
            expect(&format!("halt len([{args}]);"), index as u128, expected);
        }

        #[test]
        fn nested_dynamic_encoding_matches_ethabi(rows in prop::collection::vec(payload(), 0..6)) {
            let source = format!("{} halt (bytes[]).encode(xs);", array_program(&rows));
            expect(&source, 0, Returned(bytes(&abi_rows(&rows))));
        }

        #[test]
        fn nested_dynamic_decoding_matches_value_layout(rows in prop::collection::vec(payload(), 0..6)) {
            let source = format!("bytes[] xs=(bytes[]).decode({});halt xs;", literal(&abi_rows(&rows)));
            expect(&source, 0, Returned(serialized_rows(&rows)));
        }

        #[test]
        fn truncated_dynamic_encoding_reverts(data in payload(), cut in any::<usize>()) {
            let raw = encode(&[Token::Bytes(data)]);
            abi::decode_bytes(&raw[..cut % raw.len()], Reverted(vec![]));
        }

        #[test]
        fn canonical_policy_dirty_dynamic_padding_reverts(
            data in prop::collection::vec(any::<u8>(), 1..32), index in any::<usize>(), dirty in 1u8..=255
        ) {
            let n = data.len();
            let mut raw = encode(&[Token::Bytes(data)]);
            raw[64 + n + index % (32 - n)] = dirty;
            abi::decode_bytes(&raw, Reverted(vec![]));
        }

        #[test]
        fn narrow_signed_abi_boundaries(width in 1usize..16, negative in any::<bool>(), outside in any::<bool>()) {
            let bits = width * 8;
            let bound = 1i128 << (bits - 1);
            let x = if negative { -bound - i128::from(outside) } else { bound - 1 + i128::from(outside) };
            let source = format!("sint x=sint({x})+sint(callvalue()); halt (int{bits}).encode(x);");
            let expected = if outside { Reverted(vec![]) } else { Returned(bytes(&signed(x))) };
            expect(&source, 0, expected);
            let decode = format!("sint x=(int{bits}).decode({});halt x;", literal(&signed(x)));
            let expected = if outside { Reverted(vec![]) } else { Returned(signed(x)) };
            expect(&decode, 0, expected);
        }

        #[test]
        fn dynamic_splices_keep_copies_and_neighbors(
            rows in prop::collection::vec(payload(), 1..6), idx in any::<usize>(), replacement in payload()
        ) {
            let i = idx % rows.len();
            let source = format!("{} bytes[] saved=xs;bytes next={};xs[callvalue()]=next;
            halt concat(saved,xs);", array_program(&rows), literal(&replacement));
            let mut combined = rows.clone();
            combined.extend(rows.clone());
            combined[rows.len()+i] = replacement;
            expect(&source, i as u128, Returned(serialized_rows(&combined)));
        }

        #[test]
        fn generated_programs_follow_branch_and_loop_model(
            initial in any::<u16>(), ops in prop::collection::vec((0u8..4, 1u8..8), 1..9)
        ) {
            let mut source = String::from("fn twice(uint x)->uint{return x+x;}uint x=callvalue();");
            let mut x = u128::from(initial);
            for (i, (op, arg)) in ops.into_iter().enumerate() {
                let n = u128::from(arg);
                let step = match op {
                    0 => { x += n; format!("x=x+{n};") }
                    1 => { x *= 2; "x=twice(x);".to_owned() }
                    2 => {
                        x = if x % 2 == 0 { x / 2 } else { x + n };
                        format!("if(x%2==0){{x=x/2;}}else{{x=x+{n};}}")
                    }
                    _ => {
                        x += n * (n+1) / 2;
                        format!("uint i{i}=0;while{{if(i{i}=={n}){{break;}}i{i}=i{i}+1;x=x+i{i};}}")
                    }
                };
                source.push_str(&step);
            }
            source.push_str("halt x;");
            assert_eq!(execute(&emit(&source, &[]), initial.into()), Returned(word(x)), "{source}");
        }

        #[test]
        fn replacement_preserves_open_snapshot(old in prop::collection::vec(any::<u8>(), 0..256), new in payload()) {
            output::replace(&old, &new);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 8,
            max_shrink_iters: 0,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn recursive_value_shapes_have_finite_framing(
            shape in prop::collection::vec(prop::collection::vec(any::<u16>(), 0..4), 0..4)
        ) {
            let mut source = String::from("Node[] branches=Node[]();");
            let mut expected = vec![];
            for (i, values) in shape.iter().enumerate() {
                source.push_str(&format!("Node[] kids{i}=Node[]();"));
                let mut children = vec![];
                for &id in values {
                    source.push_str(&format!("push(kids{i},Node({id},Node[]()));"));
                    children.push(composites::node(id.into(), &[]));
                }
                source.push_str(&format!("push(branches,Node({i},kids{i}));"));
                expected.push(composites::node(i as u128, &children));
            }
            source.push_str("halt Node(42,branches);");
            let code = composites::tree(&source);
            assert_eq!(execute(&code, 0), Returned(composites::node(42, &expected)));
        }

        #[test]
        fn module_overload_resolution_survives_alias_changes(
            id in 0u16..1000, x in any::<u16>(), delta in any::<u16>(), reverse in any::<bool>()
        ) {
            let first = format!("export fn pick(uint x)->uint{{return x+{delta};}}");
            let other = "export fn pick(bool x)->uint{return 0;}";
            let library = if reverse { format!("{other}{first}") } else { format!("{first}{other}") };
            let source = format!("import api{id} from 'lib.mul'; halt api{id}.pick(callvalue());");
            pipeline::linked(&source, &[("lib.mul", &library)], x.into(), Returned(word(u128::from(x)+u128::from(delta))));
        }
    }
}

