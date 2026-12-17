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
