use super::*;
use ir::{Block, Builtin, Checks, Expr, Function, Program, Stmt, Target, Value};
use sema::SemanticType as Ty;

fn value(ty: Ty, value: Expr) -> Value { Value { origin: None, ty, value } }
fn number(n: u128) -> Value { value(Ty::Uint, Expr::Constant(word(n))) }
fn local(id: usize) -> Value { value(Ty::Uint, Expr::Local(id)) }
fn decl(binding: usize, value: Value) -> Stmt { Stmt::Decl { binding, value } }
fn exit(v: Value) -> Stmt { Stmt::Halt(Some(v)) }
fn assign(id: usize, value: Value) -> Stmt { Stmt::Assign { target: local(id), value } }

fn call(ty: Ty, target: Target, args: Vec<Value>) -> Value {
    value(ty, Expr::Call { target, args, checks: Checks::Required })
}

fn input() -> Value {
    call(Ty::Uint, Target::Builtin(Builtin::CallValue), vec![])
}

fn branch(yes: Block, no: Block) -> Stmt {
    Stmt::If {
        condition: value(Ty::Bool, Expr::Binary {
            op: lexer::Token::EqEq, left: Box::new(input()), right: Box::new(number(0)),
            check_divisor: false,
        }),
        then_body: yes, else_branch: Some(Box::new(Stmt::Block(no))),
    }
}

fn program(body: Block) -> Program { Program { body, ..Default::default() } }

fn reject(p: Program, reasons: &str) {
    let mut analysis = typed("halt;");
    analysis.ir = Some(p);
    let result = codegen::generate_typed(&analysis);
    let error = result.expect_err("invalid IR accepted by typed emission");
    let diagnostic = format!("{error:#}").to_lowercase();
    assert!(reasons.split('|').any(|s| diagnostic.contains(s)),
        "expected diagnostic about {reasons}, got {diagnostic}");
}

macro_rules! invalid {
    ($($name:ident, $reasons:literal, $body:expr;)+) => {
        $(#[test]
        fn $name() { reject(program($body), $reasons); })+
    };
}

invalid! {
    absent_binding, "local|binding|variable", vec![exit(local(9))];
    dead_use_before_definition, "local|binding|variable|before",
        vec![decl(1,local(2)),decl(2,input()),exit(number(1))];
    self_initialization, "local|binding|initial|variable", vec![decl(1,local(1)),exit(local(1))];
    duplicate_binding, "duplicate|already|redefin", vec![decl(1,input()),decl(1,number(2)),exit(local(1))];
    assignment_without_binding, "local|binding|variable|target", vec![assign(4,input()),exit(number(0))];
    expired_block_local, "local|binding|scope|variable",
        vec![Stmt::Block(vec![decl(1,input())]),exit(local(1))];
    expired_branch_local, "local|binding|scope|variable",
        vec![branch(vec![decl(1,input())],vec![]),exit(local(1))];
    expired_loop_local, "local|binding|scope|variable",
        vec![Stmt::While(vec![decl(1,input()),Stmt::Break]),exit(local(1))];
    uninitialized_reservation, "initial|assign|reserved|defined", vec![Stmt::Reserve(7),exit(local(7))];
    missing_write_on_else, "initial|assign|reserved|defined",
        vec![Stmt::Reserve(7),branch(vec![assign(7,input())],vec![]),exit(local(7))];
    missing_write_on_break, "initial|assign|reserved|defined",
        vec![Stmt::Reserve(7),Stmt::While(vec![branch(vec![Stmt::Break],vec![]),
            assign(7,input()),Stmt::Break]),exit(local(7))];
    wrong_local_type, "type|bool|uint",
        vec![decl(1,input()),exit(value(Ty::Bool,Expr::Local(1)))];
    incompatible_write, "type|bool|uint|assign",
        vec![decl(1,input()),assign(1,value(Ty::Bool,Expr::Constant(vec![1]))),exit(local(1))];
    constant_as_place, "target|place|assign|lvalue",
        vec![Stmt::Assign{target:number(3),value:input()}];
    noncanonical_boolean, "bool|constant|literal", vec![exit(value(Ty::Bool,Expr::Constant(vec![2])))];
    short_address, "address|width|constant|literal", vec![exit(value(Ty::Address,Expr::Constant(vec![0;19])))];
    void_exit_value, "void|type|constant", vec![exit(value(Ty::Void,Expr::Constant(vec![])))];
    mismatched_binary_result, "binary|type|result|operator",
        vec![exit(value(Ty::Bool,Expr::Binary{op:lexer::Token::Plus,left:Box::new(input()),
            right:Box::new(number(1)),check_divisor:false}))];
    wrong_array_length, "length|array|arity|size",
        vec![exit(value(Ty::Array(Box::new(Ty::Uint),Some(2)),Expr::Array(vec![input()])))];
    wrong_array_element, "element|array|type",
        vec![exit(value(Ty::Array(Box::new(Ty::Bool),None),Expr::Array(vec![input()])))];
    indexing_scalar, "index|array|type",
        vec![exit(value(Ty::Uint,Expr::Index{base:Box::new(input()),index:Box::new(number(0)),check_bounds:true}))];
    non_boolean_condition, "condition|bool|type",
        vec![Stmt::If{condition:input(),then_body:vec![exit(number(1))],else_branch:None}];
    break_outside_loop, "break|loop", vec![Stmt::Break];
    continue_outside_loop, "continue|loop", vec![Stmt::Continue];
    return_in_entry, "return|function", vec![Stmt::Return(vec![])];
    unreachable_invalid_control_flow, "break|loop|unreachable", vec![exit(input()),Stmt::Break];
    unknown_function, "function|callee|target", vec![exit(call(Ty::Uint,Target::Function(91),vec![]))];
    missing_builtin_argument, "len|argument|arity|operand",
        vec![exit(call(Ty::Uint,Target::Builtin(Builtin::Len),vec![]))];
    extra_builtin_argument, "callvalue|argument|arity|operand",
        vec![exit(call(Ty::Uint,Target::Builtin(Builtin::CallValue),vec![input()]))];
    wrong_builtin_result, "type|result|callvalue",
        vec![exit(call(Ty::Bool,Target::Builtin(Builtin::CallValue),vec![]))];
    wrong_abi_argument, "type|abi|slot|bool|encode",
        vec![exit(call(Ty::Bytes,Target::Encode{slots:vec![abi::Slot::Bool],selector:None},vec![input()]))];
    malformed_encoding_evidence, "proof|check|encoding|arity|slot",
        vec![exit(value(Ty::Bytes,Expr::Call{target:Target::Encode{
            slots:vec![abi::Slot::Uint(8)],selector:None},args:vec![input()],checks:Checks::Encoding(vec![])}))];
}

