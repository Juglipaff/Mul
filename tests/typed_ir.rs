#[path = "common/runtime.rs"]
mod runtime;
#[path = "common/analysis.rs"]
mod support;

use mulc::sema::Analysis;
use runtime::{execute, Outcome, Outcome::{Returned, Reverted}};
use support::*;

fn emit(analysis: &Analysis) -> Vec<u8> {
    let code = mulc::codegen::generate_typed(analysis)
        .unwrap_or_else(|e| panic!("accepted typed program failed emission: {e:#}"));
    assert!(!code.is_empty());
    code
}

fn framed(count: usize, data: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(count).unwrap().to_le_bytes().to_vec();
    out.extend(data);
    out
}

fn bytes(data: &[u8]) -> Vec<u8> {
    framed(data.len(), data)
}

fn run(source: &str, imports: &[(&str, &str)], cases: &[(u128, Outcome)]) {
    let analysis = checked(source, imports);
    let code = emit(&analysis);
    for (input, expected) in cases {
        assert_eq!(&execute(&code, *input), expected, "{source} with callvalue={input}");
    }
}

macro_rules! examples {
    ($($name:ident: $source:expr, $value:expr => $result:expr;)+) => {$(
        #[test]
        fn $name() {
            run($source, &[], &[($value, $result)]);
        }
    )+};
}

mod resolution {
    use super::*;

    fn imported(delta: u128) -> Analysis {
        let lib = format!("export fn add(uint x)->uint{{return x+{delta};}}");
        let main = String::from("import m from 'lib.mul';halt m.add(callvalue());");
        checked(&main, &[("lib.mul", &lib)])
    }

    #[test]
    fn independent_programs_with_identical_paths_can_be_emitted_interleaved() {
        let a = imported(3);
        let b = imported(8);
        let first = emit(&a);
        assert_eq!(execute(&first, 1), Returned(word(4)));
        assert_eq!(execute(&emit(&b), 1), Returned(word(9)));
        drop(b);
        assert_eq!(emit(&a), first);
    }

    #[test]
    fn changing_inputs_after_analysis_only_affects_new_programs() {
        let mut source = String::from("import m from 'lib.mul';halt m.f();");
        let mut lib = String::from("export fn f()->uint{return 12;}");
        let original = checked(&source, &[("lib.mul", &lib)]);
        lib.replace_range(.., "export fn f()->uint{return 99;}");
        let revised = checked(&source, &[("lib.mul", &lib)]);
        source.clear();
        lib.clear();
        assert_eq!(execute(&emit(&revised), 0), Returned(word(99)));
        assert_eq!(execute(&emit(&original), 0), Returned(word(12)));
    }

    #[test]
    fn custom_entry_path_and_relative_imports_are_bound_during_analysis() {
        let a = resolve("app/start.mul", "import m from '../lib/m.mul';halt m.run(3);", &[
            ("lib/m.mul", "import h from './helpers/h.mul';export fn run(uint n)->uint{return h.f(n);}"),
            ("lib/helpers/h.mul", "export fn f(uint x)->uint{return x*4;}"),
        ]).unwrap();
        assert_eq!(execute(&emit(&a), 0), Returned(word(12)));
    }

