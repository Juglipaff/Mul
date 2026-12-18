use std::collections::BTreeMap;

use mulc::lexer::lex;
use mulc::parser::parse;
use mulc::sema::{Analysis, ErrorKind, SemanticError, analyze};
use ErrorKind::*;

fn check_files(source: &str, imports: &[(&str, &str)]) -> Result<Analysis, SemanticError> {
    let tokens = lex(source).unwrap_or_else(|e| panic!("invalid lexer fixture {source:?}: {e}"));
    let program = parse(&tokens, source.len())
        .unwrap_or_else(|e| panic!("invalid parser fixture {source:?}: {e}"));
    let files: BTreeMap<String, String> = imports.iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect();
    analyze(&program, "main.mul", &files)
}

fn valid(source: &str) -> Analysis {
    check_files(source, &[]).unwrap_or_else(|e| panic!("rejected {source:?}: {e}"))
}

fn invalid_files(source: &str, imports: &[(&str, &str)], kind: ErrorKind) -> SemanticError {
    let Err(error) = check_files(source, imports) else {
        panic!("accepted {source:?}, expected {kind:?}");
    };
    assert_eq!(error.kind, kind, "{source:?}: {error}");
    let text = if error.file == "main.mul" {
        source
    } else {
        imports.iter().find(|(path, _)| *path == error.file)
            .unwrap_or_else(|| panic!("unknown diagnostic file: {}", error.file)).1
    };
    assert!(text.get(error.span.clone()).is_some(), "invalid span for {source:?}: {error}");
    assert!(!error.to_string().trim().is_empty());
    error
}

fn invalid(source: &str, kind: ErrorKind) -> SemanticError {
    invalid_files(source, &[], kind)
}

fn constant(expr: &str, expected: &[u8]) {
    let source = format!("halt {expr};");
    let analysis = valid(&source);
    assert_eq!(analysis.constant_bytes(5..5 + expr.len()), Some(expected), "{expr}");
}

fn word(n: u128) -> [u8; 32] {
    let mut bytes = [0; 32];
    bytes[16..].copy_from_slice(&n.to_be_bytes());
    bytes
}

macro_rules! accepts {
    ($($name:ident: $source:literal),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                valid($source);
            }
        )+
    };
}

macro_rules! rejects {
    ($($name:ident: $kind:ident => $source:literal),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                invalid($source, $kind);
            }
        )+
    };
}

mod bindings {
    use super::*;

    accepts! {
        empty_module: "",
        earlier_variable_visible: "uint x=1; uint y=x; halt y;",
        distinct_case: "uint x=1; bool X=true; if(X){halt x;}",
        outer_assignment: "uint n=1; { n=n+1; } halt n;",
        disjoint_blocks: "{uint x=1;} {bool x=true;}",
        disjoint_branches: "if(true){uint n=1;}else{bytes n=0x;}",
        disjoint_parameters: "fn a(uint x){} fn b(bool x){}",
        loop_control_inside_branches: "while { if(true){break;}else{continue;} }",
        nested_loop_control: "while { while {break;} continue; }",
        terminating_branches: "fn f(bool p)->uint {if(p){return 1;}else{revert;}}",
        halt_exits_function: "fn f()->uint {halt 1;}",
        trailing_return: "fn f(bool p)->bool {if(p){return false;} return true;}",
        void_return: "fn f(){return;} f();",
        void_fallthrough: "fn f(){} f();",
        discarded_pure_expression: "1+2;",
        discarded_identifier: "uint n=1; n;",
        discard_call_result: "fn f()->bool{return true;} f();",
        forward_function: "uint n=f(2); fn f(uint x)->uint{return x;}",
        forward_struct: "S a=S(true); struct S {bool flag;}",
        direct_recursion: "fn count(uint n)->uint{if(n==0){return 0;} return count(n-1);}",
        mutual_recursion: "fn a(){b();} fn b(){a();}",
        exact_overload: "fn f(bool x)->uint{return 1;} fn f(uint x)->bytes{return 0x;} uint a=f(false); bytes b=f(a);",
        overload_by_arity: "fn run(){} fn run(uint x){} run(); run(1);",
        overload_by_array_shape: "fn f(uint[] x){} fn f(uint[2] x){} uint[2] p=[1,2]; f(p); f(uint[]());",
        tuple_return: "fn pair()->(uint a,bool b){return (1,true);} (uint n,bool ok)=pair(); if(ok){halt n;}",
        top_level_discard_tuple: "call(caller(),0,0x);",
        tuple_names_visible: "(bool ok,bytes ret)=call(self(),0,0x); if(!ok){revert ret;} halt ret;",
        condition_from_comparison: "while {if(number()>1){break;}}",
        explicit_argument_instead_of_capture: "uint n=1; fn f(uint x)->uint{return x;} halt f(n);",
    }

