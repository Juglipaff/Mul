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
