use mulc::ast::{Expr, Item, Program, Stmt};
use mulc::lexer::{Span, Spanned, Token, lex};
use mulc::parser::{ParseError, parse};

mod grammar {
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
}

mod expressions {
    use super::*;

    macro_rules! shapes {
        ($($name:ident: $input:literal => $expected:literal),+ $(,)?) => {
            $(
                #[test]
                fn $name() {
                    assert_eq!(expression($input), $expected, "{}", $input);
                }
            )+
        };
    }

    shapes! {
        plain_name: "alpha_2" => "alpha_2",
        number: "123456789012345678901234567890" => "123456789012345678901234567890",
        boolean_true: "true" => "true",
        boolean_false: "false" => "false",
        empty_hex: "0x" => "0x",
        bytes_order: "0x00aAfF" => "0x00aaff",
        address_bytes: "0x00112233445566778899aabbccddeeff01234567" => "0x00112233445566778899aabbccddeeff01234567",
        utf8_text: "'λ 🦀'" => "\"λ 🦀\"",
        literal_comment_markers: "\"/* ; */\"" => "\"/* ; */\"",
        negative_magnitude: "-42" => "(Minus 42)",
        logical_not: "!ready" => "(Not ready)",
        complement: "~bits" => "(BitNot bits)",
        unary_minus: "-value" => "(Minus value)",
        grouped_unary: "!(!x)" => "(Not (Not x))",
        redundant_groups: "(((a)))" => "a",
        tight_postfix: "-f(x).a[i]" => "(Minus ([] (. (call f x) a) i))",
        unary_before_power: "-a**b" => "(Power (Minus a) b)",
        unary_power_rhs: "a**-b" => "(Power a (Minus b))",
        right_associative_power: "a**b**c" => "(Power a (Power b c))",
        power_before_product: "a*b**c" => "(Star a (Power b c))",
        product_before_sum: "a+b*c" => "(Plus a (Star b c))",
        sum_before_shift: "a<<b+c" => "(Shl a (Plus b c))",
        shift_before_mask: "a&b>>c" => "(BitAnd a (Shr b c))",
        mask_before_xor: "a^b&c" => "(BitXor a (BitAnd b c))",
        xor_before_or: "a|b^c" => "(BitOr a (BitXor b c))",
        bit_or_before_comparison: "a<b|c" => "(Lt a (BitOr b c))",
        comparison_before_equality: "a==b>=c" => "(EqEq a (Ge b c))",
        equality_before_logical_and: "a&&b!=c" => "(And a (NotEq b c))",
        logical_and_before_or: "a||b&&c" => "(Or a (And b c))",
        left_associative_division: "a/b/c" => "(Slash (Slash a b) c)",
        mixed_product_chain: "a%b*c/d" => "(Slash (Star (Percent a b) c) d)",
        mixed_sum_chain: "a-b+c-d" => "(Minus (Plus (Minus a b) c) d)",
        mixed_shift_chain: "a<<b>>c" => "(Shr (Shl a b) c)",
        bit_and_chain: "a&b&c" => "(BitAnd (BitAnd a b) c)",
        xor_chain: "a^b^c" => "(BitXor (BitXor a b) c)",
        bit_or_chain: "a|b|c" => "(BitOr (BitOr a b) c)",
        logical_and_chain: "a&&b&&c" => "(And (And a b) c)",
        logical_or_chain: "a||b||c" => "(Or (Or a b) c)",
        comparison_on_both_sides: "a<=b==c>d" => "(EqEq (Le a b) (Gt c d))",
        explicit_left_power: "(a**b)**c" => "(Power (Power a b) c)",
        explicit_right_subtraction: "a-(b-c)" => "(Minus a (Minus b c))",
        explicit_sum: "(a+b)*c" => "(Star (Plus a b) c)",
        explicit_chained_comparison: "(a<b)<c" => "(Lt (Lt a b) c)",
        explicit_chained_equality: "a==(b!=c)" => "(EqEq a (NotEq b c))",
        adjacent_minus: "a--b" => "(Minus a (Minus b))",
        no_constant_folding: "1+2*3" => "(Plus 1 (Star 2 3))",
        zero_args: "f()" => "(call f)",
        nested_args: "f(a,g(b,c),d+e)" => "(call f a (call g b c) (Plus d e))",
        namespace_call: "math.add(a,b)" => "(call (. math add) a b)",
        postfix_order: "book.orders[i+1].price" => "(. ([] (. book orders) (Plus i 1)) price)",
        call_result_index: "f(x)[i][j]" => "([] ([] (call f x) i) j)",
        parenthesized_base: "(a+b)[i]" => "([] (Plus a b) i)",
        nested_array_literal: "[[1,2],[3,4]]" => "(array (array 1 2) (array 3 4))",
        expression_array: "[a+b,f(c),d[0]]" => "(array (Plus a b) (call f c) ([] d 0))",
        array_then_index: "[1,2][i]" => "([] (array 1 2) i)",
        comments_do_not_change_precedence: "x/* + */+y// )\n*z" => "(Plus x (Star y z))",
    }