    rejects! {
        unknown_read: UnknownName => "halt absent;",
        unknown_write: UnknownName => "absent=1;",
        forward_variable: UnknownName => "halt later; uint later=1;",
        self_reference: UnknownName => "uint x=x;",
        escaped_local: UnknownName => "{uint x=1;} halt x;",
        branch_leak: UnknownName => "if(true){uint x=1;}else{halt x;}",
        escaped_loop_local: UnknownName => "while{uint x=1;break;} halt x;",
        escaped_parameter: UnknownName => "fn f(bool p){} halt p;",
        top_level_capture: UnknownName => "uint global=1; fn f()->uint{return global;}",
        duplicate_variable: DuplicateName => "uint x=1; bool x=true;",
        duplicate_parameter: DuplicateName => "fn f(uint x, bool x){}",
        duplicate_tuple_binding: DuplicateName => "(bool x,bytes x)=call(self(),0,0x);",
        shadow_outer: Shadowing => "uint n=1; {uint n=2;}",
        shadow_parameter: Shadowing => "fn f(uint n){{bool n=true;}}",
        shadow_in_tuple: Shadowing => "bool ok=true; {(bool ok,bytes data)=call(self(),0,0x);}",
        builtin_variable: ReservedName => "uint len=3;",
        builtin_function: ReservedName => "fn call(){}",
        builtin_parameter: ReservedName => "fn f(uint gas){}",
        non_boolean_condition: TypeMismatch => "if(1){}",
        non_boolean_else_if: TypeMismatch => "if(true){}else if(0x){}",
        break_outside_loop: InvalidControlFlow => "break;",
        continue_outside_loop: InvalidControlFlow => "{continue;}",
        break_after_loop: InvalidControlFlow => "while{break;} break;",
        return_outside_function: InvalidControlFlow => "return;",
        return_inside_top_level_loop: InvalidControlFlow => "while{return 1;}",
        missing_return: MissingReturn => "fn f()->uint{}",
        partial_return: MissingReturn => "fn f(bool b)->uint{if(b){return 1;}}",
        void_returns_value: ArityMismatch => "fn f(){return 1;}",
        missing_return_value: ArityMismatch => "fn f()->uint{return;}",
        wrong_return_type: TypeMismatch => "fn f()->bool{return 1;}",
        tuple_return_count: ArityMismatch => "fn f()->(bool a,uint b){return true;}",
        swapped_return_slots: TypeMismatch => "fn f()->(bool a,uint b){return (1,true);}",
        unknown_function: UnknownName => "missing();",
        call_non_function: NotCallable => "uint x=1; x();",
        wrong_argument_count: ArityMismatch => "fn f(uint x){} f();",
        implicit_argument_cast: TypeMismatch => "fn f(uint x){} f(true);",
        void_as_value: TypeMismatch => "fn f(){} uint x=f();",
        duplicate_signature: DuplicateName => "fn f(uint a){} fn f(uint b){}",
        result_only_overload: DuplicateName => "fn f()->uint{return 1;} fn f()->bool{return true;}",
        unmatched_overload: NoMatchingOverload => "fn f(uint x){} fn f(bool x){} f(0x);",
        ambiguous_decimal_overload: AmbiguousOverload => "fn f(uint x){} fn f(sint x){} f(1);",
        tuple_as_scalar: ArityMismatch => "bool ok=call(self(),0,0x);",
        tuple_as_halt_payload: ArityMismatch => "halt call(self(),0,0x);",
        scalar_as_tuple: ArityMismatch => "fn f()->uint{return 1;} (uint x,uint y)=f();",
        wrong_binding_order: TypeMismatch => "(bytes data,bool ok)=call(self(),0,0x);",
        extra_binding: ArityMismatch => "(bool ok,bytes data,uint n)=call(self(),0,0x);",
    }

    #[test]
    fn diagnostic_points_to_first_unresolved_use_in_original_utf8() {
        let source = "/* λ */ uint known=1; halt known+missing; halt later;";
        let error = invalid(source, UnknownName);
        assert_eq!(error.file, "main.mul");
        assert_eq!(&source[error.span.clone()], "missing");
        assert!(error.to_string().contains("missing"));
    }

    #[test]
    fn duplicate_points_to_redeclaration() {
        let source = "uint x=1; /* 🦀 */ bool x=false;";
        let error = invalid(source, DuplicateName);
        let start = source.rfind('x').unwrap();
        assert_eq!(error.span, start..start + 1);
    }
}

mod types {
    use super::*;

    pub(super) const SCALARS: &[&str] = &["uint", "sint", "bool", "address", "bytes"];

    macro_rules! binary_cases {
        ($($name:ident: $op:literal, [$($allowed:literal),+], $result:literal);+ $(;)?) => {
            $(
                #[test]
                fn $name() {
                    for &a in SCALARS {
                        for &b in SCALARS {
                            let out = if $result == "same" { a } else { $result };
                            let source = format!("fn f({a} x,{b} y)->{out} {{return x {} y;}}", $op);
                            if a == b && [$($allowed),+].contains(&a) {
                                valid(&source);
                                let wrong = if out == "bool" { "uint" } else { "bool" };
                                invalid(&source.replace(&format!("->{out}"), &format!("->{wrong}")), TypeMismatch);
                            } else {
                                invalid(&source, TypeMismatch);
                            }
                        }
                    }
                }
            )+
        };
    }

    binary_cases! {
        addition: "+", ["uint","sint"], "same";
        subtraction: "-", ["uint","sint"], "same";
        multiplication: "*", ["uint","sint"], "same";
        division: "/", ["uint","sint"], "same";
        modulo: "%", ["uint","sint"], "same";
        power: "**", ["uint","sint"], "same";
        less: "<", ["uint","sint","address"], "bool";
        less_equal: "<=", ["uint","sint","address"], "bool";
        greater: ">", ["uint","sint","address"], "bool";
        greater_equal: ">=", ["uint","sint","address"], "bool";
        equality: "==", ["uint","sint","bool","address","bytes"], "bool";
        inequality: "!=", ["uint","sint","bool","address","bytes"], "bool";
        mask: "&", ["uint","sint","bool"], "same";
        bit_or: "|", ["uint","sint","bool"], "same";
        xor: "^", ["uint","sint","bool"], "same";
        left_shift: "<<", ["uint","sint"], "same";
        right_shift: ">>", ["uint","sint"], "same";
        conjunction: "&&", ["bool"], "bool";
        disjunction: "||", ["bool"], "bool";
    }