    #[test]
    fn diamond_imports_share_types_but_keep_private_functions_separate() {
        run("import l from 'l/a.mul';import r from 'r/a.mul';halt r.read(l.make(callvalue()));", &[
            ("l/a.mul", "import t from '../types.mul';fn step(uint x)->uint{return x+2;}
            export fn make(uint x)->t.S{return t.S(step(x));} revert;"),
            ("r/a.mul", "import t from '.././types.mul';fn step(uint x)->uint{return x*3;}
            export fn read(t.S x)->uint{return step(x.n);} halt 99;"),
            ("types.mul", "export struct S {uint n;}"),
        ], &[(4, Returned(word(18)))]);
    }

    #[test]
    fn identical_names_in_two_imports_select_nominal_overloads() {
        let lib = "export struct Item {uint n;}";
        run("import l from 'a.mul';import r from 'b.mul';import p from 'pick.mul';
        halt p.f(l.Item(4))*100+p.f(r.Item(4));", &[
            ("a.mul", lib), ("b.mul", lib),
            ("pick.mul", "import x from 'b.mul';import y from 'a.mul';
            export fn f(x.Item v)->uint{return v.n+1;}
            export fn f(y.Item v)->uint{return v.n+2;}"),
        ], &[(0, Returned(word(605)))]);
    }

    #[test]
    fn same_field_name_at_different_positions_uses_owning_layout() {
        run("import a from 'a.mul';import b from 'b.mul';
        a.S x=a.S(1,'abc');b.S y=b.S('d',2);x.n=y.n+callvalue();
        halt x.n*100+len(x.data)*10+len(y.data);", &[
            ("a.mul", "export struct S {uint n; bytes data;}"),
            ("b.mul", "export struct S {bytes data; uint n;}"),
        ], &[(3, Returned(word(531)))]);
    }

    #[test]
    fn recursive_imported_types_keep_runtime_depth() {
        run("import t from 'tree.mul';t.Node n=t.leaf(1);
        uint i=0;while{if(i==callvalue()){break;}i=i+1;n=t.Node(i,[n]);}
        halt t.sum(n);", &[("tree.mul", "export struct Node {uint n;Node[] children;}
        export fn leaf(uint n)->Node{return Node(n,Node[]());}
        export fn sum(Node x)->uint{if(len(x.children)==0){return x.n;}
        return x.n+sum(x.children[0]);}")], &[(0, Returned(word(1))), (4, Returned(word(11)))]);
    }

    #[test]
    fn public_compiler_and_detached_emission_agree_with_expected_behavior() {
        let source = "fn f(uint x)->uint{return 20/x;}if(callvalue()==0){revert 'zero';}halt f(callvalue());";
        let typed = emit(&checked(source, &[]));
        let public = mulc::compile(source).unwrap();
        for (x, expected) in [(0, Reverted(bytes(b"zero"))), (4, Returned(word(5)))] {
            assert_eq!(execute(&typed, x), expected);
            assert_eq!(execute(&public, x), expected);
        }
    }

    examples! {
        empty_program: "", 0 => Returned(vec![]);
        implicit_halt: "uint x=callvalue();", 9 => Returned(vec![]);
        constant_exit: "halt 2+3*4;", 0 => Returned(word(14));
        negative_literal: "halt -1;", 0 => Returned(vec![255;32]);
        folded_revert_payload: "revert concat('a','bc');", 0 => Reverted(bytes(b"abc"));
        contextual_bytes: "bytes x=0x1111111111111111111111111111111111111111;halt x;", 0 => Returned(bytes(&[17;20]));
        contextual_address: "address x=0x1111111111111111111111111111111111111111;halt x;", 0 => Returned(vec![17;20]);
        overload_by_arity: "fn f()->uint{return 2;}fn f(uint x)->uint{return x+3;}halt f(f());", 0 => Returned(word(5));
        overload_by_shape: "fn f(uint[] x)->uint{return 3;}fn f(uint[2] x)->uint{return 4;}
        uint[2] a=[1,2];uint[] b=[1,2];halt f(a)*10+f(b);", 0 => Returned(word(43));
        signed_and_unsigned_dispatch: "fn f(uint x)->uint{return 1;}fn f(sint x)->uint{return 2;}
        halt f(sint(callvalue()))*10+f(callvalue());", 7 => Returned(word(21));
        forward_reference: "halt f(7);fn f(uint x)->uint{return g(x);}fn g(uint x)->uint{return x+1;}", 0 => Returned(word(8));
        mutual_recursion: "fn even(uint n)->bool{if(n==0){return true;}return odd(n-1);}
        fn odd(uint n)->bool{if(n==0){return false;}return even(n-1);}halt odd(callvalue());", 5 => Returned(vec![1]);
        disjoint_locals: "uint n=0;{uint x=3;n=x;}{bytes x='hi';n=n+len(x);}halt n;", 0 => Returned(word(5));
        inner_and_outer_loop_targets: "uint i=0;uint n=0;while{if(i==3){break;}i=i+1;
        uint j=0;while{j=j+1;if(j==1){continue;}n=n+i;break;}}halt n;", 0 => Returned(word(6));
        tuple_order: "fn split(uint x)->(bytes b,uint n){return (bytes(x),x+1);}
        (bytes a,uint k)=split(callvalue());halt uint(a)*10+k;", 6 => Returned(word(67));
        recursive_serialization: "struct R {uint n; R[] kids;} halt R(1,[R(2,R[]())]);", 0 =>
            Returned(bytes(&[word(1),framed(1,&bytes(&[word(2),framed(0,&[])].concat()))].concat()));
        nested_copy_on_mutation: "struct S {bytes[] data;} S a=S(['hi']); S b=a;
        push(b.data,'!');b.data[0]='x';halt concat(a.data[0],concat(b.data[0],b.data[1]));", 0 => Returned(bytes(b"hix!"));
        parameter_copy: "fn f(uint[] xs)->uint{xs[0]=7;return xs[0];}uint[] a=[1];halt f(a)*10+a[0];", 0 => Returned(word(71));
        external_tuple: &format!("(bool ok,bytes b)=call({},0,'hi');if(!ok){{revert;}}halt b;",literal(&runtime::ECHO)), 0 => Returned(bytes(b"hi"));
        propagated_failure: &format!("(bool ok,bytes b)=call({},0,'bad');if(!ok){{revert b;}}halt;",literal(&runtime::FAIL)), 0 => Reverted(bytes(b"bad"));
        create_result_types: "(bool ok,address addr)=create(0,0x60015ff3);if(!ok){revert;}halt extcodesize(addr);", 0 => Returned(word(1));
    }
}

mod checks {
    use super::*;