    #[test]
    fn nested_spans_exclude_trivia_but_cover_internal_comments() {
        let source = "/*λ*/ halt  a /* inner */ + b * c  ;";
        let program = accepted(source);
        let root = halt_value(&program);
        assert_eq!(&source[root.span.clone()], "a /* inner */ + b * c");
        let Expr::Binary { left, right, .. } = &root.value else { panic!("expected sum") };
        assert_eq!(&source[left.span.clone()], "a");
        assert_eq!(&source[right.span.clone()], "b * c");
        let Expr::Binary { left, right, .. } = &right.value else { panic!("expected product") };
        assert_eq!(&source[left.span.clone()], "b");
        assert_eq!(&source[right.span.clone()], "c");
    }
}

mod diagnostics {
    use super::*;

    macro_rules! invalid {
        ($($name:ident: $source:literal),+ $(,)?) => {
            $(
                #[test]
                fn $name() {
                    rejected($source);
                }
            )+
        };
    }

    invalid! {
        stray_semicolon: ";",
        stray_closing_brace: "}",
        stray_else: "else {}",
        trailing_garbage: "halt; }",
        trailing_incomplete_declaration: "halt; uint x =",
        extra_statement_separator: "halt;;",
        missing_statement_separator: "halt 1 revert;",
        import_missing_namespace: "import from 'a.mul';",
        import_missing_from: "import m 'a.mul';",
        import_missing_path: "import m from ;",
        unquoted_path: "import m from a.mul;",
        hex_import: "import m from 0x;",
        glob_import: "import * from 'a.mul';",
        named_import: "import {x} from 'a.mul';",
        renamed_import: "import x as y from 'a.mul';",
        multiple_import_names: "import a,b from 'a.mul';",
        import_missing_terminator: "import x from 'a.mul'",
        reserved_import_name: "import if from 'a.mul';",
        exported_import: "export import x from 'a.mul';",
        exported_variable: "export uint n=1;",
        repeated_export: "export export fn f() {}",
        dangling_export: "export",
        missing_struct_name: "struct { uint n; }",
        empty_struct: "struct S {}",
        field_missing_name: "struct S { uint; }",
        field_missing_type: "struct S { n; }",
        field_missing_separator: "struct S { uint n bool b; }",
        field_initializer: "struct S { uint n=1; }",
        field_trailing_comma: "struct S { uint n, }",
        method_in_struct: "struct S { fn f() {} }",
        unclosed_struct: "struct S { uint x;",
        nested_function: "fn f(){ fn g() {} }",
        nested_struct: "{ struct S { uint n; } }",
        nested_import: "fn f(){ import m from 'x.mul'; }",
        missing_function_name: "fn () {}",
        keyword_function_name: "fn if() {}",
        missing_parameter_list: "fn f {}",
        unnamed_parameter: "fn f(uint) {}",
        missing_parameter_type: "fn f(x) {}",
        missing_parameter_comma: "fn f(uint x bool y) {}",
        trailing_parameter_comma: "fn f(uint x,) {}",
        default_parameter: "fn f(uint x=1) {}",
        missing_arrow: "fn f() uint {}",
        missing_return_type: "fn f() -> {}",
        empty_return_signature: "fn f() -> () {}",
        unnamed_tuple_returns: "fn f() -> (uint,bytes) {}",
        trailing_return_comma: "fn f() -> (uint a,) {}",
        function_prototype: "fn f();",
        function_missing_block: "fn f() return;",
        missing_return_semicolon: "fn f() { return }",
        unparenthesized_return_tuple: "fn f() { return a,b; }",
        trailing_return_value_comma: "fn f() { return (a,b,); }",
        uninitialized_variable: "uint n;",
        missing_initializer: "uint n=;",
        missing_equals: "uint n 1;",
        reserved_binding: "uint while=1;",
        declaration_without_terminator: "uint x=1",
        invalid_array_length: "uint[x] xs=arr;",
        negative_array_length: "uint[-1] xs=arr;",
        computed_array_length: "uint[1+2] xs=arr;",
        unclosed_array_type: "uint[2 xs=arr;",
        missing_tuple_name: "(uint, bool b)=f();",
        missing_tuple_type: "(x, bool b)=f();",
        trailing_binding_comma: "(uint a,)=f();",
        missing_binding_equals: "(uint a,bool b) f();",
        assignment_to_call: "f()=1;",
        assignment_to_literal: "1=2;",
        assignment_to_expression: "a+b=c;",
        assignment_to_call_field: "f().a=b;",
        assignment_to_group: "(x)=y;",
        chained_assignment: "x=y=z;",
        compound_assignment: "x+=1;",
        missing_rhs: "a[i].x=;",
        missing_field: "x.=y;",
        missing_index: "x[]=y;",
        missing_condition_group: "if ok {}",
        missing_condition: "if () {}",
        missing_branch_block: "if (ok) halt;",
        missing_else_block: "if (x) {} else halt;",
        duplicate_else: "if (x) {} else {} else {}",
        conditional_while: "while (ok) {}",
        while_missing_block: "while break;",
        break_with_value: "while {break 1;}",
        continue_with_value: "while {continue 2;}",
        continue_missing_semicolon: "while {continue}",
        unclosed_nested_block: "{{}",
        halt_multiple_values: "halt a,b;",
        revert_multiple_values: "revert a,b;",
        halt_missing_terminator: "halt",
        revert_missing_terminator: "revert 'oops'",
        no_operand_after_unary: "halt !;",
        invalid_unary_plus: "halt +x;",
        missing_left_operand: "halt *x;",
        missing_right_operand: "halt x+;",
        adjacent_operands: "halt x y;",
        adjacent_literals: "halt 1 2;",
        ternary_like_missing_operator: "halt a (b) c;",
        assignment_in_expression: "halt a=b;",
        unclosed_group: "halt (x;",
        extra_closing_paren: "halt (x));",
        mismatched_closing_bracket: "halt (x];",
        chained_relations: "halt a<b<c;",
        mixed_relations: "halt a<=b>c;",
        chained_equality: "halt a==b==c;",
        mixed_equality: "halt a!=b==c;",
        empty_array_literal: "halt [];",
        leading_array_comma: "halt [,x];",
        trailing_array_comma: "halt [x,];",
        missing_array_comma: "halt [x y];",
        unclosed_array_literal: "halt [x,y;",
        empty_index: "halt a[];",
        multi_index: "halt a[x,y];",
        unclosed_index: "halt a[x;",
        dangling_dot: "halt x.;",
        double_dot: "halt x..y;",
        numeric_member: "halt x.1;",
        call_missing_argument: "f(,x);",
        call_double_comma: "f(x,,y);",
        call_trailing_comma: "f(x,);",
        call_missing_comma: "f(x y);",
        unclosed_call: "f(x;",
        abi_signature_trailing_comma: "halt token.f(address,).selector;",
        abi_signature_leading_comma: "halt (,uint256).encode(n);",
        abi_nested_signature_missing_slot: "halt ((address,,bytes),bool).encode(x,b);",
        abi_unclosed_type_array: "halt (bytes32[).encode(a);",
        abi_unclosed_tuple: "halt (address,uint256.encode(x,y);",
        abi_encode_trailing_comma: "halt (uint256).encode(x,);",
        abi_decode_missing_close: "halt (uint256).decode(raw;",
    }