    #[test]
    fn unary_operator_matrix() {
        for (op, allowed) in [("!", &["bool"][..]), ("-", &["sint"][..]), ("~", &["uint","sint","bool"][..])] {
            for &ty in SCALARS {
                let source = format!("fn f({ty} x)->{ty} {{return {op}x;}}");
                if allowed.contains(&ty) {
                    valid(&source);
                } else {
                    invalid(&source, TypeMismatch);
                }
            }
        }
    }

    #[test]
    fn explicit_conversions_follow_cast_table() {
        for &from in SCALARS {
            for &to in SCALARS {
                if from == to {
                    continue;
                }
                let source = format!("fn f({from} x)->{to} {{return {to}(x);}}");
                if to == "address" && from != "bytes" {
                    invalid(&source, InvalidCast);
                } else {
                    valid(&source);
                }
            }
        }
    }

    #[test]
    fn assignments_never_insert_implicit_casts() {
        for &from in SCALARS {
            for &to in SCALARS {
                let source = format!("fn f({from} x,{to} y){{ y=x; }}");
                if from == to {
                    valid(&source);
                } else {
                    invalid(&source, TypeMismatch);
                }
            }
        }
    }

    accepts! {
        positive_signed_literal: "sint n=42;",
        negative_signed_literal: "sint n=-42;",
        address_literal: "address a=0x00112233445566778899AABBCCDDEEFF01234567;",
        twenty_bytes_in_bytes_context: "bytes b=0x00112233445566778899AABBCCDDEEFF01234567;",
        explicit_signed_conversion: "uint n=1; sint m=sint(n); sint z=m + sint(n);",
        dynamic_byte_length_cast: "fn f(bytes raw)->address{return address(raw);}",
        positional_construction: "struct S {uint n;bool b;} S s=S(1,true); uint x=s.n;",
        nested_field_assignment: "struct A {uint n;} struct B {A a;} B b=B(A(1)); b.a.n=2;",
        dynamic_self_recursion: "struct Tree {Tree[] children;} Tree root=Tree(Tree[]());",
        mutual_dynamic_recursion: "struct A {B b;} struct B {A[] parents;}",
        struct_equality: "struct S {uint n;} bool same=S(1)==S(2);",
        array_equality: "uint[] a=[1]; uint[] b=[2]; bool same=a!=b;",
        fixed_literal: "uint[2] a=[1,2]; a[1]=3;",
        dynamic_literal: "bool[] a=[true,false]; bool x=a[0];",
        nested_fixed_arrays: "uint[2][3] rows=[[1,2],[3,4],[5,6]]; rows[1][0]=4;",
        nested_dynamic_arrays: "uint[][] rows=[[1],[2,3]]; rows[1]=uint[]();",
        fixed_arrays_inside_dynamic: "uint[2][] rows=uint[2][](); push(rows,[1,2]);",
        dynamic_field_in_fixed_array: "struct S {bytes b;} S[2] a=[S(0x),S('x')]; a[1].b='abc';",
        typed_empty_array: "address[] owners=address[]();",
        zero_fixed_array_type: "fn size(uint[0] empty)->uint{return len(empty);}",
        runtime_array_index: "fn get(uint[] xs,uint i)->uint{return xs[i];}",
        runtime_divisor: "fn div(uint n,uint d)->uint{return n/d;}",
    }

    rejects! {
        unknown_type: UnknownType => "Missing x=1;",
        no_narrow_types: UnknownType => "uint8 x=1;",
        no_string_type: UnknownType => "string s='hi';",
        negative_unsigned: TypeMismatch => "uint n=-1;",
        integer_condition: TypeMismatch => "bool b=1;",
        text_is_not_address: TypeMismatch => "address a='abc';",
        short_hex_not_address: TypeMismatch => "address a=0x1234;",
        bytes_not_uint: TypeMismatch => "uint x=0xff;",
        composite_cast: InvalidCast => "uint[] a=[1]; bytes b=bytes(a);",
        struct_cast: InvalidCast => "struct A {uint n;} bytes b=bytes(A(1));",
        duplicate_struct: DuplicateName => "struct S {uint n;} struct S {bool x;}",
        duplicate_field: DuplicateName => "struct S {uint x; bool x;}",
        unknown_field_type: UnknownType => "struct S {Other x;}",
        direct_recursion: RecursiveType => "struct S {S child;}",
        fixed_array_recursion: RecursiveType => "struct S {S[2] children;}",
        mutual_recursion: RecursiveType => "struct A {B b;} struct B {A a;}",
        missing_field: UnknownField => "struct A {uint n;} A a=A(1); halt a.x;",
        write_missing_field: UnknownField => "struct A {uint n;} A a=A(1); a.x=3;",
        field_on_scalar: UnknownField => "uint x=1; halt x.n;",
        wrong_field_type: TypeMismatch => "struct A {uint n;} A a=A(1); a.n=false;",
        constructor_missing_argument: ArityMismatch => "struct A {uint n;} A a=A();",
        constructor_extra_argument: ArityMismatch => "struct A {uint n;} A a=A(1,2);",
        constructor_argument_order: TypeMismatch => "struct A {uint n;bool b;} A a=A(true,1);",
        distinct_nominal_structs: TypeMismatch => "struct A {uint n;} struct B {uint n;} A a=B(1);",
        mixed_literal: TypeMismatch => "uint[] xs=[1,true];",
        wrong_fixed_length: TypeMismatch => "uint[2] xs=[1];",
        wrong_nested_length: TypeMismatch => "uint[2][] xs=[[1,2],[3]];",
        fixed_to_dynamic: TypeMismatch => "uint[1] a=[1]; uint[] b=a;",
        wrong_empty_element: TypeMismatch => "bool[] xs=uint[]();",
        wrong_index_type: TypeMismatch => "uint[] a=[1]; halt a[false];",
        signed_index: TypeMismatch => "uint[] a=[1]; sint i=0; halt a[i];",
        scalar_indexing: TypeMismatch => "uint n=1; halt n[0];",
        invalid_element_write: TypeMismatch => "uint[] a=[1]; a[0]=true;",
        method_on_struct: NotCallable => "struct S {uint n;} S s=S(1); s.n();",
        wrong_array_equality: TypeMismatch => "uint[] a=[1]; uint[1] b=[1]; halt a==b;",
        incompatible_short_circuit_rhs: TypeMismatch => "bool b=false && 1;",
    }
}