    macro_rules! guarded {
        ($($case:ident: $source:expr, $good:expr => $expected:expr, $bad:expr;)+) => {$(
            #[test]
            fn $case() {
                run($source, &[], &[($good, Returned($expected)), ($bad, Reverted(vec![]))]);
            }
        )+};
    }

    guarded! {
        divide: "halt 9/callvalue();", 3 => word(3), 0;
        remainder: "halt 9%callvalue();", 4 => word(1), 0;
        signed_divide: "halt -9/sint(callvalue());", 9 => vec![255;32], 0;
        dynamic_read: "uint[] xs=[3,7];halt xs[callvalue()];", 1 => word(7), 2;
        fixed_read: "uint[2] xs=[3,7];halt xs[callvalue()];", 0 => word(3), 1u128<<32;
        nested_write: "struct S {uint[] a;} S s=S([1]);s.a[callvalue()]=9;halt s.a[0];", 0 => word(9), 1;
        nested_push: "uint[][] xs=[[3]];push(xs[callvalue()],4);halt xs[0][1];", 0 => word(4), 1;
        pop_empty: "uint[] xs=uint[]();if(callvalue()!=0){push(xs,9);}pop(xs);halt len(xs);", 1 => word(0), 0;
        bytes_slice: "halt slice('abcd',callvalue(),2);", 2 => bytes(b"cd"), 3;
        array_slice: "uint[2] xs=[7,8];halt slice(xs,callvalue(),1);", 1 => framed(1,&word(8)), 2;
        zero_length_at_end: "halt slice('a',callvalue(),0);", 1 => bytes(b""), 2;
        integer_width: "halt uint(slice(bytes(uint(7)),0,callvalue()));", 32 => word(7), 31;
        boolean_width: "halt bool(slice(0x0100,0,callvalue()));", 1 => vec![1], 2;
        address_width: "halt address(slice(bytes(self()),0,callvalue()));", 20 => runtime::VM.to_vec(), 19;
        signed_abi: "halt (int8).encode(-sint(callvalue()));", 128 => bytes(&[vec![255;31],vec![128]].concat()), 129;
        unsigned_abi: "halt (uint8).encode(callvalue());", 255 => bytes(&word(255)), 256;
        fixed_bytes_abi: "halt (bytes2).encode(slice('abc',0,callvalue()));", 2 => bytes(&[b"ab".to_vec(),vec![0;30]].concat()), 3;
        typed_bool_decode: "bool ok=(bool).decode(bytes(callvalue()));halt ok;", 1 => vec![1], 2;
        nested_narrowing: "uint[] xs=[1,callvalue()];halt (uint8[]).encode(xs);", 2 =>
            bytes(&[word(32),word(2),word(1),word(2)].concat()), 256;
        required_fold_operand: "halt len([1/callvalue()]);", 1 => word(1), 0;
        hash_operand: "halt len(keccak(slice('hi',callvalue(),1)));", 1 => word(32), 2;
        abi_operand: "halt len(keccak((uint8).encode(callvalue())));", 255 => word(32), 256;
        short_circuit_or: "halt callvalue()==0 || 1/(callvalue()-1)==0;", 0 => vec![1], 1;
        short_circuit_and: "halt callvalue()!=0 && 1/(callvalue()-1)==0;", 0 => vec![0], 1;
        conditional_trap: "if(callvalue()==0){halt 8;}halt 1/0;", 0 => word(8), 1;
        function_checked_on_each_call: "fn div(uint n)->uint{return 12/n;}halt div(3)+div(callvalue());", 4 => word(7), 0;
    }