    macro_rules! diagnostic {
        ($($name:ident: $prefix:literal, $bad:literal, $suffix:literal),+ $(,)?) => {
            $(
                #[test]
                fn $name() {
                    let start = $prefix.len();
                    error_at(concat!($prefix, $bad, $suffix), start..start + $bad.len());
                }
            )+
        };
    }

    diagnostic! {
        first_error_wins: "uint a=", ";", " halt +;",
        multibyte_prefix_counts_bytes: "/* 🦀 */ halt 'λ' + ", ";", "",
        whole_unexpected_keyword: "uint ", "while", "=1;",
        second_relation: "halt a<b", ">=", "c;",
        second_equality: "halt a!=b", "==", "c;",
        wrong_terminator: "halt f(a", "]", ";",
        missing_statement_terminator: "halt 1\n", "revert", ";",
        extra_input: "halt; /*ok*/ ", "}", "",
        eof_after_comment: "halt 42 // last λ", "", "",
        eof_inside_call: "halt f(1, ", "", "",
        eof_inside_block: "while {\n halt;\n", "", "",
        eof_after_operator: "halt a **  ", "", "",
        eof_after_import: "import x from 'x.mul'\r\n", "", "",
    }
}

mod properties {
    use super::*;
    use proptest::prelude::*;