mod builtins {
    use super::*;

    macro_rules! query {
        ($($name:ident: $out:literal),+ $(,)?) => {
            $(
                #[test]
                fn $name() {
                    let name = stringify!($name).trim_start_matches("query_");
                    valid(&format!("{} x={name}();", $out));
                    invalid(&format!("bool x={name}();"), TypeMismatch);
                    invalid(&format!("{name}(1);"), ArityMismatch);
                    invalid(&format!("uint {name}=0;"), ReservedName);
                }
            )+
        };
    }

    query! {
        query_self: "address", query_caller: "address", query_origin: "address",
        query_coinbase: "address", query_callvalue: "uint", query_gasprice: "uint",
        query_chainid: "uint", query_number: "uint", query_timestamp: "uint",
        query_basefee: "uint", query_prevrandao: "uint", query_gaslimit: "uint", query_gas: "uint",
    }

    accepts! {
        byte_operations: "bytes a=concat('a',0x01); uint n=len(a); bytes b=slice(a,0,n);",
        array_operations: "uint[] a=[1]; push(a,2); pop(a); uint[] b=concat(a,uint[]());",
        fixed_slice_is_dynamic: "uint[2] a=[1,2]; uint[] b=slice(a,0,1); push(b,3);",
        nested_mutable_array: "struct S {uint[] xs;} S s=S(uint[]()); push(s.xs,1); pop(s.xs);",
        runtime_empty_pop: "uint[] a=uint[](); pop(a);",
        runtime_slice_check: "fn part(bytes b,uint i)->bytes{return slice(b,i,1);}",
        hash_bytes: "bytes h=keccak('abc');",
        call_signature: "(bool ok,bytes data)=call(caller(),callvalue(),0x);",
        create_signature: "(bool ok,address deployed)=create(0,0x);",
        create2_signature: "(bool ok,address deployed)=create2(keccak(0x),0,0x);",
        dynamic_create2_salt: "fn deploy(bytes salt){create2(salt,0,0x);}",
        balance_query: "uint n=balance(caller());",
        code_size_query: "uint n=extcodesize(self());",
        code_hash_query: "bytes h=extcodehash(origin());",
        code_copy_query: "bytes code=extcodecopy(self(),0,10);",
        block_hash_query: "bytes h=blockhash(number());",
    }

    rejects! {
        scalar_len: TypeMismatch => "halt len(1);",
        concat_arity: ArityMismatch => "concat(0x,0x,0x);",
        concat_fixed: TypeMismatch => "uint[1] a=[1]; concat(a,a);",
        concat_different_elements: TypeMismatch => "concat(bool[](),uint[]());",
        mixed_concat: TypeMismatch => "concat(0x,uint[]());",
        slice_bad_start: TypeMismatch => "slice('abc',false,1);",
        slice_bad_length: TypeMismatch => "slice(0x,0,true);",
        slice_bad_sequence: TypeMismatch => "slice(1,0,1);",
        push_fixed: TypeMismatch => "uint[1] a=[1]; push(a,2);",
        pop_fixed: TypeMismatch => "uint[1] a=[1]; pop(a);",
        push_bytes: TypeMismatch => "bytes b=0x; push(b,1);",
        pop_bytes: TypeMismatch => "bytes b=0x; pop(b);",
        push_wrong_element: TypeMismatch => "bool[] a=bool[](); push(a,1);",
        void_pop: TypeMismatch => "uint[] a=[1]; uint x=pop(a);",
        hash_non_bytes: TypeMismatch => "keccak(1);",
        call_address: TypeMismatch => "call(1,0,0x);",
        call_value: TypeMismatch => "call(self(),true,0x);",
        call_data: TypeMismatch => "call(self(),0,1);",
        call_arity: ArityMismatch => "call(self(),0);",
        create_initcode: TypeMismatch => "create(0,true);",
        create_value: TypeMismatch => "create(false,0x);",
        create_wrong_result: TypeMismatch => "(bool ok,bytes result)=create(0,0x);",
        create2_salt: TypeMismatch => "create2(1,0,0x);",
        create2_arity: ArityMismatch => "create2(0x,0);",
        balance_argument: TypeMismatch => "balance(1);",
        code_size_argument: TypeMismatch => "extcodesize(false);",
        code_hash_argument: TypeMismatch => "extcodehash(0x);",
        code_copy_offset: TypeMismatch => "extcodecopy(self(),false,1);",
        code_copy_length: TypeMismatch => "extcodecopy(self(),0,0x);",
        block_hash_argument: TypeMismatch => "blockhash(caller());",
    }
}

mod constants {
    use super::*;

    const MAX: &str = "115792089237316195423570985008687907853269984665640564039457584007913129639935";
    const SIGN: &str = "57896044618658097711785492504343953926634992332820282019728792003956564819968";

    #[test]
    fn unsigned_upper_boundary() {
        constant(MAX, &[255; 32]);
        invalid("uint n=115792089237316195423570985008687907853269984665640564039457584007913129639936;", LiteralOutOfRange);
    }

    #[test]
    fn signed_boundaries() {
        valid(&format!("sint lo=-{SIGN}; sint hi=57896044618658097711785492504343953926634992332820282019728792003956564819967;"));
        invalid(&format!("sint n={SIGN};"), LiteralOutOfRange);
        invalid("sint n=-57896044618658097711785492504343953926634992332820282019728792003956564819969;", LiteralOutOfRange);
    }