    pub(super) fn counter(body: &str) -> String {
        format!("fn tick()->uint{{
        (bool ok,bytes data)=call({},0,0x);
        if(!ok){{revert 'counter';}}return uint(data);
    }} {body}", literal(&runtime::COUNTER))
    }

    examples! {
        folded_length_still_evaluates_items: &counter("uint n=len([tick(),tick()]);halt n*10+tick();"), 0 => Returned(word(23));
        constant_parent_still_evaluates_child: &counter("uint n=len(keccak(bytes(tick())))+1;halt n+tick();"), 0 => Returned(word(35));
        unused_branch_skips_call: &counter("bool b=true || tick()>0;halt tick();"), 0 => Returned(word(1));
        required_branch_runs_once: &counter("bool b=true && tick()>0;halt tick();"), 0 => Returned(word(2));
        order_across_overload_selection: &counter("fn f(uint x,uint y)->uint{return x*10+y;}
        fn f(uint x,bool y)->uint{return 0;}halt f(tick(),tick())*10+tick();"), 0 => Returned(word(123));
        index_before_value: &counter("uint[] xs=[0,0];xs[tick()-1]=tick();halt xs[0]*10+tick();"), 0 => Returned(word(23));
        abi_order: &counter("halt (uint256,uint256).encode(tick(),tick());"), 0 => Returned(bytes(&[word(1),word(2)].concat()));
        folded_halt_crosses_frame: "fn stop()->uint{halt 'done';}halt len([stop()]);", 0 => Returned(bytes(b"done"));
        earliest_revert_wins: "fn a()->uint{revert 'first';}fn b()->uint{revert 'second';}halt len([a(),b()]);", 0 => Reverted(bytes(b"first"));
        constant_bad_cast_is_runtime_trap: "halt uint(0xab);", 0 => Reverted(vec![]);
        constant_bad_abi_is_runtime_trap: "halt (uint8).encode(256);", 0 => Reverted(vec![]);
        full_width_bound: "halt slice('abc',1,callvalue()-1);", 0 => Reverted(vec![]);
        high_offset_zero_fill: "halt extcodecopy(self(),callvalue(),2);", 1u128<<32 => Returned(bytes(&[0,0]));
    }
}

mod abi {
    use super::*;
    use ethabi::{ParamType, Token, encode, short_signature};

    const API: &str = r#"[
    {"type":"constructor","stateMutability":"nonpayable","inputs":[{"type":"uint256"}]},
    {"type":"function","name":"read","stateMutability":"view","inputs":[{"type":"uint8"}],"outputs":[{"type":"bool"}]},
    {"type":"function","name":"read","stateMutability":"view","inputs":[{"type":"uint256"}],"outputs":[{"type":"uint256"},{"type":"bytes"}]},
    {"type":"error","name":"Failed","inputs":[{"type":"uint256"}]}
]"#;

    fn api(body: &str, cases: &[(u128, Outcome)]) {
        run(&format!("import t from 'api.json';{body}"), &[("api.json", API)], cases);
    }

    #[test]
    fn selector_and_calldata_share_canonical_input_signature() {
        let sig = short_signature("read", &[ParamType::Uint(256)]).to_vec();
        api("halt concat(t.read(uint256).selector,t.read(uint256).encode(callvalue()));",
            &[(7, Returned(bytes(&[sig.clone(),sig,word(7)].concat())))]);
    }

