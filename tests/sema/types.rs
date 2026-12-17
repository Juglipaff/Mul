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