fn with_function() -> Program {
    let mut p = program(vec![exit(call(Ty::Uint, Target::Function(0), vec![input()]))]);
    p.functions.push(Function { id: 0, params: vec![1], results: 1,
        body: vec![Stmt::Return(vec![local(1)])] });
    p
}

#[test]
fn function_identity_must_be_unique() {
    let mut p = with_function();
    p.functions.push(p.functions[0].clone());
    reject(p, "duplicate|function|already");
}

#[test]
fn function_cannot_capture_entry_binding() {
    let mut p = with_function();
    p.body.insert(0, decl(8, input()));
    p.functions[0].body = vec![Stmt::Return(vec![local(8)])];
    reject(p, "local|binding|scope|variable");
}

#[test]
fn incorrect_function_argument_count() {
    let mut p = with_function();
    p.body = vec![exit(call(Ty::Uint, Target::Function(0), vec![]))];
    reject(p, "arity|argument|parameter");
}

#[test]
fn wrong_return_arity_even_in_dead_function() {
    let mut p = with_function();
    p.body = vec![exit(number(1))];
    p.functions[0].body = vec![Stmt::Return(vec![])];
    reject(p, "return|arity|result");
}

#[test]
fn missing_return_on_one_function_path() {
    let mut p = with_function();
    p.functions[0].body = vec![branch(vec![Stmt::Return(vec![local(1)])], vec![])];
    reject(p, "return|fall|path|result");
}

#[test]
fn tuple_binding_count_must_match_results() {
    let mut analysis = typed("fn pair(uint x)->(uint a,uint b){return (x,x+1);}
        (uint first,uint second)=pair(callvalue());halt first;");
    let mut p = analysis.ir.take().unwrap();
    let Stmt::TupleDecl { bindings, .. } = &mut p.body[0] else { panic!("tuple fixture") };
    bindings.pop();
    reject(p, "tuple|arity|binding|result");
}

#[test]
fn field_index_outside_record_layout() {
    let mut analysis = typed("struct R {uint x;}R r=R(callvalue());halt r.x;");
    let mut p = analysis.ir.take().unwrap();
    let Stmt::Halt(Some(Value { value: Expr::Field { index, .. }, .. })) = &mut p.body[1]
        else { panic!("field fixture") };
    *index = 1;
    reject(p, "field|layout|index");
}

#[test]
fn initialized_on_every_reaching_path() {
    for alternative in [assign(7, number(22)), exit(number(22))] {
        let mut a = typed("halt;");
        a.ir = Some(program(vec![Stmt::Reserve(7),
            branch(vec![assign(7, number(11))], vec![alternative]), exit(local(7))]));
        let bytes = codegen::generate_typed(&a).unwrap();
        for (n, expected) in [(0,11), (1,22)] {
            assert_eq!(runtime::observe(&bytes,n).0,
                runtime::model(&example("", n, false, word(expected))));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn invalid_word_width_never_reaches_literal_fast_path(
        size in prop_oneof![0usize..32, 33usize..66], byte in any::<u8>(), revert in any::<bool>()
    ) {
        let v = value(Ty::Uint, Expr::Constant(vec![byte; size]));
        let stmt = if revert { Stmt::Revert(Some(v)) } else { exit(v) };
        reject(program(vec![stmt]), "width|length|uint|constant|literal|size");
    }

    #[test]
    fn out_of_scope_local_at_arbitrary_depth(id in 1usize..10000, depth in 1usize..8) {
        let mut stmt = decl(id,input());
        for _ in 0..depth { stmt = Stmt::Block(vec![stmt]); }
        reject(program(vec![stmt,exit(local(id))]), "scope|local|binding|variable");
    }

    #[test]
    fn reused_ids_across_call_frames_are_legal(id in 1usize..1000, n in 0u64..50) {
        let mut p = with_function();
        p.functions[0].params = vec![id];
        p.functions[0].body = vec![Stmt::Return(vec![local(id)])];
        p.body = vec![decl(id,input()),exit(call(Ty::Uint,Target::Function(0),vec![local(id)]))];
        let mut a = typed("halt;");
        a.ir = Some(p);
        let out = codegen::generate_typed(&a).unwrap();
        prop_assert_eq!(runtime::observe(&out,n).0,runtime::model(&example("",n,false,word(n.into()))));
    }
}