    #[test]
    fn explicit_width_selects_overload_even_when_mul_types_match() {
        let sig = short_signature("read", &[ParamType::Uint(8)]).to_vec();
        api("halt t.read(uint8).encode(callvalue());",
            &[(255, Returned(bytes(&[sig,word(255)].concat()))), (256, Reverted(vec![]))]);
    }

    #[test]
    fn function_results_use_output_slots_without_selector() {
        let raw = encode(&[Token::Uint(9.into()), Token::Bytes(b"abc".to_vec())]);
        api(&format!("(uint n,bytes b)=t.read(uint256).decode({});halt n+len(b);", literal(&raw)),
            &[(0, Returned(word(12)))]);
    }

    #[test]
    fn narrowed_signature_has_distinct_boolean_result_check() {
        api("bool b=t.read(uint8).decode(bytes(callvalue()));halt b;",
            &[(1, Returned(vec![1])), (2, Reverted(vec![]))]);
    }

    #[test]
    fn constructor_has_no_selector() {
        api("halt t.constructor(uint256).encode(callvalue());", &[(42, Returned(bytes(&word(42))))]);
    }

    #[test]
    fn error_encoding_includes_selector() {
        let sig = short_signature("Failed", &[ParamType::Uint(256)]).to_vec();
        api("halt t.Failed(uint256).encode(callvalue());", &[(7, Returned(bytes(&[sig,word(7)].concat())))]);
    }

    #[test]
    fn error_decode_checks_selector_and_complete_body() {
        let sig = short_signature("Failed", &[ParamType::Uint(256)]).to_vec();
        let valid = [sig,word(7)].concat();
        let mut wrong = valid.clone();
        wrong[0] ^= 1;
        for (raw, expected) in [
            (valid.clone(), Returned(word(7))),
            (wrong, Reverted(vec![])),
            (valid[..35].to_vec(), Reverted(vec![])),
            ([valid, word(0)].concat(), Reverted(vec![])),
        ] {
            api(&format!("uint n=t.Failed(uint256).decode({});halt n;", literal(&raw)), &[(0,expected)]);
        }
    }

    #[test]
    fn identical_receiver_text_can_resolve_different_outputs_in_separate_modules() {
        let a = r#"[{"type":"function","name":"get","stateMutability":"view","inputs":[],"outputs":[{"type":"bool"}]}]"#;
        let b = r#"[{"type":"function","name":"get","stateMutability":"view","inputs":[],"outputs":[{"type":"uint256"}]}]"#;
        run("import l from 'a/lib.mul';import r from 'b/lib.mul';if(l.f()){halt r.f();}revert;", &[
            ("a/lib.mul", "import t from 'api.json';export fn f()->bool{return t.get().decode(bytes(uint(1)));}"),
            ("b/lib.mul", "import t from 'api.json';export fn f()->uint{return t.get().decode(bytes(callvalue()));}"),
            ("a/api.json", a), ("b/api.json", b),
        ], &[(19,Returned(word(19)))]);
    }

    #[test]
    fn imported_struct_and_explicit_tuple_have_identical_calldata() {
        let json = r#"[{"type":"function","name":"send","stateMutability":"nonpayable","inputs":[
        {"type":"tuple[]","components":[{"type":"uint256"},{"type":"bytes"}]}],"outputs":[]}]"#;
        let sig = short_signature("send", &[ParamType::Array(Box::new(
            ParamType::Tuple(vec![ParamType::Uint(256),ParamType::Bytes])
        ))]);
        let mut expected = sig.to_vec();
        expected.extend(encode(&[Token::Array(vec![Token::Tuple(vec![
            Token::Uint(7.into()),Token::Bytes(b"abc".to_vec()),
        ])])]));
        for param in ["types.Row[]", "(uint256,bytes)[]"] {
            let source = format!("import types from 'types.mul';import api from 'api.json';
            types.Row[] rows=[types.Row(callvalue(),'abc')]; halt api.send({param}).encode(rows);");
            run(&source, &[("api.json",json), ("types.mul","export struct Row {uint id; bytes data;}")],
                &[(7,Returned(bytes(&expected)))]);
        }
    }

    #[test]
    fn tuple_destination_preserves_nominal_type_for_later_dispatch() {
        let raw = encode(&[Token::Tuple(vec![Token::Uint(17.into()),Token::Bytes(b"abc".to_vec())])]);
        let source = format!("struct A {{uint id;bytes data;}}struct B {{uint id;bytes data;}}
        fn f(A x)->uint{{return x.id;}}fn f(B x)->uint{{return len(x.data);}}
        B row=((uint256,bytes)).decode({});halt f(row);", literal(&raw));
        run(&source, &[], &[(0, Returned(word(3)))]);
    }

    #[test]
    fn strict_tail_validation_survives_typed_emission() {
        let mut dirty = encode(&[Token::Bytes(vec![7]),Token::Bytes(vec![])]);
        dirty[127] = 1;
        for raw in [
            [word(64),word(64),word(0)].concat(),
            [word(96),word(64),word(0),word(0)].concat(),
            [word(96),word(128),word(0),word(0),word(0)].concat(),
            [word(64),word(96),word(32),word(0)].concat(),
            [word(64),word(96),word(0),word(0),word(0)].concat(),
            dirty,
        ] {
            run(&format!("(bytes a,bytes b)=(bytes,bytes).decode({});halt concat(a,b);",literal(&raw)),
                &[], &[(0,Reverted(vec![]))]);
        }
    }
}