    type Case = (String, String);

    const BINARY: &[(&str, &str, u8)] = &[
        ("||", "Or", 1), ("&&", "And", 2),
        ("==", "EqEq", 3), ("!=", "NotEq", 3),
        ("<", "Lt", 4), ("<=", "Le", 4), (">", "Gt", 4), (">=", "Ge", 4),
        ("|", "BitOr", 5), ("^", "BitXor", 6), ("&", "BitAnd", 7),
        ("<<", "Shl", 8), (">>", "Shr", 8),
        ("+", "Plus", 9), ("-", "Minus", 9),
        ("*", "Star", 10), ("/", "Slash", 10), ("%", "Percent", 10),
        ("**", "Power", 11),
    ];

    fn name() -> impl Strategy<Value = String> {
        "_[a-zA-Z0-9_]{1,12}"
    }

    fn tree() -> impl Strategy<Value = Case> {
        let leaf = prop_oneof![
            name(),
            any::<u64>().prop_map(|value| value.to_string()),
            any::<bool>().prop_map(|value| value.to_string()),
        ].prop_map(|s| (s.clone(), s));

        leaf.prop_recursive(5, 64, 3, |inner| {
            prop_oneof![
                (prop::sample::select(BINARY), inner.clone(), inner.clone())
                    .prop_map(|((symbol, op, _), (a, x), (b, y))| {
                        (format!("({a} {symbol} {b})"), format!("({op} {x} {y})"))
                    }),
                (prop::sample::select(vec![("!", "Not"), ("~", "BitNot"), ("-", "Minus")]), inner.clone())
                    .prop_map(|((symbol, op), (a, x))| {
                        (format!("({symbol}({a}))"), format!("({op} {x})"))
                    }),
                (name(), inner.clone(), inner.clone()).prop_map(|(f, (a, x), (b, y))| {
                    (format!("{f}({a},{b})"), format!("(call {f} {x} {y})"))
                }),
                (inner.clone(), inner.clone()).prop_map(|((a, x), (b, y))| {
                    (format!("[{a},{b}]"), format!("(array {x} {y})"))
                }),
                (name(), inner, name()).prop_map(|(base, (a, x), field)| {
                    (format!("{base}[{a}].{field}"), format!("(. ([] {base} {x}) {field})"))
                }),
            ]
        })
    }

