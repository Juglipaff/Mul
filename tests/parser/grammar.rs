use super::*;

macro_rules! programs {
    ($($name:ident: $count:literal => $source:literal),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                assert_eq!(accepted($source).items.len(), $count, "{}", $source);
            }
        )+
    };
}

programs! {
    empty_module: 0 => "",
    only_trivia: 0 => " \t// x\r\n/* λ */",
    executable_module: 3 => "uint a = 1; a = a + 1; halt a;",
    mixed_top_level_order: 5 => "run(); import m from 'm.mul'; struct T { uint x; } fn run() {} halt;",
    library_module: 2 => "export struct A { uint n; } export fn make() -> A { return A(0); }",
    module_namespace: 1 => "import math from '../lib/math.mul';",
    abi_namespace: 1 => "import token from \"abi/erc20.json\";",
    unicode_path: 1 => "import m from 'modules/λ.mul';",
    imports_are_not_loaded: 2 => "import m from 'missing.mul'; m.doSomething();",
    user_struct: 1 => "struct Order { address maker; uint amount; bytes data; }",
    exported_struct: 1 => "export struct Batch { Order[] orders; bool enabled; }",
    self_array_field: 1 => "struct Node { Node[] children; }",
    qualified_field_type: 1 => "struct Book { lib.Order[2][] orders; }",
    unnamed_void_return: 1 => "fn ping() { return; }",
    empty_function: 1 => "fn noop() {}",
    single_return: 1 => "fn inc(uint n) -> uint { return n+1; }",
    named_returns: 1 => "fn f(uint a, bytes b) -> (bool ok, bytes data) { return (true,b); }",
    qualified_return: 1 => "export fn all(lib.Order[] xs) -> lib.Order[] { return xs; }",
    return_grouped_expression: 1 => "fn f() -> uint { return (x+y)*z; }",
    tuple_return_expressions: 1 => "fn f() -> (uint a, bool b) { return (g(1,2), x<y); }",
    multiple_functions: 2 => "fn f(uint a) {} fn f(bytes b) {}",
    forward_reference: 2 => "first(); fn first() { first(); }",
    mutual_recursion: 2 => "fn a() { b(); } fn b() { a(); }",
    scalar_declarations: 5 => "uint u=0; sint i=-1; bool b=true; address a=addr; bytes data=0x;",
    fixed_zero_array_type: 1 => "uint[0] xs = other;",
    fixed_array: 1 => "uint[3] xs = [1,2,3];",
    array_of_arrays: 1 => "uint[2][] rows = [[1,2],[3,4]];",
    empty_array: 1 => "uint[] xs = uint[]();",
    qualified_empty_array: 1 => "m.Order[] xs = m.Order[]();",
    nested_empty_array: 1 => "uint[2][] xs = uint[2][]();",
    qualified_construction: 1 => "lib.Order o = lib.Order(maker,amount);",
    tuple_binding: 1 => "(bool ok, bytes ret) = call(to,0,data);",
    tuple_binding_qualified_types: 1 => "(m.Order x, uint[] ys) = read();",
    function_or_constructor: 2 => "Order x = Order(a,b); use(x);",
    assignment: 1 => "x = 1;",
    nested_lvalue: 1 => "a[i+1].orders[f(x,y)].price = g(a,b);",
    index_or_type_suffix: 2 => "T[2] items = [a,b]; items[2] = c;",
    field_or_qualified_type: 2 => "lib.T value = x; value.field = y;",
    discarded_calls: 3 => "noop(); m.run(a,b); call(to,0,0x);",
    conversions: 5 => "halt uint(x); halt sint(x); halt bytes(x); halt address(x); halt bool(x);",
    empty_block: 1 => "{}",
    nested_blocks: 1 => "{{uint a=1;} {uint b=2;}}",
    simple_branch: 1 => "if (ok) { halt; }",
    branch_and_else: 1 => "if (ok) {} else { revert; }",
    chained_branches: 1 => "if (a) {} else if (b) {} else if (c) {} else {}",
    nested_branches: 1 => "if (a) { if (b) {} else {} } else {}",
    empty_headerless_loop: 1 => "while {}",
    loop_control: 1 => "while { if (done) { break; } else { continue; } }",
    nested_loops: 1 => "while { while { break; } continue; }",
    halt_forms: 2 => "halt; halt f(1,2);",
    revert_forms: 2 => "revert; revert 'failure';",
    exit_inside_function: 1 => "fn f() { if (ok) { halt result; } revert reason; }",
    call_builtin: 1 => "(bool ok, bytes data) = call(target, value, payload);",
    create_builtin: 1 => "(bool ok,address a)=create(0,init);",
    create2_builtin: 1 => "(bool ok,address a)=create2(salt,0,init);",
    abi_selector: 1 => "halt token.transfer(address,uint256).selector;",
    abi_empty_inputs: 1 => "halt token.totalSupply().encode();",
    abi_encode: 1 => "bytes data=token.transfer(address,uint256).encode(to,amount);",
    abi_decode: 1 => "uint n=token.balanceOf(address).decode(data);",
    abi_decode_binding: 1 => "(uint a, bytes b)=abi.read().decode(ret);",
    abi_constructor: 1 => "halt abi.constructor(uint256,bytes).encode(1,0x);",
    abi_error: 1 => "halt abi.Failed(bytes4).decode(reason);",
    abi_struct_alias: 1 => "halt abi.submit(Order[]).encode(orders);",
    abi_fixed_dynamic_arrays: 1 => "halt abi.f(uint256[3][],bytes32[][2]).selector;",
    abi_nested_tuple_array: 1 => "halt abi.f((address,(uint256,bytes)[])[]).encode(xs);",
    anonymous_empty_tuple: 1 => "halt ().encode();",
    anonymous_single_slot: 1 => "halt (uint256).encode(x);",
    anonymous_multiple_slots: 1 => "halt (address,uint256,string).encode(to,n,s);",
    anonymous_nested_tuple: 1 => "halt ((address,uint256),bytes[]).encode(order,xs);",
    anonymous_decode: 1 => "(uint n, bool b) = (uint256,bool).decode(raw);",
    contextual_method_names: 3 => "uint encode=1; uint decode=2; uint selector=3;",
    unknown_names_deferred: 1 => "halt unresolved.field;",
    incompatible_types_deferred: 1 => "uint n = false;",
    invalid_arity_deferred: 1 => "call();",
    duplicate_names_deferred: 2 => "uint x=1; uint x=2;",
    invalid_condition_type_deferred: 1 => "if (42) {}",
    divide_by_zero_deferred: 1 => "halt 1/0;",
    comments_between_every_part: 1 => "if/**/(/*x*/true)// comment\n{halt/**/1;}",
    dependent_calls: 5 => "import token from 't.json'; (bool ok,bytes ret)=call(t,0,token.balanceOf(address).encode(owner)); if(!ok){revert ret;} uint n=token.balanceOf(address).decode(ret); halt n/2;",
}