mod properties {
    use super::*;
    use ethabi::{ParamType, Token, encode, short_signature};
    use proptest::prelude::*;

    fn payload() -> impl Strategy<Value = Vec<u8>> {
        prop_oneof![
            prop::collection::vec(any::<u8>(), 0..72),
            prop::sample::select(vec![0usize,1,19,20,21,31,32,33,63,64,65])
                .prop_flat_map(|n| prop::collection::vec(any::<u8>(), n)),
        ]
    }

    #[derive(Clone, Debug)]
    enum Expression {
        Input,
        Literal(u8),
        Add(Box<Self>, Box<Self>),
        Xor(Box<Self>, Box<Self>),
        Twice(Box<Self>),
    }

    impl Expression {
        fn render(&self) -> String {
            match self {
                Self::Input => "callvalue()".to_owned(),
                Self::Literal(n) => n.to_string(),
                Self::Add(a,b) => format!("({}+{})", a.render(), b.render()),
                Self::Xor(a,b) => format!("({}^{})", a.render(), b.render()),
                Self::Twice(x) => format!("twice({})", x.render()),
            }
        }

        fn eval(&self, input: u128) -> u128 {
            match self {
                Self::Input => input,
                Self::Literal(n) => u128::from(*n),
                Self::Add(a,b) => a.eval(input) + b.eval(input),
                Self::Xor(a,b) => a.eval(input) ^ b.eval(input),
                Self::Twice(x) => 2*x.eval(input),
            }
        }
    }