    #[test]
    fn unsigned_wraparound() {
        constant(&format!("{MAX} + 1"), &word(0));
        constant("0-1", &[255; 32]);
    }

    #[test]
    fn signed_division_truncates_toward_zero() {
        let mut negative_two = [255; 32];
        negative_two[31] = 254;
        constant("-7 / sint(3)", &negative_two);
        constant("-7 % sint(3)", &[255; 32]);
    }

    #[test]
    fn arithmetic_folding() {
        constant("1+2*3", &word(7));
        constant("2**3**2", &word(512));
        constant("17/3", &word(5));
        constant("17%3", &word(2));
        constant("(15&6)^(1|2)", &word(5));
        constant("1<<257", &word(2));
        constant("16>>2", &word(4));
        constant("~0", &[255; 32]);
    }

    #[test]
    fn comparisons_and_boolean_operations() {
        for expr in ["2<3", "3>2", "2<=2", "3>=3", "1==1", "1!=2", "!false", "true&&true", "false||true", "true^false"] {
            constant(expr, &[1]);
        }
        constant("true && false", &[0]);
        constant("~true", &[0]);
        constant("-2 < -1", &[1]);
    }

    #[test]
    fn casts_keep_width_and_byte_order() {
        constant("uint(true)", &word(1));
        constant("uint(-1)", &[255; 32]);
        constant("bool(0)", &[0]);
        constant("bytes(false)", &[0]);
        constant("bytes(258)", &word(258));
        constant("bytes(-1)", &[255; 32]);
        constant("bool(0xff)", &[1]);
        constant("address('01234567890123456789')", b"01234567890123456789");
    }

    #[test]
    fn constant_lengths_are_byte_accurate() {
        constant("len('é🦀')", &word(6));
        constant("len(0x0001)", &word(2));
        constant("len(0x)", &word(0));
        constant("len(keccak('hi'))", &word(32));
        constant("len([true,false,true])", &word(3));
    }

    #[test]
    fn runtime_values_are_not_replaced_by_constants() {
        for expr in ["number()", "caller()", "gas()", "balance(self())", "timestamp()+1"] {
            let analysis = valid(&format!("halt {expr};"));
            assert!(analysis.constant_bytes(5..5 + expr.len()).is_none(), "{expr}");
        }
    }
}

mod modules {
    use super::*;

    const LIB: &str = "
    fn private(uint n)->uint{return n+1;}
    export fn next(uint n)->uint{return private(n);}
    struct Hidden {uint n;}
    export struct Order {address maker; uint amount;}
    uint local=1;
";

    fn library(body: &str) -> Result<Analysis, SemanticError> {
        check_files(&format!("import m from 'lib.mul'; {body}"), &[("lib.mul", LIB)])
    }

    #[test]
    fn qualified_exports_can_call_private_helpers() {
        library("m.Order o=m.Order(self(),m.next(1)); halt o.amount;").unwrap();
    }

    #[test]
    fn exported_and_local_names_do_not_collide() {
        library("fn next(){} next(); uint n=m.next(1);").unwrap();
    }

    #[test]
    fn two_namespaces_may_export_same_symbol() {
        check_files("import a from 'a.mul'; import b from 'b.mul'; uint x=a.f(); bool y=b.f();", &[
            ("a.mul","export fn f()->uint{return 1;}"),
            ("b.mul","export fn f()->bool{return true;}"),
        ]).unwrap();
    }

    #[test]
    fn relative_imports_and_shared_dependencies() {
        check_files("import a from 'src/a.mul'; import b from 'b.mul'; halt a.f()+b.g();", &[
            ("src/a.mul","import x from '../shared.mul'; export fn f()->uint{return x.value();}"),
            ("b.mul","import x from './shared.mul'; export fn g()->uint{return x.value();}"),
            ("shared.mul","export fn value()->uint{return 3;}"),
        ]).unwrap();
    }

    #[test]
    fn namespaces_do_not_export_private_or_executable_bindings() {
        for (body, kind) in [
            ("m.private(1);", PrivateItem),
            ("m.Hidden h=m.Hidden(1);", PrivateItem),
            ("halt m.local;", UnknownName),
            ("next(1);", UnknownName),
            ("halt m;", TypeMismatch),
            ("m.next(false);", TypeMismatch),
        ] {
            invalid_files(&format!("import m from 'lib.mul'; {body}"), &[("lib.mul",LIB)], kind);
        }
    }

    #[test]
    fn imported_struct_identity_includes_origin() {
        invalid_files("import a from 'a.mul'; import b from 'b.mul'; a.Order o=b.Order(self(),1);",
            &[("a.mul", LIB), ("b.mul", LIB)], TypeMismatch);
    }

    #[test]
    fn case_sensitive_imports() {
        invalid_files("import m from 'LIB.mul';", &[("lib.mul",LIB)], MissingImport);
    }

    #[test]
    fn duplicate_namespace() {
        invalid_files("import a from 'a.mul'; import a from 'b.mul';",
            &[("a.mul",""), ("b.mul","")], DuplicateName);
    }

    #[test]
    fn self_import_cycle() {
        invalid("import m from './main.mul';", ImportCycle);
    }

    #[test]
    fn indirect_cycle_through_relative_aliases() {
        invalid_files("import a from 'a.mul';", &[
            ("a.mul", "import b from 'dir/b.mul';"),
            ("dir/b.mul", "import a from '../a.mul';"),
        ], ImportCycle);
    }