#[test]
fn item_spans_preserve_declaration_and_execution_order() {
    let source = " // λ\nimport m from 'm.mul';\n /* */ export fn f() { m.g(); }\n f(); halt; ";
    let program = accepted(source);
    let slices: Vec<_> = program.items.iter().map(|item| &source[item.span.clone()]).collect();
    assert_eq!(slices, ["import m from 'm.mul';", "export fn f() { m.g(); }", "f();", "halt;"]);
}

#[test]
fn exit_kinds_and_optional_operands_remain_distinct() {
    let program = accepted("halt; revert; halt 1; revert 'why';");
    let [a,b,c,d] = program.items.as_slice() else { panic!("expected four exits") };
    assert!(matches!(&a.value, Item::Statement(Stmt::Halt(None))));
    assert!(matches!(&b.value, Item::Statement(Stmt::Revert(None))));
    let Item::Statement(Stmt::Halt(Some(value))) = &c.value else { panic!("expected halt") };
    assert_eq!(shape(value), "1");
    let Item::Statement(Stmt::Revert(Some(value))) = &d.value else { panic!("expected revert") };
    assert_eq!(shape(value), "\"why\"");
}

#[test]
fn import_keeps_namespace_and_unquoted_path() {
    let program = accepted("import helpers from '../lib/math.mul';");
    let Item::Import { name, path } = &program.items[0].value else { panic!("expected import") };
    assert_eq!(name, "helpers");
    assert_eq!(path, "../lib/math.mul");
}

#[test]
fn field_order_and_visibility_are_preserved() {
    let program = accepted("export struct Trade { address seller; uint amount; bytes data; }");
    let Item::Struct { exported, name, fields } = &program.items[0].value else {
        panic!("expected struct");
    };
    assert!(*exported);
    assert_eq!(name, "Trade");
    let names: Vec<_> = fields.iter().map(|field| field.name.as_str()).collect();
    assert_eq!(names, ["seller", "amount", "data"]);
}

#[test]
fn function_preserves_parameter_order_and_body() {
    let program = accepted("fn sub(uint x, uint y) -> uint { return x-y; }");
    let Item::Function { exported, name, params, body, .. } = &program.items[0].value else {
        panic!("expected function");
    };
    assert!(!*exported);
    assert_eq!(name, "sub");
    let names: Vec<_> = params.iter().map(|param| param.name.as_str()).collect();
    assert_eq!(names, ["x", "y"]);
    assert_eq!(body.len(), 1);
    let Stmt::Return(values) = &body[0].value else { panic!("expected return") };
    assert_eq!(values.iter().map(shape).collect::<Vec<_>>(), ["(Minus x y)"]);
}

#[test]
fn tuple_binding_and_call_preserve_order() {
    let program = accepted("(bool ok, bytes data) = call(to,0,input);");
    let Item::Statement(Stmt::TupleDecl { bindings, value }) = &program.items[0].value else {
        panic!("expected tuple declaration");
    };
    let names: Vec<_> = bindings.iter().map(|binding| binding.name.as_str()).collect();
    assert_eq!(names, ["ok", "data"]);
    assert_eq!(shape(value), "(call call to 0 input)");
}

#[test]
fn indexed_assignment_retains_target_and_rhs() {
    let program = accepted("book.orders[i+1].price = price * 2;");
    let Item::Statement(Stmt::Assign { target, value }) = &program.items[0].value else {
        panic!("expected assignment");
    };
    assert_eq!(shape(target), "(. ([] (. book orders) (Plus i 1)) price)");
    assert_eq!(shape(value), "(Star price 2)");
}

#[test]
fn loop_preserves_branch_and_control_flow_order() {
    let program = accepted("while { if (done) { break; } continue; }");
    let Item::Statement(Stmt::While(body)) = &program.items[0].value else {
        panic!("expected loop");
    };
    assert_eq!(body.len(), 2);
    let Stmt::If { condition, then_body, else_branch } = &body[0].value else {
        panic!("expected conditional");
    };
    assert_eq!(shape(condition), "done");
    assert!(else_branch.is_none());
    assert_eq!(then_body.len(), 1);
    assert!(matches!(&then_body[0].value, Stmt::Break));
    assert!(matches!(&body[1].value, Stmt::Continue));
}