    fn expression() -> impl Strategy<Value = Expression> {
        prop_oneof![Just(Expression::Input), any::<u8>().prop_map(Expression::Literal)]
            .prop_recursive(4, 24, 2, |child| {
                prop_oneof![
                    (child.clone(),child.clone()).prop_map(|(a,b)| Expression::Add(Box::new(a),Box::new(b))),
                    (child.clone(),child.clone()).prop_map(|(a,b)| Expression::Xor(Box::new(a),Box::new(b))),
                    child.prop_map(|x| Expression::Twice(Box::new(x))),
                ]
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 32,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn generated_trees_combine_runtime_inputs_constants_and_overloads(expr in expression(), x in any::<u32>()) {
            let source = format!("fn twice(uint n)->uint{{return n+n;}}
            fn twice(bool b)->uint{{return 777;}}halt {};", expr.render());
            let a = checked(&source, &[]);
            let first = emit(&a);
            let second = emit(&a);
            prop_assert_eq!(&first, &second);
            for value in [0, u128::from(x), u128::from(u32::MAX)] {
                let expected = Returned(word(expr.eval(value)));
                prop_assert_eq!(execute(&first,value), expected);
            }
        }

        #[test]
        fn generated_control_flow_matches_independent_model(
            ops in prop::collection::vec((any::<bool>(),1u8..7), 1..8), x in any::<u16>()
        ) {
            let mut source = String::from("uint x=callvalue();");
            let mut expected = u128::from(x);
            for (branch,n) in ops {
                if branch {
                    source.push_str(&format!("if(x%2==0){{uint y=x/2;x=y;}}else{{uint y=x+{n};x=y;}}"));
                    expected = if expected % 2 == 0 { expected/2 } else { expected+u128::from(n) };
                } else {
                    source.push_str(&format!("{{uint i=0;while{{if(i=={n}){{break;}}i=i+1;
                    if(i%2==0){{continue;}}x=x+i;}}}}"));
                    expected += (1..=n).filter(|v| v%2==1).map(u128::from).sum::<u128>();
                }
            }
            source.push_str("halt x;");
            run(&source, &[], &[(x.into(),Returned(word(expected)))]);
        }

        #[test]
        fn renaming_alias_and_reordering_overloads_preserve_dispatch(
            suffix in any::<u16>(), delta in any::<u16>(), x in any::<u32>()
        ) {
            let numeric = format!("export fn f(uint n)->uint{{return n+{delta};}}");
            let boolean = "export fn f(bool b)->uint{return 0;}";
            for (alias,lib) in [("m".to_owned(),format!("{numeric}{boolean}")),
                                (format!("lib{suffix}"),format!("{boolean}{numeric}"))] {
                let source = format!("import {alias} from 'math.mul';halt {alias}.f(callvalue());");
                run(&source, &[("math.mul",&lib)], &[(x.into(),Returned(word(u128::from(x)+u128::from(delta))))]);
            }
        }

        #[test]
        fn import_graph_keeps_each_module_private_bindings(
            offsets in prop::collection::vec(any::<u8>(), 1..7), x in any::<u16>()
        ) {
            let mut files = vec![];
            for (index,offset) in offsets.iter().enumerate() {
                let (import,arg) = if index+1 == offsets.len() {
                    (String::new(),"n")
                } else {
                    (format!("import dep from './m{}.mul';", index+1),"dep.run(n)")
                };
                let body = format!("{import}fn step(uint n)->uint{{return n+{offset};}}
                export fn run(uint n)->uint{{return step({arg});}}");
                files.push((format!("lib/m{index}.mul"),body));
            }
            let imports: Vec<_> = files.iter().map(|(k,v)| (k.as_str(),v.as_str())).collect();
            let expected = u128::from(x)+offsets.iter().map(|v| u128::from(*v)).sum::<u128>();
            run("import m from 'lib/m0.mul';halt m.run(callvalue());",&imports,&[(x.into(),Returned(word(expected)))]);
        }

        #[test]
        fn identical_paths_and_spans_across_analyses_do_not_share_values(x in any::<u16>(), y in any::<u16>()) {
            prop_assume!(x!=y);
            let make = |n| {
                let source = format!("export fn f()->bytes{{return {};}}", literal(&word(n)));
                checked("import api from 'api.mul';halt api.f();", &[("api.mul",&source)])
            };
            let a = make(x.into());
            let b = make(y.into());
            prop_assert_eq!(execute(&emit(&b),0), Returned(bytes(&word(y.into()))));
            prop_assert_eq!(execute(&emit(&a),0), Returned(bytes(&word(x.into()))));
        }

        #[test]
        fn same_hex_value_keeps_two_distinct_contexts(data in any::<[u8;20]>()) {
            let raw = literal(&data);
            let source = format!("bytes b={raw};address a={raw};halt concat(b,bytes(a));");
            run(&source,&[],&[(0,Returned(bytes(&data.repeat(2))))]);
        }

        #[test]
        fn generated_nested_lvalues_keep_original_and_check_runtime_index(
            xs in prop::collection::vec(any::<u16>(),1..8), index in any::<usize>(), replacement in any::<u16>()
        ) {
            let values = xs.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
            let source = format!("struct Row {{uint[] xs;}}Row a=Row([{values}]);Row b=a;
            b.xs[callvalue()]={replacement};halt concat(a.xs,b.xs);");
            let i = index % xs.len();
            let mut both = xs.repeat(2);
            both[xs.len()+i] = replacement;
            let body: Vec<_> = both.iter().flat_map(|x| word((*x).into())).collect();
            run(&source,&[],&[(i as u128,Returned(framed(both.len(),&body))),(xs.len() as u128,Reverted(vec![]))]);
        }

        #[test]
        fn short_circuit_and_constant_lengths_preserve_call_count(flags in prop::collection::vec(any::<bool>(),1..8)) {
            let mut body = String::new();
            for (i,flag) in flags.iter().enumerate() {
                body.push_str(&format!("bool b{i}={flag} && len([tick()])==1;"));
            }
            body.push_str("halt tick();");
            let expected = 1 + flags.iter().filter(|b| **b).count() as u128;
            run(&checks::counter(&body), &[], &[(0,Returned(word(expected)))]);
        }

        #[test]
        fn foldable_shapes_retain_conditional_reverts(n in 1usize..7, bad in any::<usize>()) {
            let terms = (0..n).map(|i| format!("9/(callvalue()-{i})")).collect::<Vec<_>>().join(",");
            let source = format!("halt len([{terms}])+7;");
            run(&source,&[],&[((bad % n) as u128,Reverted(vec![])),(n as u128,Returned(word(n as u128+7)))]);
        }

        #[test]
        fn abi_item_width_controls_selector_and_runtime_guard(width in 1u32..16, name in any::<u16>()) {
            let bits = 8*width;
            let max = (1u128 << bits)-1;
            let method = format!("pick{name}");
            let json = format!(r#"[{{"type":"function","name":"{method}","stateMutability":"view",
            "inputs":[{{"type":"uint{bits}"}}],"outputs":[]}}]"#);
            let source = format!("import a from 'abi.json';halt a.{method}(uint{bits}).encode(callvalue());");
            let mut expected = short_signature(&method,&[ParamType::Uint(bits as usize)]).to_vec();
            expected.extend(word(max));
            run(&source,&[("abi.json",&json)],&[(max,Returned(bytes(&expected))),(max+1,Reverted(vec![]))]);
        }

        #[test]
        fn nested_tuple_array_encoding_matches_ethabi(rows in prop::collection::vec((any::<u16>(),payload()),0..5)) {
            let mut source = String::from("struct Row {uint id;bytes data;}Row[] rows=Row[]();");
            let mut tokens = vec![];
            for (i,(id,data)) in rows.into_iter().enumerate() {
                source.push_str(&format!("bytes b{i}={};push(rows,Row({id},b{i}));",literal(&data)));
                tokens.push(Token::Tuple(vec![Token::Uint(id.into()),Token::Bytes(data)]));
            }
            source.push_str("halt (Row[]).encode(rows);");
            run(&source,&[],&[(0,Returned(bytes(&encode(&[Token::Array(tokens)]))))]);
        }

        #[test]
        fn dynamic_tuple_decode_checks_framing_and_consumes_all_bytes(
            id in any::<u16>(), data in payload(), extra in any::<u8>()
        ) {
            let raw = encode(&[Token::Tuple(vec![Token::Uint(id.into()),Token::Bytes(data.clone())])]);
            let value = bytes(&[word(id.into()),bytes(&data)].concat());
            let mut trailing = raw.clone();
            trailing.push(extra);
            for (input,expected) in [(&raw[..],Returned(value)),(&raw[..raw.len()-1],Reverted(vec![])),
                                     (&trailing[..],Reverted(vec![]))] {
                let source = format!("struct Row {{uint id;bytes data;}} Row x=(Row).decode({});halt x;",literal(input));
                run(&source,&[],&[(0,expected)]);
            }
        }

        #[test]
        fn imported_abi_function_output_is_owned_by_selected_module(
            first in any::<bool>(), input in 2u16..=u16::MAX
        ) {
            let make = |ty: &str, dst: &str| {
                let json = format!(r#"[{{"type":"function","name":"read","stateMutability":"view",
                "inputs":[],"outputs":[{{"type":"{ty}"}}]}}]"#);
                let source = format!("import t from 'api.json';{dst} n=t.read().decode(bytes(callvalue()));halt n;");
                checked(&source,&[("api.json",&json)])
            };
            let a = make("bool","bool");
            let b = make("uint256","uint");
            let order = if first { [&a,&b] } else { [&b,&a] };
            for analysis in order {
                let code = emit(analysis);
                if std::ptr::eq(analysis,&a) {
                    prop_assert_eq!(execute(&code,input.into()), Reverted(vec![]));
                } else {
                    prop_assert_eq!(execute(&code,input.into()), Returned(word(input.into())));
                }
            }
        }
    }
}