    fn type_name() -> impl Strategy<Value = String> {
        (
            prop::sample::select(vec!["uint", "sint", "address", "bytes", "bool", "lib.Order", "Node"]),
            prop::collection::vec(prop::sample::select(vec!["[]", "[0]", "[1]", "[32]"]), 0..5),
        ).prop_map(|(base, suffixes)| format!("{base}{}", suffixes.concat()))
    }

    fn token_stream() -> impl Strategy<Value = String> {
        prop::collection::vec(
            prop::sample::select(vec![
                "fn", "struct", "export", "import", "from", "uint", "bool", "x", "a", "0",
                "true", "'λ'", "0xff", "if", "else", "while", "return", "break", "continue",
                "halt", "revert", "{", "}", "(", ")", "[", "]", ";", ",", ".", "=", "->",
                "&&", "**", "+", "-", "!", "<", "==", "encode", "decode", "selector",
            ]),
            0..80,
        ).prop_map(|parts| parts.join(" "))
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 256,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn generated_expression_preserves_tree((source, expected) in tree()) {
            prop_assert_eq!(expression(&source), expected);
        }

        #[test]
        fn extra_parentheses_preserve_structure((source, expected) in tree(), depth in 1usize..12) {
            let wrapped = format!("{}{}{}", "(".repeat(depth), source, ")".repeat(depth));
            prop_assert_eq!(expression(&wrapped), expected);
        }

        #[test]
        fn trivia_between_tokens_preserves_tree(
            (source, expected) in tree(),
            gap in prop::sample::select(vec![" \t", "\r\n", " /* λ */ ", " // */\n "])
        ) {
            let parts: Vec<_> = lex(&source).unwrap().into_iter().map(|token| &source[token.span]).collect();
            prop_assert_eq!(expression(&parts.join(gap)), expected);
        }

        #[test]
        fn arbitrary_binary_pairs_respect_binding_power(
            (first, op1, p) in prop::sample::select(BINARY),
            (second, op2, q) in prop::sample::select(BINARY)
        ) {
            let source = format!("a {first} b {second} c");
            if p == q && matches!(p, 3 | 4) {
                rejected(&format!("halt {source};"));
            } else {
                let expected = if p > q || (p == q && p != 11) {
                    format!("({op2} ({op1} a b) c)")
                } else {
                    format!("({op1} a ({op2} b c))")
                };
                prop_assert_eq!(expression(&source), expected);
            }
        }

        #[test]
        fn generated_argument_order_is_preserved(args in prop::collection::vec(tree(), 1..6)) {
            let (inputs, expected): (Vec<_>, Vec<_>) = args.into_iter().unzip();
            let source = format!("f({})", inputs.join(","));
            prop_assert_eq!(expression(&source), format!("(call f {})", expected.join(" ")));
        }

        #[test]
        fn generated_types_work_in_fields_parameters_and_returns(ty in type_name()) {
            let source = format!("struct S {{ {ty} field; }} fn id({ty} x) -> {ty} {{ return x; }}");
            prop_assert_eq!(accepted(&source).items.len(), 2);
        }

        #[test]
        fn statement_spans_recover_original_order(items in prop::collection::vec(tree(), 1..8)) {
            let statements: Vec<_> = items.iter().map(|(s, _)| format!("halt {s};")).collect();
            let source = statements.join("\n/* 🦀 */ ");
            let program = accepted(&source);
            prop_assert_eq!(program.items.len(), statements.len());
            let mut end = 0;
            for (item, expected) in program.items.iter().zip(&statements) {
                prop_assert!(item.span.start >= end);
                prop_assert_eq!(source.get(item.span.clone()), Some(expected.as_str()));
                end = item.span.end;
            }
        }

        #[test]
        fn generated_expressions_parse_deterministically((source, _) in tree()) {
            prop_assert_eq!(expression(&source), expression(&source));
        }

        #[test]
        fn deleting_required_semicolon_reports_eof((source, _) in tree()) {
            let incomplete = format!("halt {source} // λ");
            error_at(&incomplete, incomplete.len()..incomplete.len());
        }

        #[test]
        fn wrong_closer_is_located((source, _) in tree()) {
            let prefix = format!("halt f({source}");
            error_at(&format!("{prefix}];"), prefix.len()..prefix.len() + 1);
        }

        #[test]
        fn trailing_invalid_token_is_never_ignored((source, _) in tree()) {
            let prefix = format!("halt {source}; /* λ */ ");
            error_at(&format!("{prefix}}}"), prefix.len()..prefix.len() + 1);
        }

        #[test]
        fn missing_operand_is_rejected((symbol, _, _) in prop::sample::select(BINARY), n in name()) {
            let prefix = format!("halt {n} {symbol} ");
            error_at(&format!("{prefix};"), prefix.len()..prefix.len() + 1);
        }

        #[test]
        fn missing_nested_block_close_is_rejected(depth in 1usize..48) {
            let source = format!("{}halt;{}", "{".repeat(depth), "}".repeat(depth - 1));
            error_at(&source, source.len()..source.len());
        }

        #[test]
        fn arbitrary_token_streams_do_not_panic_and_errors_have_valid_spans(source in token_stream()) {
            if let Err(error) = parse_source(&source) {
                prop_assert!(source.get(error.span.clone()).is_some());
                if error.span.is_empty() {
                    prop_assert_eq!(error.span.start, source.len());
                } else {
                    let tokens = lex(&source).unwrap();
                    prop_assert!(tokens.iter().any(|token| token.span == error.span));
                }
            }
        }
    }
}


