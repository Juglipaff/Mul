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