    #[test]
    fn imported_error_reports_own_file_and_span() {
        let lib = "export fn f()->uint {return missing;}";
        let err = invalid_files("import m from 'lib.mul'; halt m.f();", &[("lib.mul",lib)], UnknownName);
        assert_eq!(err.file, "lib.mul");
        assert_eq!(&lib[err.span], "missing");
    }

    rejects! {
        missing_module: MissingImport => "import m from 'missing.mul';",
        missing_abi: MissingImport => "import a from 'missing.json';",
        no_extension: InvalidImport => "import m from 'lib';",
        unsupported_extension: InvalidImport => "import m from 'lib.sol';",
        absolute_path: InvalidImport => "import m from '/lib.mul';",
        backslash_path: InvalidImport => "import m from 'lib\\m.mul';",
    }
}

mod abi {
    use super::*;

    const ABI: &str = r#"[
    {"type":"function","name":"transfer","stateMutability":"nonpayable","inputs":[{"name":"to","type":"address"},{"name":"n","type":"uint256"}],"outputs":[{"name":"ok","type":"bool"}]},
    {"type":"function","name":"balanceOf","stateMutability":"view","inputs":[{"name":"owner","type":"address"}],"outputs":[{"name":"","type":"uint256"}]},
    {"type":"function","name":"read","stateMutability":"view","inputs":[],"outputs":[{"name":"n","type":"uint8"},{"name":"data","type":"bytes"}]},
    {"type":"function","name":"read","stateMutability":"view","inputs":[{"name":"who","type":"address"}],"outputs":[{"name":"ok","type":"bool"}]},
    {"type":"function","name":"submit","stateMutability":"nonpayable","inputs":[{"name":"orders","type":"tuple[]","components":[{"name":"who","type":"address"},{"name":"n","type":"uint256"}]}],"outputs":[]},
    {"type":"constructor","stateMutability":"nonpayable","inputs":[{"name":"n","type":"uint256"}]},
    {"type":"error","name":"Failed","inputs":[{"name":"code","type":"uint256"}]},
    {"type":"event","name":"Changed","anonymous":false,"inputs":[]},
    {"type":"fallback","stateMutability":"payable"},
    {"type":"receive","stateMutability":"payable"}
]"#;

    const IMPORT: &str = "import t from 'token.json'; ";

    fn with_abi(body: &str) -> Analysis {
        check_files(&format!("{IMPORT}{body}"), &[("token.json", ABI)])
            .unwrap_or_else(|e| panic!("rejected {body}: {e}"))
    }

    macro_rules! abi_cases {
        ($($name:ident: $kind:ident => $body:literal),+ $(,)?) => {
            $(
                #[test]
                fn $name() {
                    invalid_files(&format!("{IMPORT}{}", $body), &[("token.json", ABI)], $kind);
                }
            )+
        };
    }

    #[test]
    fn selectors_are_four_canonical_keccak_bytes() {
        for (signature, expected) in [
            ("transfer(address,uint256)", [0xa9,0x05,0x9c,0xbb]),
            ("balanceOf(address)", [0x70,0xa0,0x82,0x31]),
        ] {
            let expr = format!("t.{signature}.selector");
            let result = with_abi(&format!("halt {expr};"));
            let start = IMPORT.len() + 5;
            assert_eq!(result.constant_bytes(start..start+expr.len()), Some(expected.as_slice()));
        }
    }

    #[test]
    fn dependent_external_call() {
        with_abi("bytes input=t.balanceOf(address).encode(caller());
        (bool ok,bytes ret)=call(self(),0,input);
        if(!ok){revert ret;}
        uint n=t.balanceOf(address).decode(ret);
        halt t.transfer(address,uint256).encode(caller(),n/2);");
    }

    #[test]
    fn overload_selected_by_input_signature() {
        with_abi("(uint n,bytes data)=t.read().decode(0x); bool b=t.read(address).decode(data);");
    }

    #[test]
    fn constructor_and_error_inputs() {
        with_abi("bytes a=t.constructor(uint256).encode(1); bytes b=t.Failed(uint256).encode(2);
        uint code=t.Failed(uint256).decode(b); bytes selector=t.Failed(uint256).selector;");
    }

    #[test]
    fn struct_and_explicit_tuple_resolve_same_input() {
        with_abi("struct Order {address maker; uint amount;} Order[] orders=Order[]();
        bytes a=t.submit(Order[]).encode(orders);
        bytes b=t.submit((address,uint256)[]).encode(orders);");
    }

    #[test]
    fn overload_error_lists_alternatives() {
        let e = invalid_files(&format!("{IMPORT}halt t.read(bytes).selector;"),
            &[("token.json",ABI)], NoMatchingOverload);
        let message = e.to_string();
        assert!(message.contains("read()") && message.contains("read(address)"), "{message}");
    }

    #[test]
    fn invalid_abi_documents_are_rejected() {
        for data in ["{", "null", r#"{"abi":[]}"#, r#"[{"type":"function"}]"#] {
            invalid_files(IMPORT, &[("token.json",data)], InvalidAbi);
        }
    }

    #[test]
    fn duplicate_abi_signature_is_ambiguous() {
        let item = r#"{"type":"function","name":"f","inputs":[],"outputs":[],"stateMutability":"view"}"#;
        let data = format!("[{item},{item}]");
        invalid_files(&format!("{IMPORT}halt t.f().selector;"), &[("token.json",&data)], AmbiguousOverload);
    }

    abi_cases! {
        namespace_is_not_value: TypeMismatch => "halt t;",
        no_implicit_abi_dispatch: NotCallable => "t.transfer(self(),1);",
        absent_item: UnknownName => "halt t.absent().selector;",
        event_has_no_method: InvalidAbiItem => "halt t.Changed().selector;",
        fallback_has_no_method: InvalidAbiItem => "halt t.fallback().encode();",
        receive_has_no_method: InvalidAbiItem => "halt t.receive().encode();",
        constructor_has_no_selector: InvalidAbiItem => "halt t.constructor(uint256).selector;",
        selector_not_callable: NotCallable => "halt t.read().selector();",
        wrong_encode_arity: ArityMismatch => "halt t.transfer(address,uint256).encode(self());",
        wrong_encode_slot: TypeMismatch => "halt t.balanceOf(address).encode(true);",
        decode_needs_bytes: TypeMismatch => "uint n=t.balanceOf(address).decode(1);",
        wrong_output_type: TypeMismatch => "bool b=t.balanceOf(address).decode(0x);",
        wrong_output_count: ArityMismatch => "uint n=t.read().decode(0x);",
        no_decode_argument: ArityMismatch => "uint x=t.balanceOf(address).decode();",
        too_many_decode_arguments: ArityMismatch => "uint x=t.balanceOf(address).decode(0x,0x);",
    }

    accepts! {
        empty_signature: "bytes b=().encode();",
        text_slots: "bytes b=(string,bytes,bytes2).encode('abc',0x,0x1234);",
        signed_unsigned_slots: "uint x=1; sint y=-2; bytes b=(uint8,int128).encode(x,y);",
        runtime_narrowing: "fn f(uint n)->bytes{return (uint8).encode(n);}",
        runtime_bytes_width: "fn f(bytes b)->bytes{return (bytes4).encode(b);}",
        tuple_decode: "(address a, bool ok)=(address,bool).decode(0x);",
        struct_tuple: "struct S {uint n; bytes data;} S x=S(1,0x); halt ((uint256,bytes)).encode(x);",
        array_slots: "uint[2] a=[1,2]; bool[] b=bool[](); halt (uint8[2],bool[]).encode(a,b);",
        nested_slots: "uint[2][] a=uint[2][](); halt (uint256[2][]).encode(a);",
    }

    rejects! {
        anonymous_selector: InvalidAbiItem => "halt (uint256).selector;",
        wrong_boolean_slot: TypeMismatch => "halt (bool).encode(1);",
        wrong_address_slot: TypeMismatch => "halt (address).encode(1);",
        signed_to_unsigned: TypeMismatch => "sint n=-1; halt (uint256).encode(n);",
        unsigned_to_signed: TypeMismatch => "uint n=1; halt (int256).encode(n);",
        wrong_tuple_field_order: TypeMismatch => "struct S {bool b;uint n;} halt ((uint256,bool)).encode(S(true,1));",
        wrong_fixed_size: TypeMismatch => "uint[2] a=[1,2]; halt (uint256[3]).encode(a);",
        wrong_array_shape: TypeMismatch => "uint[] a=[1]; halt (uint256[1]).encode(a);",
        wrong_array_element: TypeMismatch => "bool[] a=[true]; halt (uint256[]).encode(a);",
        wrong_decode_shape: TypeMismatch => "uint n=(bytes).decode(0x);",
        malformed_uint_width: InvalidAbiType => "halt (uint7).encode(0);",
        oversized_signed_width: InvalidAbiType => "halt (int264).encode(-1);",
        zero_bytes_width: InvalidAbiType => "halt (bytes0).encode(0x);",
        oversized_bytes_width: InvalidAbiType => "halt (bytes33).encode(0x);",
    }
}

mod properties {
    use super::*;
    use proptest::prelude::*;
    use super::types::SCALARS;

    fn identifier() -> impl Strategy<Value = String> {
        "_[a-zA-Z0-9_]{1,18}"
    }

    fn scalar() -> impl Strategy<Value = &'static str> {
        prop::sample::select(SCALARS)
    }

    fn unsigned_tree() -> impl Strategy<Value = (String, u64)> {
        (0u64..256).prop_map(|n| (n.to_string(), n))
            .prop_recursive(5, 48, 2, |inner| {
                (inner.clone(), inner, prop::sample::select(vec!["+", "^", "|", "&"]))
                    .prop_map(|((a,x), (b,y), op)| {
                        let result = match op {
                            "+" => x + y,
                            "^" => x ^ y,
                            "|" => x | y,
                            "&" => x & y,
                            _ => unreachable!(),
                        };
                        (format!("({a}{op}{b})"), result)
                    })
            })
    }

    fn bool_tree() -> impl Strategy<Value = (String, bool)> {
        any::<bool>().prop_map(|b| (b.to_string(), b))
            .prop_recursive(5, 48, 2, |inner| {
                prop_oneof![
                    inner.clone().prop_map(|(a,x)| (format!("!({a})"), !x)),
                    (inner.clone(), inner, any::<bool>()).prop_map(|((a,x),(b,y),and)| {
                        if and {
                            (format!("({a}&&{b})"), x && y)
                        } else {
                            (format!("({a}||{b})"), x || y)
                        }
                    }),
                ]
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 256,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn generated_numeric_tree_folds_like_independent_model((expr, n) in unsigned_tree()) {
            constant(&expr, &word(n as u128));
        }

        #[test]
        fn boolean_trees_preserve_value_and_type((expr, b) in bool_tree()) {
            constant(&expr, &[u8::from(b)]);
            invalid(&format!("uint x={expr};"), TypeMismatch);
        }

        #[test]
        fn unsigned_product_uses_more_than_64_bits(a in any::<u64>(), b in any::<u64>()) {
            constant(&format!("{a}*{b}"), &word(u128::from(a)*u128::from(b)));
        }

        #[test]
        fn unsigned_shift_count_is_low_byte(count in any::<u16>()) {
            let bit = usize::from(count & 255);
            let mut expected = [0u8; 32];
            expected[31 - bit / 8] = 1 << (bit % 8);
            constant(&format!("1 << {count}"), &expected);
        }

        #[test]
        fn length_uses_original_utf8_bytes(text in "[^'\r\n]{0,48}") {
            constant(&format!("len('{text}')"), &word(text.len() as u128));
        }

        #[test]
        fn renaming_binding_preserves_resolution(name in identifier(), ty in scalar()) {
            valid(&format!("fn id({ty} {name})->{ty} {{return {name};}}"));
            invalid(&format!("fn id({ty} {name})->{ty} {{return {name}_other;}}"), UnknownName);
        }

        #[test]
        fn scope_visibility_ends_at_closing_brace(name in identifier(), depth in 1usize..12) {
            let prefix = "{".repeat(depth);
            let suffix = "}".repeat(depth);
            let body = format!("{prefix}uint {name}=1; {name}=2;{suffix}");
            valid(&body);
            invalid(&format!("{body} halt {name};"), UnknownName);
        }

        #[test]
        fn nested_redeclaration_is_always_shadowing(name in identifier(), depth in 1usize..12) {
            let prefix = "{".repeat(depth);
            let suffix = "}".repeat(depth);
            invalid(&format!("uint {name}=1; {prefix}bool {name}=true;{suffix}"), Shadowing);
        }

        #[test]
        fn loop_permission_does_not_escape(depth in 1usize..10, jump in prop::sample::select(vec!["break","continue"])) {
            let statement = format!("{}{jump};{}", "{".repeat(depth), "}".repeat(depth));
            valid(&format!("while {{ {statement} }}"));
            invalid(&format!("while {{break;}} {statement}"), InvalidControlFlow);
        }

        #[test]
        fn replacing_parameter_type_breaks_exact_call(from in scalar(), to in scalar()) {
            prop_assume!(from != to);
            let source = format!("fn sink({to} a){{}} fn run({from} x){{sink(x);}}");
            invalid(&source, TypeMismatch);
        }

        #[test]
        fn conditional_exit_requires_both_paths(flag in identifier(), value in any::<u32>()) {
            let prefix = format!("fn f(bool {flag})->uint {{if({flag}){{return {value};}}");
            valid(&format!("{prefix}else{{revert;}}}}"));
            invalid(&format!("{prefix}}}"), MissingReturn);
        }

        #[test]
        fn overload_order_does_not_change_selected_result(ty in scalar(), other in scalar()) {
            prop_assume!(ty != other);
            let a = format!("fn choose({ty} a)->bool{{return true;}}");
            let b = format!("fn choose({other} a)->bytes{{return 0x;}}");
            let use_case = format!("fn check({ty} arg)->bool{{return choose(arg);}}");
            valid(&format!("{a}{b}{use_case}"));
            valid(&format!("{b}{a}{use_case}"));
            invalid(&format!("{a}{b}fn check({ty} arg)->bytes{{return choose(arg);}}"), TypeMismatch);
        }

        #[test]
        fn fixed_array_lengths_are_exact(values in prop::collection::vec(any::<u16>(),1..16)) {
            let n = values.len();
            let items = values.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
            valid(&format!("uint[{n}] xs=[{items}];"));
            invalid(&format!("uint[{}] xs=[{items}];", n+1), TypeMismatch);
        }

        #[test]
        fn dynamic_array_element_is_invariant(ty in scalar(), other in scalar()) {
            prop_assume!(ty != other);
            valid(&format!("fn f({ty}[] xs,{ty} v){{push(xs,v);}}"));
            invalid(&format!("fn f({ty}[] xs,{other} v){{push(xs,v);}}"), TypeMismatch);
        }

        #[test]
        fn tuple_binding_order_is_significant(a in scalar(), b in scalar()) {
            prop_assume!(a != b);
            let f = format!("fn pair({a} x,{b} y)->({a} first,{b} second){{return (x,y);}}");
            let g = format!("fn test({a} x,{b} y)");
            valid(&format!("{f}{g}{{({a} m,{b} n)=pair(x,y);}}"));
            invalid(&format!("{f}{g}{{({b} m,{a} n)=pair(x,y);}}"), TypeMismatch);
        }

        #[test]
        fn diagnostics_stay_on_missing_name_after_multibyte_trivia(
            name in identifier(), count in 0usize..64
        ) {
            let prefix = format!("/*{}*/ halt ", "🦀".repeat(count));
            let source = format!("{prefix}{name};");
            let first = invalid(&source, UnknownName);
            let second = invalid(&source, UnknownName);
            prop_assert_eq!(&first.span, &second.span);
            prop_assert_eq!(first.span, prefix.len()..prefix.len()+name.len());
        }

        #[test]
        fn integer_abi_widths_preserve_signedness(units in 1usize..=32) {
            let bits = units * 8;
            valid(&format!("fn f(uint x,sint y){{halt (uint{bits},int{bits}).encode(x,y);}}"));
            invalid(&format!("fn f(uint x,sint y){{halt (uint{bits},int{bits}).encode(y,x);}}"), TypeMismatch);
        }

        #[test]
        fn fixed_bytes_widths_accept_dynamic_bytes(width in 1usize..=32) {
            valid(&format!("fn f(bytes b)->bytes{{return (bytes{width}).encode(b);}}"));
            invalid(&format!("fn f(bool b)->bytes{{return (bytes{width}).encode(b);}}"), TypeMismatch);
        }

        #[test]
        fn module_exports_control_access(name in identifier(), ty in scalar()) {
            let body = format!("fn {name}({ty} x)->{ty}{{return x;}}");
            let exported = format!("export {body}");
            let source = format!("import lib from 'm.mul'; fn useIt({ty} x)->{ty}{{return lib.{name}(x);}}");
            check_files(&source, &[("m.mul", &exported)]).unwrap();
            invalid_files(&source, &[("m.mul", &body)], PrivateItem);
        }
    }
}

