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
    discarded_pure_expression: InvalidStatement => "1+2;",
    discarded_identifier: InvalidStatement => "uint n=1; n;",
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