fn parse_source(source: &str) -> Result<Program, ParseError> {
    let tokens = lex(source).unwrap_or_else(|e| panic!("invalid lexer fixture {source:?}: {e}"));
    parse(&tokens, source.len())
}

fn accepted(source: &str) -> Program {
    parse_source(source).unwrap_or_else(|e| panic!("rejected {source:?}: {e}"))
}

fn rejected(source: &str) -> ParseError {
    match parse_source(source) {
        Ok(_) => panic!("accepted invalid syntax {source:?}"),
        Err(error) => error,
    }
}

fn error_at(source: &str, span: Span) {
    let error = rejected(source);
    assert_eq!(error.span, span, "{source:?}: {error}");
    assert!(!error.to_string().trim().is_empty());
}

fn halt_value(program: &Program) -> &Spanned<Expr> {
    let [item] = program.items.as_slice() else {
        panic!("expected a single item");
    };
    let Item::Statement(Stmt::Halt(Some(value))) = &item.value else {
        panic!("expected halt with a value");
    };
    value
}

fn shape(expr: &Spanned<Expr>) -> String {
    match &expr.value {
        Expr::Ident(name) => name.clone(),
        Expr::Literal(Token::UintLit(digits)) => digits.clone(),
        Expr::Literal(Token::True) => "true".into(),
        Expr::Literal(Token::False) => "false".into(),
        Expr::Literal(Token::TextLit(s)) => format!("{s:?}"),
        Expr::Literal(Token::HexLit(bytes)) => {
            let digits: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            format!("0x{digits}")
        }
        Expr::Unary { op, operand } => format!("({op:?} {})", shape(operand)),
        Expr::Binary { op, left, right } => format!("({op:?} {} {})", shape(left), shape(right)),
        Expr::Field { base, name } => format!("(. {} {name})", shape(base)),
        Expr::Index { base, index } => format!("([] {} {})", shape(base), shape(index)),
        Expr::Call { callee, args } => {
            let mut parts = vec![shape(callee)];
            parts.extend(args.iter().map(shape));
            format!("(call {})", parts.join(" "))
        }
        Expr::Array(elements) => {
            let parts: Vec<_> = elements.iter().map(shape).collect();
            format!("(array {})", parts.join(" "))
        }
        _ => panic!("unexpected expression at {:?}", expr.span),
    }
}

fn expression(source: &str) -> String {
    let program = accepted(&format!("halt {source};"));
    shape(halt_value(&program))
}
