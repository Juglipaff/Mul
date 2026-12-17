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
