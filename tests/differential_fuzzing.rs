use mulc::{ast, lexer, parser};
use proptest::prelude::*;
use serde_json::{Value as Json, json};

#[allow(dead_code)]
#[path = "../src/abi/mod.rs"]
mod abi;
#[allow(dead_code)]
#[path = "../src/ir.rs"]
mod ir;
#[allow(dead_code)]
#[path = "../src/sema/mod.rs"]
mod sema;

#[allow(dead_code)]
mod codegen {
    include!("../src/codegen/mod.rs");

    pub(super) fn before_passes(mut analysis: Analysis) -> Result<Vec<u8>> {
        emit(analysis.ir.as_mut().context("missing entry program")?)
    }
}

mod runtime {
    include!("common/runtime.rs");
    include!("common/observe.rs");
}

#[path = "common/differential.rs"]
mod harness;
mod programs {
    use super::*;
    use ethabi::{Token, encode};
    use revm::primitives::U256;
    use sha3::{Digest, Keccak256};

    fn expressions() -> impl Strategy<Value = (String, U256)> {
        let leaves = prop_oneof![
            Just(("callvalue()".to_string(), U256::from(13))),
            Just(("0".to_string(), U256::ZERO)),
            Just((U256::MAX.to_string(), U256::MAX)),
            any::<u32>().prop_map(|n| (n.to_string(), U256::from(n))),
        ];
        leaves.prop_recursive(4, 24, 2, |inner| {
            (inner.clone(), inner, 0..6u8).prop_map(|((a, x), (b, y), op)| {
                let (symbol, value) = match op {
                    0 => ("+", x.wrapping_add(y)),
                    1 => ("-", x.wrapping_sub(y)),
                    2 => ("*", x.wrapping_mul(y)),
                    3 => ("^", x ^ y),
                    4 => ("|", x | y),
                    _ => ("&", x & y),
                };
                (format!("({a} {symbol} {b})"), value)
            })
        })
    }

    #[test]
    fn full_width_expression_trees() {
        campaign("arithmetic", expressions().prop_map(|(expr, expected)| {
            example(format!("halt {expr};"), 13, false, expected.to_be_bytes::<32>().to_vec())
        }));
    }

    #[test]
    fn generated_branch_and_loop_histories() {
        campaign("loops", (0u64..10, 1u64..10, 0u64..5, 0u64..12).prop_map(|(n, k, skip, stop)| {
            let src = format!("uint acc=0;uint i=0;while{{
            if(i==callvalue()){{break;}}i=i+1;
            if(i=={stop}){{break;}}if(i%5=={skip}){{continue;}}
            if(i%2==0){{acc=acc+i*{k};}}else{{acc=acc+i;}}
        }}halt acc;");
            let sum: u64 = (1..=n).take_while(|i| *i != stop).filter(|i| i % 5 != skip)
                .map(|i| if i % 2 == 0 { i*k } else { i }).sum();
            example(src, n, false, word(sum.into()))
        }));
    }

    #[test]
    fn dynamic_array_snapshots_and_updates() {
        campaign("updates", prop::collection::vec((0u8..4, any::<u8>()), 1..10)
            .prop_map(|edits| {
                let mut source = String::from("uint[] a=[callvalue(),2,3];uint[] old=a;");
                let mut model = vec![5u128, 2, 3];
                for (op, n) in edits {
                    let index = n as usize % model.len();
                    match op {
                        0 => {
                            source.push_str(&format!("push(a,{n});"));
                            model.push(n.into());
                        }
                        1 if model.len() > 1 => {
                            source.push_str("pop(a);");
                            model.pop();
                        }
                        2 => {
                            source.push_str(&format!("a[{index}]=a[{index}]+callvalue();"));
                            model[index] += 5;
                        }
                        _ => {
                            source.push_str(&format!("a[{index}]={n};"));
                            model[index] = n.into();
                        }
                    }
                }
                source.push_str("halt concat(old,a);");
                let mut payload = ((model.len() + 3) as u32).to_le_bytes().to_vec();
                payload.extend([5,2,3].into_iter().chain(model).flat_map(word));
                example(source, 5, false, payload)
            }));
    }

    #[test]
    fn bounds_after_mutation() {
        campaign("bounds", (0u64..6, any::<bool>()).prop_map(|(i, grow)| {
            let change = if grow { "push(a,40);" } else { "pop(a);" };
            let source = format!("uint[] a=[10,20,30];uint i=callvalue();
            if(i>=len(a)){{revert 'first';}}uint x=a[i];{change}halt x+a[i];");
            match i {
                3.. => example(source, i, true, framed(b"first")),
                2 if !grow => example(source, i, true, vec![]),
                _ => example(source, i, false, word(20 * u128::from(i+1))),
            }
        }));
    }

    #[test]
    fn guarded_division_and_short_circuit() {
        campaign("guards", (0u64..4, any::<bool>()).prop_map(|(n, skip)| {
            let source = format!("bool ok={skip} || 12/callvalue()>5;halt ok;");
            if !skip && n == 0 {
                example(source, n, true, vec![])
            } else {
                example(source, n, false, vec![u8::from(skip || 12/n > 5)])
            }
        }));
    }

    #[test]
    fn recursion_and_imported_overloads() {
        campaign("imports", (0u64..9, 1u64..25, any::<bool>()).prop_map(|(n, bias, reverse)| {
            let numeric = format!("export fn plus(uint x)->uint{{return x+{bias};}}");
            let boolean = "export fn plus(bool x)->uint{return uint(x);}";
            let lib = if reverse { format!("{boolean}{numeric}") } else { format!("{numeric}{boolean}") };
            let mut case = example("import m from 'lib/sum.mul';halt m.sum(callvalue());",
                n, false, word((n*(n+1)/2+n*bias).into()));
            case["imports"] = json!({
                "lib/sum.mul":"import a from '../a.mul';export fn sum(uint n)->uint{
                if(n==0){return 0;}return a.plus(n)+sum(n-1);}",
                "a.mul":lib
            });
            case
        }));
    }

    #[test]
    fn runtime_abi_with_dynamic_fields() {
        campaign("abi", (any::<u32>(), prop::collection::vec(any::<u8>(), 0..67))
            .prop_map(|(n, memo)| {
                let source = format!("bytes memo={};halt (uint256,bytes,bytes).encode(
                callvalue(),memo,concat(memo,bytes(callvalue())));", literal(&memo));
                let mut second = memo.clone();
                second.extend(word(n.into()));
                let expected = encode(&[Token::Uint(n.into()), Token::Bytes(memo), Token::Bytes(second)]);
                example(source, n.into(), false, framed(&expected))
            }));
    }

    #[test]
    fn strict_abi_decoding_and_reencoding() {
        campaign("canonical", (prop::collection::vec(any::<u8>(), 0..66), 0u8..5)
            .prop_map(|(payload, kind)| {
                let mut encoded = encode(&[Token::Bytes(payload.clone())]);
                match kind {
                    1 => encoded.push(0),
                    2 => { encoded.pop(); }
                    3 => encoded[31] = 33,
                    4 => encoded[32] = 1,
                    _ => (),
                }
                let src = format!("bytes raw={};bytes data=(bytes).decode(raw);
                halt (bytes).encode(data);", literal(&encoded));
                example(src, 0, kind != 0, if kind == 0 { framed(&encoded) } else { vec![] })
            }));
    }

    #[test]
    fn dynamic_record_copy_and_hash() {
        campaign("records", (prop::collection::vec(any::<u8>(), 0..40), any::<u16>())
            .prop_map(|(data, n)| {
                let source = format!("struct R {{uint id;bytes data;}}
                R old=R(callvalue(),{});R copy=old;copy.data=concat(copy.data,bytes(copy.id));
                halt keccak(concat(old.data,copy.data));", literal(&data));
                let digest = Keccak256::digest([data.clone(), data, word(n.into())].concat());
                example(source, n.into(), false, framed(&digest))
            }));
    }

    #[test]
    fn byte_slice_boundaries() {
        campaign("slices", (prop::collection::vec(any::<u8>(), 0..41), 0u64..42, 0usize..20)
            .prop_map(|(data, start, size)| {
                let source = format!("bytes b={};halt slice(b,callvalue(),{size});", literal(&data));
                let range = start as usize..start as usize + size;
                match data.get(range) {
                    Some(part) => example(source, start, false, framed(part)),
                    None => example(source, start, true, vec![]),
                }
            }));
    }

    #[test]
    fn fixed_exit_and_trap_corpus() {
        for case in [
            example("", 0, false, vec![]),
            example("revert;", 0, true, vec![]),
            example("revert 'lost';", 9, true, framed(b"lost")),
            example("uint dead=11/callvalue();halt 8;", 0, true, vec![]),
            example("uint[] a=uint[]();halt true || a[0]==1;", 0, false, vec![1]),
            example("halt (callvalue()-1)>>255;", 0, false, word(1)),
            example("halt sint(callvalue())-sint(1);", 0, false, vec![255;32]),
            example("uint[0][] rows=(uint256[0][]).decode(concat(bytes(uint(32)),bytes(callvalue())));
            halt len(rows);", 3, false, word(3)),
        ] {
            check(&case);
        }
    }
}

mod effects {
    use super::*;
    use revm::primitives::hex;
    use runtime::{COUNTER, ECHO, FAIL, REJECT};

    fn call(to: [u8; 20], amount: u64, data: &[u8]) -> Json {
        json!([hex::encode(to), amount, hex::encode(data)])
    }

    fn transaction(steps: &[(u8, u8, Vec<u8>)], revert: bool) -> Json {
        let mut source = String::from("bytes result=0x;");
        let mut payload = Vec::new();
        let mut calls = Vec::new();
        let mut count = 0u128;
        for (i, (kind, amount, data)) in steps.iter().enumerate() {
            let to = [ECHO, FAIL, COUNTER, REJECT][*kind as usize];
            let success = to == ECHO || to == COUNTER;
            let reply = match to {
                COUNTER => {
                    count += 1;
                    word(count)
                }
                REJECT => word(1),
                _ => data.clone(),
            };
            source.push_str(&format!(
                "(bool ok{i},bytes r{i})=call({},{amount},{});
             result=concat(result,concat(bytes(ok{i}),r{i}));",
                literal(&to), literal(data)));
            calls.push(call(to, (*amount).into(), data));
            payload.push(u8::from(success));
            payload.extend(reply);
        }
        source.push_str(if revert { "revert result;" } else { "halt result;" });
        let mut case = example(source, 64, revert, framed(&payload));
        case["calls"] = json!(calls);
        case
    }

    #[test]
    fn mixed_calls_commit_or_roll_back_atomically() {
        let steps = [(2, 3, vec![]), (3, 5, vec![9]), (0, 2, vec![0, 255]),
            (1, 4, vec![7]), (2, 1, vec![1])];
        check(&transaction(&steps, false));
        check(&transaction(&steps, true));
    }

    #[test]
    fn generated_call_histories() {
        let step = (0u8..4, 0u8..8, prop::collection::vec(any::<u8>(), 0..35));
        campaign("calls", (prop::collection::vec(step, 1..=5), any::<bool>())
            .prop_map(|(steps, revert)| transaction(&steps, revert)));
    }

    #[test]
    fn response_consumers_and_order() {
        campaign("responses", (prop::collection::vec(any::<u8>(), 0..66), 0u8..5, any::<bool>())
            .prop_map(|(data, usage, success)| {
                let to = if success { ECHO } else { FAIL };
                let mut src = format!("(bool ok,bytes reply)=call({},3,{});", literal(&to), literal(&data));
                let (body, expected) = match usage {
                    0 => ("halt ok;", vec![u8::from(success)]),
                    1 => ("halt len(reply);", word(data.len() as u128)),
                    2 => ("halt reply;", framed(&data)),
                    3 => ("halt concat(reply,reply);", framed(&data.repeat(2))),
                    _ => ("halt balance(self());", word(if success { 4 } else { 7 })),
                };
                src.push_str(&format!("call({},0,'later');{body}", literal(&COUNTER)));
                let mut case = example(src, 7, false, expected);
                case["calls"] = json!([call(to, 3, &data), call(COUNTER, 0, b"later")]);
                case
            }));
    }

    #[test]
    fn partial_execution_before_trap_rolls_back_effects() {
        campaign("rollback", (1u64..5, 0u64..6).prop_map(|(n, stop)| {
            let src = format!("uint i=0;while{{if(i==callvalue()){{break;}}
            call({},1,bytes(i));if(i=={stop}){{uint bad=1/(i-{stop});halt bad;}}i=i+1;}}halt i;",
                literal(&COUNTER));
            let trap = stop < n;
            let mut case = example(src, n, trap, if trap { vec![] } else { word(n.into()) });
            case["calls"] = Json::Array((0..n.min(stop + 1))
                .map(|i| call(COUNTER, 1, &word(i.into()))).collect());
            case
        }));
    }

    #[test]
    fn dead_bindings_keep_effectful_arguments_in_order() {
        let source = format!("fn tick()->uint{{(bool ok,bytes data)=call({},0,0x);
        if(!ok){{revert;}}return uint(data);}}
        bytes p='abc';call({},len(p)+tick(),p);
        (bool ok,bytes reply)=call({},tick(),bytes(tick()));halt uint(reply);",
            literal(&COUNTER), literal(&ECHO), literal(&ECHO));
        let mut case = example(source, 10, false, word(3));
        case["calls"] = json!([call(COUNTER,0,&[]),call(ECHO,4,b"abc"),call(COUNTER,0,&[]),
            call(COUNTER,0,&[]),call(ECHO,2,&word(3))]);
        check(&case);
    }

    #[test]
    fn skipped_calls_leave_no_trace() {
        let source = format!("fn paid()->bool{{(bool ok,bytes b)=call({},1,0x);return ok;}}
        halt callvalue()==0 || paid();", literal(&COUNTER));
        check(&example(&source, 0, false, vec![1]));
        let mut paid = example(source, 1, false, vec![1]);
        paid["calls"] = json!([call(COUNTER,1,&[])]);
        check(&paid);
    }
}

mod fuzz {
    use super::*;
    use revm::primitives::hex;

    fn cli(data: impl AsRef<[u8]>, expect: &str) -> Json {
        json!({"cli":hex::encode(data.as_ref()), "files":{}, "expect":expect})
    }

    fn valid(source: impl AsRef<[u8]>, n: u64) -> Json {
        let mut case = cli(source, "accept");
        case["answer"] = json!(n);
        case
    }

    #[test]
    fn byte_streams_terminate_with_output_or_diagnostic() {
        campaign("bytes", prop::collection::vec(any::<u8>(), 0..512)
            .prop_map(|bytes| cli(bytes, "either")));
    }

    #[test]
    fn invalid_utf8_never_publishes_partial_output() {
        campaign("utf8", (0usize..256, 0x80u8..=0xbf).prop_map(|(n, byte)| {
            let mut input = format!("// {}\nhalt 9;", "π".repeat(n)).into_bytes();
            input.push(byte);
            cli(input, "reject")
        }));
    }

    #[test]
    fn token_mutations_have_a_bounded_outcome() {
        let token = prop::sample::select(vec!["uint", "x", "=", "0x", "00", "halt", "callvalue",
            "(", ")", "{", "}", "[", "]", ";", ",", "/*", "*/", "'", "λ", "\n", "-", "**", "!"]);
        campaign("tokens", prop::collection::vec(token, 0..80)
            .prop_map(|tokens| cli(tokens.join(" "), "either")));
    }

    #[test]
    fn truncation_inside_required_expression_is_rejected() {
        campaign("truncation", (1usize..30, 0usize..30).prop_map(|(n, close)| {
            let src = format!("halt {}callvalue(){};", "(".repeat(n), ")".repeat(close % n));
            cli(src, "reject")
        }));
    }

    #[test]
    fn semantic_mismatches_cannot_publish_output() {
        campaign("types", (any::<u16>(), 0u8..5).prop_map(|(n, kind)| {
            let body = match kind {
                0 => "bool b=x;halt b;",
                1 => "halt unknown(x);",
                2 => "uint[2] data=[x];halt data;",
                3 => "halt x+true;",
                _ => "bool b=(uint256).decode(bytes(x));halt b;",
            };
            cli(format!("uint x={n};{body}"), "reject")
        }));
    }

    #[test]
    fn mixed_depth_programs_compute_or_report_limits() {
        campaign("depth", (1usize..513, 0u8..4).prop_map(|(n, kind)| {
            let (source, answer) = match kind {
                0 => (format!("halt callvalue(){};", "+1".repeat(n)), n as u64 + 7),
                1 => (format!("halt {}callvalue(){};", "(".repeat(n), ")".repeat(n)), 7),
                2 => (format!("fn unused(uint{} a){{halt len(a);}}halt 7;", "[]".repeat(n)), 7),
                _ => (format!("struct N {{N[] children;uint x;}}
                fn unused(N a)->uint{{return a{}.x;}}halt 7;", ".children[0]".repeat(n)), 7),
            };
            let mut case = valid(source, answer);
            if n > 16 { case["expect"] = json!("limit"); }
            case
        }));
    }

    #[test]
    fn overload_depth_preserves_unique_match() {
        campaign("overloads", (1usize..18, any::<bool>()).prop_map(|(n, reverse)| {
            let a = "fn step(uint x,bool y)->uint{return x+1;}";
            let b = "fn step(uint x,bytes y)->uint{return x+2;}";
            let declarations = if reverse { format!("{b}{a}") } else { format!("{a}{b}") };
            let source = format!("{declarations}halt {}callvalue(){};",
                "step(".repeat(n), ",true)".repeat(n));
            valid(source, 7+n as u64)
        }));
    }

    #[test]
    fn import_graphs_distinguish_chains_cycles_and_missing_files() {
        campaign("graphs", (1usize..12, 0u8..3).prop_map(|(n, kind)| {
            let mut case = valid("import first from 'm0.mul';halt first.run();", n as u64);
            if kind != 0 { case["expect"] = json!("reject"); }
            for i in 0..n {
                let next = if i+1 == n && kind == 1 { 0 } else { i+1 };
                let source = if i+1 == n && kind == 0 {
                    "export fn run()->uint{return 1;}".to_owned()
                } else {
                    format!("import dep from './m{next}.mul';export fn run()->uint{{return dep.run()+1;}}")
                };
                case["files"][format!("m{i}.mul")] = json!(source);
            }
            case
        }));
    }

    #[test]
    fn truncated_json_imports_are_diagnostics() {
        let api = r#"[{"name":"read","type":"function","stateMutability":"view","inputs":[],"outputs":[]}]"#;
        campaign("abi-json", (0..api.len()).prop_map(move |end| {
            let mut case = cli("import api from 'api.json';halt 7;", "reject");
            case["files"]["api.json"] = json!(&api[..end]);
            case
        }));
    }

    #[test]
    fn normalized_import_graphs_preserve_budget_and_identity() {
        campaign("identity", (1usize..8, any::<u16>()).prop_map(|(n, value)| {
            let source = format!("import a from 'lib.mul';import b from '{}lib.mul';
            a.Box item=b.Box({value});halt item.value;", "./".repeat(n));
            let mut case = valid(source, value.into());
            case["files"]["lib.mul"] = json!("export struct Box {uint value;}");
            case
        }));
    }

    #[test]
    fn fixed_diagnostic_corpus() {
        for source in ["/*", "halt 0x1;", "halt 'unterminated;", "uint x=;", "break;",
            "struct A {A a;}", "halt missing;", "import dep from 'missing.mul';"] {
            check(&cli(source, "reject"));
        }
        check(&valid("\u{feff}// λ\nhalt callvalue();", 7));
    }
}

mod grammar_fuzzing {
    use super::{Json, campaign, check, example, framed, json, literal, runtime, word};
    use ethabi::Uint;
    use proptest::prelude::*;
    use runtime::{COUNTER, ECHO, FAIL, REJECT};

    mod grammar {
        use super::*;
        use proptest::collection::vec;

        #[derive(Clone, Copy, Debug)]
        pub enum Op {
            Add, Sub, Mul, Div, Rem, And, Or, Xor, Shl, Shr, Sar, SignedDiv, SignedRem,
        }

        #[derive(Clone, Debug)]
        pub enum Num {
            X,
            Y,
            Value,
            Literal(Uint),
            Complement(Box<Num>),
            Binary(Op, Box<Num>, Box<Num>),
        }

        #[derive(Clone, Debug)]
        pub enum Test {
            Equal(Num, Num),
            Less(Num, Num),
            SignedLess(Num, Num),
            Tick(Num),
            Not(Box<Test>),
            And(Box<Test>, Box<Test>),
            Or(Box<Test>, Box<Test>),
        }

        #[derive(Clone, Debug)]
        pub enum Statement {
            SetX(Num),
            SetY(Num),
            Apply(Num, Num),
            Push(Num),
            Pop,
            Store(Num, Num),
            Load(Num),
            Snapshot,
            Restore,
            Append(Num),
            RoundTrip,
            Send([u8; 20], Num),
            Branch(Test, Vec<Statement>, Vec<Statement>),
            Repeat(u8, Test, Vec<Statement>),
            Abort(Num),
        }

        #[derive(Clone, Debug)]
        pub struct Program {
            pub value: u64,
            pub memo: Vec<u8>,
            pub function: (Test, Num, Num),
            pub body: Vec<Statement>,
            pub result: Num,
            pub imported: bool,
        }

        pub fn number(depth: u32, trapping: bool) -> BoxedStrategy<Num> {
            use Num::*;
            use Op::*;
            let mut ops = vec![Add, Sub, Mul, And, Or, Xor, Shl, Shr, Sar];
            if trapping {
                ops.extend([Div, Rem, SignedDiv, SignedRem]);
            }
            let boundary = vec![Uint::zero(), Uint::one(), Uint::from(255), Uint::from(256),
                Uint::from(257), Uint::one() << 255usize, Uint::MAX, Uint::MAX >> 1usize];
            prop_oneof![
                3 => Just(X),
                3 => Just(Y),
                2 => Just(Value),
                2 => prop::sample::select(boundary).prop_map(Literal),
                1 => any::<[u8; 32]>().prop_map(|bytes| Literal(Uint::from_big_endian(&bytes))),
                2 => (0u64..16).prop_map(|n| Literal(n.into())),
            ].prop_recursive(depth, 18, 2, move |child| {
                prop_oneof![
                    1 => child.clone().prop_map(|n| Complement(Box::new(n))),
                    6 => (prop::sample::select(ops.clone()), child.clone(), child)
                        .prop_map(|(op, a, b)| Binary(op, Box::new(a), Box::new(b))),
                ]
            }).boxed()
        }

        fn predicate(n: BoxedStrategy<Num>, effects: bool) -> BoxedStrategy<Test> {
            let pair = (n.clone(), n.clone());
            let pure = prop_oneof![
                pair.clone().prop_map(|(a,b)| Test::Less(a,b)),
                pair.clone().prop_map(|(a,b)| Test::Equal(a,b)),
                pair.prop_map(|(a,b)| Test::SignedLess(a,b)),
            ];
            let leaf = if effects {
                prop_oneof![2 => pure.boxed(), 1 => n.prop_map(Test::Tick)].boxed()
            } else {
                pure.boxed()
            };
            leaf.prop_recursive(2, 6, 2, |child| prop_oneof![
                child.clone().prop_map(|a| Test::Not(Box::new(a))),
                (child.clone(), child.clone()).prop_map(|(a,b)| Test::And(Box::new(a), Box::new(b))),
                (child.clone(), child).prop_map(|(a,b)| Test::Or(Box::new(a), Box::new(b))),
            ]).boxed()
        }

        fn statements(trapping: bool) -> BoxedStrategy<Statement> {
            use Statement::*;
            let n = number(2, trapping);
            let condition = predicate(number(1, trapping), true);
            let leaf = prop_oneof![
                2 => n.clone().prop_map(SetX),
                2 => n.clone().prop_map(SetY),
                3 => (n.clone(), n.clone()).prop_map(|(a,b)| Apply(a,b)),
                2 => n.clone().prop_map(Push),
                1 => Just(Pop),
                2 => (n.clone(), n.clone()).prop_map(|(index,value)| Store(index,value)),
                1 => n.clone().prop_map(Load),
                1 => Just(Snapshot),
                1 => Just(Restore),
                2 => n.clone().prop_map(Append),
                2 => Just(RoundTrip),
                3 => (prop::sample::select(vec![COUNTER, REJECT, ECHO, FAIL]), n.clone())
                    .prop_map(|(target, arg)| Send(target, arg)),
            ];
            let base = if trapping {
                prop_oneof![9 => leaf.boxed(), 1 => n.prop_map(Abort)].boxed()
            } else {
                leaf.boxed()
            };
            base.prop_recursive(2, 8, 2, move |stmt| {
                prop_oneof![
                    (condition.clone(), vec(stmt.clone(), 1..=2), vec(stmt.clone(), 0..=2))
                        .prop_map(|(p,t,f)| Branch(p,t,f)),
                    (1u8..=3, condition.clone(), vec(stmt, 1..=2))
                        .prop_map(|(count,skip,body)| Repeat(count,skip,body)),
                ]
            }).boxed()
        }

        fn expanded_work(body: &[Statement]) -> usize {
            use Statement::*;
            body.iter().map(|statement| match statement {
                Branch(_, yes, no) => 1 + expanded_work(yes).max(expanded_work(no)),
                Repeat(count, _, steps) => usize::from(*count) * (1 + expanded_work(steps)),
                RoundTrip => 4,
                _ => 1,
            }).sum()
        }

        pub fn programs(trapping: bool) -> impl Strategy<Value = Program> {
            let n = number(2, trapping);
            let function = (predicate(number(1, trapping), false), n.clone(), n.clone());
            let memo = prop::sample::select(vec![0usize, 1, 20, 31, 32, 33, 64, 65])
                .prop_flat_map(|size| vec(any::<u8>(), size));
            let body = vec(statements(trapping), 1..=5)
                .prop_filter("bounded loop and ABI work", |body| expanded_work(body) <= 16);
            (prop_oneof![0u64..8, any::<u64>()], memo, function, body,
                n, any::<bool>()).prop_map(|(value, memo, function, body, result, imported)| {
                    Program { value, memo, function, body, result, imported }
                })
        }
    }

    mod layouts {
        use super::*;
        use ethabi::{Token, encode};
        use revm::primitives::hex;

        #[derive(Clone, Debug)]
        enum Shape {
            Word,
            Flag,
            Blob(usize),
            List(Box<Shape>, usize),
            Pair(Box<Shape>, Box<Shape>),
        }

        fn shapes() -> impl Strategy<Value = Shape> {
            prop_oneof![
                Just(Shape::Word),
                Just(Shape::Flag),
                prop::sample::select(vec![0usize,1,19,20,31,32,33,63,64,65]).prop_map(Shape::Blob),
            ].prop_recursive(3, 10, 2, |child| prop_oneof![
                (child.clone(), 0usize..=3).prop_map(|(item,n)| Shape::List(Box::new(item),n)),
                (child.clone(), child).prop_map(|(a,b)| Shape::Pair(Box::new(a),Box::new(b))),
            ])
        }

        impl Shape {
            fn declare(&self, definitions: &mut Vec<String>) -> String {
                match self {
                    Self::Word => "uint256".into(),
                    Self::Flag => "bool".into(),
                    Self::Blob(_) => "bytes".into(),
                    Self::List(item,_) => format!("{}[]", item.declare(definitions)),
                    Self::Pair(a,b) => {
                        let left = a.declare(definitions).replace("uint256", "uint");
                        let right = b.declare(definitions).replace("uint256", "uint");
                        let name = format!("Pair{}", definitions.len());
                        definitions.push(format!("struct {name} {{ {left} first; {right} second; }}"));
                        name
                    }
                }
            }

            fn dynamic(&self) -> bool {
                match self {
                    Self::Word | Self::Flag => false,
                    Self::Blob(_) | Self::List(..) => true,
                    Self::Pair(a,b) => a.dynamic() || b.dynamic(),
                }
            }

            fn sample(&self, seed: u64) -> (Token, Vec<u8>) {
                match self {
                    Self::Word => (Token::Uint(seed.into()), word(seed.into())),
                    Self::Flag => (Token::Bool(seed & 1 != 0), vec![(seed & 1) as u8]),
                    Self::Blob(size) => {
                        let data: Vec<_> = (0..*size).map(|i| (seed as u8).wrapping_add(i as u8)).collect();
                        let native = framed(&data);
                        (Token::Bytes(data), native)
                    }
                    Self::List(item, count) => {
                        let mut tokens = Vec::new();
                        let mut native = (*count as u32).to_le_bytes().to_vec();
                        for i in 0..*count {
                            let (token, payload) = item.sample(seed.wrapping_mul(17).wrapping_add(i as u64));
                            tokens.push(token);
                            native.extend(payload);
                        }
                        (Token::Array(tokens), native)
                    }
                    Self::Pair(a,b) => {
                        let (left, mut payload) = a.sample(seed);
                        let (right, tail) = b.sample(seed.wrapping_add(1));
                        payload.extend(tail);
                        let native = if self.dynamic() { framed(&payload) } else { payload };
                        (Token::Tuple(vec![left,right]), native)
                    }
                }
            }
        }

        #[derive(Debug, Clone, Copy)]
        enum Mode {
            Native,
            Encode,
            Truncated,
            Trailing,
        }

        fn layout(shape: Shape, seed: u64, mode: Mode) -> Json {
            let mut definitions = Vec::new();
            let signature = shape.declare(&mut definitions);
            let ty = signature.replace("uint256", "uint");
            let (token, native) = shape.sample(seed);
            let mut raw = encode(&[token]);
            let (exit, expected, revert) = match mode {
                Mode::Native => ("halt decoded;".to_owned(), native, false),
                Mode::Encode => (format!("halt ({signature}).encode(decoded);"), framed(&raw), false),
                Mode::Truncated => {
                    raw.pop();
                    ("halt decoded;".to_owned(), vec![], true)
                }
                Mode::Trailing => {
                    raw.extend([0; 32]);
                    ("halt decoded;".to_owned(), vec![], true)
                }
            };
            let source = format!("{}
        (bool ok,bytes input) = call({},0,{});
        if (!ok) {{ revert; }}
        {ty} decoded = ({signature}).decode(input);
        {exit}", definitions.join("\n"), literal(&ECHO), literal(&raw));
            let mut input = example(source, 0, revert, expected);
            input["calls"] = json!([[hex::encode(ECHO), 0, hex::encode(raw)]]);
            input
        }

        #[test]
        fn generated_abi_layouts_decode_to_native_values() {
            campaign("grammar-layout-native", (shapes(), any::<u64>()).prop_map(|(s,n)| layout(s,n,Mode::Native)));
        }

        #[test]
        fn generated_abi_layouts_reencode_canonically() {
            campaign("grammar-layout-encode", (shapes(), any::<u64>()).prop_map(|(s,n)| layout(s,n,Mode::Encode)));
        }

        #[test]
        fn generated_abi_layouts_reject_noncanonical_lengths() {
            campaign("grammar-layout-invalid", (shapes(), any::<u64>(), any::<bool>())
                .prop_map(|(s,n,short)| layout(s,n,if short { Mode::Truncated } else { Mode::Trailing })));
        }

        #[test]
        fn nested_dynamic_records_include_empty_children_and_unaligned_tails() {
            use Shape::*;
            let shape = List(Box::new(Pair(
                Box::new(List(Box::new(Word), 0)),
                Box::new(Pair(Box::new(Flag), Box::new(Blob(33)))),
            )), 3);
            for mode in [Mode::Native, Mode::Encode, Mode::Truncated, Mode::Trailing] {
                check(&layout(shape.clone(), u64::MAX, mode));
            }
        }
    }

    mod model {
        use super::*;
        use ethabi::{Token, encode};
        use num_bigint::BigInt;
        use revm::primitives::hex;

        type Eval<T> = Result<T, Vec<u8>>;

        fn bytes(n: Uint) -> [u8; 32] {
            let mut out = [0; 32];
            n.to_big_endian(&mut out);
            out
        }

        fn signed(n: Uint) -> BigInt {
            BigInt::from_signed_bytes_be(&bytes(n))
        }

        fn wrap(n: BigInt) -> Uint {
            let mask = (BigInt::from(1) << 256usize) - BigInt::from(1);
            Uint::from_big_endian(&(n & mask).to_bytes_be().1)
        }

        #[derive(Clone, Copy)]
        struct Frame {
            x: Uint,
            y: Uint,
            value: Uint,
        }

        impl Frame {
            fn eval(self, expr: &Num) -> Eval<Uint> {
                use Op::*;
                Ok(match expr {
                    Num::X => self.x,
                    Num::Y => self.y,
                    Num::Value => self.value,
                    Num::Literal(n) => *n,
                    Num::Complement(n) => !self.eval(n)?,
                    Num::Binary(op, left, right) => {
                        let a = self.eval(left)?;
                        let b = self.eval(right)?;
                        let shift = (b.low_u32() & 255) as usize;
                        match op {
                            Div | Rem | SignedDiv | SignedRem if b.is_zero() => return Err(vec![]),
                            Add => a.overflowing_add(b).0,
                            Sub => a.overflowing_sub(b).0,
                            Mul => a.overflowing_mul(b).0,
                            Div => a / b,
                            Rem => a % b,
                            And => a & b,
                            Or => a | b,
                            Xor => a ^ b,
                            Shl => a << shift,
                            Shr => a >> shift,
                            Sar => wrap(signed(a) >> shift),
                            SignedDiv => wrap(signed(a) / signed(b)),
                            SignedRem => wrap(signed(a) % signed(b)),
                        }
                    }
                })
            }
        }

        #[derive(Clone)]
        struct Record {
            items: Vec<Uint>,
            memo: Vec<u8>,
        }

        impl Record {
            fn index(&self, key: Uint) -> Eval<usize> {
                if self.items.is_empty() {
                    Err(vec![])
                } else {
                    Ok((key % Uint::from(self.items.len())).as_usize())
                }
            }

            fn array(&self) -> Token {
                Token::Array(self.items.iter().copied().map(Token::Uint).collect())
            }
        }

        struct Machine<'a> {
            function: &'a (Test, Num, Num),
            frame: Frame,
            current: Record,
            saved: Record,
            calls: Vec<Json>,
            counter: u64,
        }

        impl Machine<'_> {
            fn send(&mut self, target: [u8; 20], input: Uint) -> (bool, Uint) {
                self.calls.push(json!([hex::encode(target), 0, hex::encode(bytes(input))]));
                match target {
                    COUNTER => {
                        self.counter += 1;
                        (true, Uint::from(self.counter))
                    }
                    REJECT => (false, Uint::one()),
                    ECHO => (true, input),
                    FAIL => (false, input),
                    _ => unreachable!(),
                }
            }

            fn test(&mut self, frame: Frame, cond: &Test) -> Eval<bool> {
                Ok(match cond {
                    Test::Equal(a,b) => frame.eval(a)? == frame.eval(b)?,
                    Test::Less(a,b) => frame.eval(a)? < frame.eval(b)?,
                    Test::SignedLess(a,b) => signed(frame.eval(a)?) < signed(frame.eval(b)?),
                    Test::Tick(arg) => {
                        let n = frame.eval(arg)?;
                        self.send(COUNTER, n).1 <= n
                    }
                    Test::Not(p) => !self.test(frame, p)?,
                    Test::And(a,b) => self.test(frame, a)? && self.test(frame, b)?,
                    Test::Or(a,b) => self.test(frame, a)? || self.test(frame, b)?,
                })
            }

            fn execute(&mut self, body: &[Statement]) -> Eval<()> {
                use Statement::*;
                for stmt in body {
                    let frame = self.frame;
                    match stmt {
                        SetX(n) => self.frame.x = frame.eval(n)?,
                        SetY(n) => self.frame.y = frame.eval(n)?,
                        Apply(a,b) => {
                            let args = Frame { x: frame.eval(a)?, y: frame.eval(b)?, value: frame.value };
                            let (guard, yes, no) = self.function;
                            let selected = if self.test(args, guard)? { yes } else { no };
                            self.frame.x = args.eval(selected)?;
                        }
                        Push(n) => self.current.items.push(frame.eval(n)?),
                        Pop => { self.current.items.pop().ok_or_else(Vec::new)?; }
                        Store(i,n) => {
                            let index = self.current.index(frame.eval(i)?)?;
                            self.current.items[index] = frame.eval(n)?;
                        }
                        Load(i) => {
                            let index = self.current.index(frame.eval(i)?)?;
                            self.frame.y = self.current.items[index];
                        }
                        Snapshot => self.saved = self.current.clone(),
                        Restore => self.current = self.saved.clone(),
                        Append(n) => self.current.memo.extend(bytes(frame.eval(n)?)),
                        RoundTrip => (),
                        Send(target,n) => {
                            let (ok, reply) = self.send(*target, frame.eval(n)?);
                            self.frame.x = reply;
                            self.frame.y = frame.y.overflowing_add(Uint::from(u8::from(ok))).0;
                        }
                        Branch(cond,yes,no) => {
                            let chosen = if self.test(frame, cond)? { yes } else { no };
                            self.execute(chosen)?;
                        }
                        Repeat(count,skip,steps) => {
                            for _ in 0..*count {
                                if !self.test(self.frame, skip)? {
                                    self.execute(steps)?;
                                }
                            }
                        }
                        Abort(n) => return Err(bytes(frame.eval(n)?).to_vec()),
                    }
                }
                Ok(())
            }

            fn result(&self, result: &Num) -> Eval<Vec<u8>> {
                Ok(framed(&encode(&[
                    Token::Uint(self.frame.eval(result)?),
                    Token::Uint(self.frame.x),
                    Token::Uint(self.frame.y),
                    self.current.array(),
                    Token::Bytes(self.current.memo.clone()),
                    self.saved.array(),
                    Token::Bytes(self.saved.memo.clone()),
                ])))
            }
        }

        pub fn case(program: &Program) -> Json {
            let x = Uint::from(program.value);
            let y = x + Uint::one();
            let record = Record { items: vec![x,y,Uint::zero()], memo: program.memo.clone() };
            let mut machine = Machine {
                function: &program.function,
                frame: Frame { x, y, value: x },
                saved: record.clone(),
                current: record,
                calls: Vec::new(),
                counter: 0,
            };
            let result = machine.execute(&program.body).and_then(|_| machine.result(&program.result));
            let (source, imports) = render::render(program);
            let mut case = example(source, program.value, result.is_err(), result.unwrap_or_else(|err| err));
            case["imports"] = imports;
            case["calls"] = Json::Array(machine.calls);
            case
        }
    }

    mod render {
        use super::*;
        use std::fmt::{self, Display, Write};

        impl Display for Num {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                use Op::*;
                match self {
                    Num::X => f.write_str("x"),
                    Num::Y => f.write_str("y"),
                    Num::Value => f.write_str("callvalue()"),
                    Num::Literal(n) => write!(f, "{n}"),
                    Num::Complement(n) => write!(f, "(~{n})"),
                    Num::Binary(op, a, b) => {
                        let symbol = match op {
                            Add => "+", Sub => "-", Mul => "*", Div | SignedDiv => "/",
                            Rem | SignedRem => "%", And => "&", Or => "|", Xor => "^",
                            Shl => "<<", Shr | Sar => ">>",
                        };
                        if matches!(op, SignedDiv | SignedRem | Sar) {
                            write!(f, "uint(sint({a}) {symbol} sint({b}))")
                        } else {
                            write!(f, "({a} {symbol} {b})")
                        }
                    }
                }
            }
        }

        impl Display for Test {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                match self {
                    Test::Equal(a,b) => write!(f, "({a} == {b})"),
                    Test::Less(a,b) => write!(f, "({a} < {b})"),
                    Test::SignedLess(a,b) => write!(f, "(sint({a}) < sint({b}))"),
                    Test::Tick(n) => write!(f, "tick({n})"),
                    Test::Not(p) => write!(f, "(!{p})"),
                    Test::And(a,b) => write!(f, "({a} && {b})"),
                    Test::Or(a,b) => write!(f, "({a} || {b})"),
                }
            }
        }

        struct Renderer {
            source: String,
            serial: usize,
            namespace: &'static str,
        }

        impl Renderer {
            fn block(&mut self, body: &[Statement]) {
                use Statement::*;
                for stmt in body {
                    self.serial += 1;
                    let id = self.serial;
                    let line = match stmt {
                        SetX(n) => format!("x = {n};"),
                        SetY(n) => format!("y = {n};"),
                        Apply(a,b) => format!("x = {}mix({a}, {b});", self.namespace),
                        Push(n) => format!("push(current.items, {n});"),
                        Pop => "pop(current.items);".into(),
                        Store(i,n) => format!("current.items[{i} % len(current.items)] = {n};"),
                        Load(i) => format!("y = current.items[{i} % len(current.items)];"),
                        Snapshot => "saved = current;".into(),
                        Restore => "current = saved;".into(),
                        Append(n) => format!("current.memo = concat(current.memo, bytes({n}));"),
                        RoundTrip => format!(
                            "bytes packet{id} = (uint256[],bytes,uint256).encode(current.items,current.memo,x);
                     (uint[] items{id},bytes memo{id},uint key{id}) =
                         (uint256[],bytes,uint256).decode(packet{id});
                     current = Record(items{id},memo{id});
                     x = key{id};"),
                        Send(target,n) => format!(
                            "(bool ok{id},bytes reply{id}) = call({},0,bytes({n}));
                     x = uint(reply{id}); y = y + uint(ok{id});", literal(target)),
                        Branch(test,yes,no) => {
                            writeln!(self.source, "if ({test}) {{").unwrap();
                            self.block(yes);
                            if !no.is_empty() {
                                self.source.push_str("} else {\n");
                                self.block(no);
                            }
                            "}".into()
                        }
                        Repeat(count,skip,steps) => {
                            writeln!(self.source, "uint i{id} = 0; while {{
                        if (i{id} == {count}) {{ break; }}
                        i{id} = i{id} + 1;
                        if ({skip}) {{ continue; }}").unwrap();
                            self.block(steps);
                            "}".into()
                        }
                        Abort(n) => format!("revert {n};"),
                    };
                    writeln!(self.source, "{line}").unwrap();
                }
            }
        }

        pub fn render(program: &Program) -> (String, Json) {
            let (test, yes, no) = &program.function;
            let function = format!("fn mix(uint x,uint y)->uint {{
        if ({test}) {{ return {yes}; }} return {no};
    }}");
            let (prefix, namespace, imports) = if program.imported {
                ("import lib from 'lib/math.mul';".to_string(), "lib.",
                    json!({"lib/math.mul":format!("export {function}")}))
            } else {
                (function, "", json!({}))
            };
            let source = format!("{prefix}
        struct Record {{ uint[] items; bytes memo; }}
        fn tick(uint cutoff)->bool {{
            (bool success,bytes data) = call({},0,bytes(cutoff));
            if (!success) {{ revert; }}
            return uint(data) <= cutoff;
        }}
        uint x = callvalue();
        uint y = x + 1;
        Record current = Record([x,y,0],{});
        Record saved = current;\n", literal(&COUNTER), literal(&program.memo));
            let mut renderer = Renderer { source, serial: 0, namespace };
            renderer.block(&program.body);
            writeln!(renderer.source,
                "halt (uint256,uint256,uint256,uint256[],bytes,uint256[],bytes).encode(
            {},x,y,current.items,current.memo,saved.items,saved.memo);", program.result).unwrap();
            (renderer.source, imports)
        }
    }


    use grammar::{Num, Op, Program, Statement, Test, number, programs};
    use model::case;

    fn small(n: u64) -> Num {
        Num::Literal(n.into())
    }

    fn binary(op: Op, a: Num, b: Num) -> Num {
        Num::Binary(op, Box::new(a), Box::new(b))
    }

    fn seed(body: Vec<Statement>) -> Program {
        Program {
            value: 7,
            memo: vec![0, 255],
            function: (
                Test::Less(Num::X, Num::Y),
                binary(Op::Sub, Num::Y, Num::X),
                binary(Op::Add, Num::X, Num::Y),
            ),
            body,
            result: Num::X,
            imported: false,
        }
    }

    #[test]
    fn generated_control_flow_and_mutations() {
        campaign("grammar-mixed", programs(false).prop_map(|p| case(&p)));
    }

    #[test]
    fn generated_traps_retain_only_the_executed_call_prefix() {
        campaign("grammar-traps", (programs(true), number(2, false), 0..5u8).prop_map(|(mut p, n, kind)| {
            use Statement::*;
            p.body.insert(0, Send(COUNTER, Num::Value));
            let zero = binary(Op::Sub, Num::Value, Num::Value);
            p.body.push(match kind {
                0 => Abort(n),
                1 => SetX(binary(Op::Div, n, zero)),
                2 => SetY(binary(Op::SignedRem, n, zero)),
                3 => SetX(binary(Op::Rem, n, zero)),
                _ => SetY(binary(Op::SignedDiv, n, zero)),
            });
            p.body.push(Send(ECHO, Num::X));
            case(&p)
        }));
    }

    #[test]
    fn generated_deep_expression_trees_mix_signed_and_unsigned_operations() {
        campaign("grammar-expressions", (number(5, true), number(4, false), any::<u64>())
            .prop_map(|(expr, input, value)| {
                let mut p = seed(vec![Statement::SetY(input)]);
                p.value = value;
                p.result = expr;
                case(&p)
            }));
    }

    #[test]
    fn generated_function_calls_inside_loops_preserve_snapshots_across_abi_boundaries() {
        use Statement::*;
        campaign("grammar-functions", (programs(false), 1u8..=4, number(2, false))
            .prop_map(|(mut p, count, arg)| {
                let skip = Test::Equal(Num::Y, small(0));
                let steps = vec![Apply(arg, Num::Y), Push(Num::X), Append(Num::X),
                    Store(Num::X, Num::Y), RoundTrip, Load(Num::X)];
                p.body.insert(0, Repeat(count, skip, steps));
                case(&p)
            }));
    }

    #[test]
    fn generated_lazy_conditions_control_external_calls_and_failures() {
        use Statement::*;
        campaign("grammar-lazy", (programs(false), number(2, false), any::<bool>())
            .prop_map(|(mut p, n, conjunction)| {
                let a = Box::new(Test::Tick(n));
                let b = Box::new(Test::Tick(Num::X));
                let cond = if conjunction { Test::And(a,b) } else { Test::Or(a,b) };
                p.body = vec![Branch(cond, vec![Send(REJECT, Num::X), Send(ECHO, Num::Y)],
                    vec![Send(FAIL, Num::Y), Send(COUNTER, Num::X)]),
                    Repeat(2, Test::Tick(Num::Value), p.body)];
                case(&p)
            }));
    }

    #[test]
    fn independent_oracle_matches_hand_calculated_state_and_call_order() {
        use ethabi::{Token, encode};
        use revm::primitives::hex;
        use Statement::*;
        let yes = Test::Equal(Num::X, Num::Value);
        let skipped = Test::Or(Box::new(yes), Box::new(Test::Tick(small(99))));
        let mut p = seed(vec![
            Branch(skipped, vec![Apply(Num::X, Num::Y)], vec![Abort(small(0))]),
            Store(small(2), Num::X), Snapshot, Append(Num::X), Push(Num::Y),
            Send(COUNTER, Num::X), RoundTrip, Apply(Num::Y, Num::X),
        ]);
        let array = |items: &[u64]| Token::Array(items.iter().map(|&x| Token::Uint(x.into())).collect());
        let expected = framed(&encode(&[
            Token::Uint(10u64.into()), Token::Uint(10u64.into()), Token::Uint(9u64.into()),
            array(&[7,8,1,8]), Token::Bytes([vec![0,255], word(1)].concat()),
            array(&[7,8,1]), Token::Bytes(vec![0,255]),
        ]));
        for imported in [false, true] {
            p.imported = imported;
            let input = case(&p);
            assert_eq!(input["payload"], hex::encode(&expected));
            assert_eq!(input["revert"], false);
            assert_eq!(input["calls"], json!([[hex::encode(COUNTER), 0, hex::encode(word(1))]]));
            check(&input);
        }
    }

    #[test]
    fn signed_edges_and_shift_counts_have_explicit_answers() {
        use revm::primitives::hex;
        let min = Uint::one() << 255usize;
        let neg = Num::Literal(Uint::MAX);
        for (op, lhs, rhs, expected) in [
            (Op::SignedDiv, Num::Literal(min), neg.clone(), min),
            (Op::SignedRem, Num::Literal(min), neg.clone(), Uint::zero()),
            (Op::Sar, Num::Literal(min), small(255), Uint::MAX),
            (Op::Shr, Num::Literal(min), small(256), min),
            (Op::Shl, Num::Value, small(257), Uint::from(14)),
            (Op::Add, neg, small(1), Uint::zero()),
        ] {
            let mut p = seed(vec![Statement::SetX(lhs)]);
            p.result = binary(op, Num::X, rhs);
            let input = case(&p);
            let payload = hex::decode(input["payload"].as_str().unwrap()).unwrap();
            assert_eq!(Uint::from_big_endian(&payload[4..36]), expected);
            check(&input);
        }
    }

    #[test]
    fn untaken_traps_and_rolled_back_effects() {
        use Statement::*;
        let bad = binary(Op::Div, small(1), binary(Op::Sub, Num::Value, Num::Value));
        for guard in [false, true] {
            let cond = Test::And(Box::new(Test::Equal(Num::Value, small(if guard { 7 } else { 0 }))),
                Box::new(Test::Tick(bad.clone())));
            let p = seed(vec![Send(COUNTER, Num::Y), Branch(cond, vec![Abort(Num::X)], vec![]),
                Send(ECHO, Num::Y)]);
            let input = case(&p);
            assert_eq!(input["revert"], guard);
            assert_eq!(input["calls"].as_array().unwrap().len(), if guard { 1 } else { 2 });
            check(&input);
        }
    }

    #[test]
    fn empty_array_traps_and_restoring_a_snapshot_are_distinct() {
        use Statement::*;
        for action in [Pop, Load(Num::Y), Store(Num::X, Num::Y), Restore] {
            let trap = !matches!(action, Restore);
            let p = seed(vec![Pop, Pop, Pop, RoundTrip, action, Send(COUNTER, Num::Value)]);
            let input = case(&p);
            assert_eq!(input["revert"], trap);
            assert_eq!(input["calls"].as_array().unwrap().len(), usize::from(!trap));
            check(&input);
        }
    }
}


use harness::{campaign, check, example, framed, literal, word};

mod independent_models {
    use super::*;
    use ethabi::{Token, encode};
    use revm::primitives::hex;
    use runtime::{COUNTER, ECHO, FAIL, REJECT};
    use sha3::{Digest, Keccak256};

    const ROW: &str = "struct Row {uint[] cells; bytes memo; bool live;}";
    const UPDATE: &str = "fn update(Row r,uint n)->Row {
        push(r.cells,n);r.memo=concat(r.memo,bytes(n));r.live=!r.live;return r;
    }";

    #[derive(Clone, Debug, PartialEq)]
    struct Row {
        cells: Vec<u128>,
        memo: Vec<u8>,
        live: bool,
    }

    impl Row {
        fn native(&self) -> Vec<u8> {
            let mut payload = (self.cells.len() as u32).to_le_bytes().to_vec();
            for &n in &self.cells {
                payload.extend(word(n));
            }
            payload.extend(framed(&self.memo));
            payload.push(u8::from(self.live));
            framed(&payload)
        }

        fn token(&self) -> Token {
            Token::Tuple(vec![
                Token::Array(self.cells.iter().map(|&n| Token::Uint(n.into())).collect()),
                Token::Bytes(self.memo.clone()),
                Token::Bool(self.live),
            ])
        }

        fn updated(&self, n: u128) -> Self {
            let mut row = self.clone();
            row.cells.push(n);
            row.memo.extend(word(n));
            row.live = !row.live;
            row
        }
    }

    fn native(rows: &[Row]) -> Vec<u8> {
        let mut bytes = (rows.len() as u32).to_le_bytes().to_vec();
        for row in rows {
            bytes.extend(row.native());
        }
        bytes
    }

    fn wire(rows: &[Row]) -> Vec<u8> {
        encode(&[Token::Array(rows.iter().map(Row::token).collect())])
    }

    fn row() -> impl Strategy<Value = Row> {
        let size = prop_oneof![Just(0usize), Just(1), Just(31), Just(32), Just(33), 0usize..66];
        (prop::collection::vec(any::<u128>(), 0..4),
         size.prop_flat_map(|n| prop::collection::vec(any::<u8>(), n)), any::<bool>())
            .prop_map(|(cells,memo,live)| Row { cells, memo, live })
    }

    fn event(target: [u8;20], value: u64, input: &[u8]) -> Json {
        json!([hex::encode(target), value, hex::encode(input)])
    }

    fn transaction(source: String, value: u64, revert: bool, payload: Vec<u8>, calls: Vec<Json>) -> Json {
        let mut input = example(source, value, revert, payload);
        input["calls"] = Json::Array(calls);
        input
    }

    #[derive(Debug, Clone, Copy)]
    enum Edit {
        Append, Remove, Replace, Duplicate, Save, Restore, Detach, Rejoin, Helper, Swap, Trim, Grow,
    }

    fn submission(widths: &[u16], pool: &[u8], fail: bool, rollback: bool) -> Json {
        let destination = if fail { FAIL } else { ECHO };
        let exit = if rollback { "revert" } else { "halt" };
        let mut source = format!("struct Packet {{uint number;bytes payload;}}
            bytes pool={};uint[] widths=uint[]();", literal(pool));
        for width in widths {
            source.push_str(&format!("push(widths,{width});"));
        }
        source.push_str(&format!("call({},1,'start');
            Packet[] batch=Packet[]();uint i=0;
            while{{if(i==len(widths)){{break;}}
                uint width=widths[i];i=i+1;
                if(width==0){{continue;}}
                push(batch,Packet(i,slice(pool,0,width)));
            }}
            (bool ok,bytes reply)=call({},2,(Packet[]).encode(batch));
            call({},1,reply);{exit} concat(bytes(ok),reply);",
            literal(&COUNTER), literal(&destination), literal(&COUNTER)));
        let mut calls = vec![event(COUNTER, 1, b"start")];
        let mut tokens = Vec::new();
        for (index, &width) in widths.iter().enumerate() {
            if width == 0 { continue; }
            let Some(data) = pool.get(..usize::from(width)) else {
                return transaction(source, 4, true, vec![], calls);
            };
            tokens.push(Token::Tuple(vec![
                Token::Uint(((index + 1) as u64).into()), Token::Bytes(data.to_vec()),
            ]));
        }
        let packet = encode(&[Token::Array(tokens)]);
        calls.push(event(destination, 2, &packet));
        calls.push(event(COUNTER, 1, &packet));
        let mut output = vec![u8::from(!fail)];
        output.extend(packet);
        transaction(source, 4, rollback, framed(&output), calls)
    }

    #[test]
    fn batch_submission_distinguishes_late_slice_failure_call_failure_and_rollback() {
        let pool: Vec<u8> = (0..65).collect();
        for widths in [&[][..], &[0, 0], &[1, 0, 31, 32, 33, 65], &[32, 66, 1]] {
            for fail in [false, true] {
                for rollback in [false, true] {
                    check(&submission(widths, &pool, fail, rollback));
                }
            }
        }
    }

    #[test]
    fn generated_batch_submissions_match_ordered_effects_and_exact_wire_bytes() {
        let width = prop_oneof![Just(0u16), Just(31), Just(32), Just(33), 0u16..68];
        let inputs = (prop::collection::vec(width, 0..8),
            prop::collection::vec(any::<u8>(), 32..68), any::<bool>(), any::<bool>());
        campaign("packet-submission", inputs.prop_map(|(widths, pool, fail, rollback)| {
            submission(&widths, &pool, fail, rollback)
        }));
    }

    impl Edit {
        fn render(self, i: usize, byte: u8) -> String {
            let arg = format!("callvalue()+{byte}");
            let target = format!("a[{i}]");
            match self {
                Edit::Append => format!("push({target}.cells,{arg});"),
                Edit::Remove => format!("pop({target}.cells);"),
                Edit::Replace => format!("{target}.cells[0]={arg};"),
                Edit::Duplicate => format!("{target}=a[{}];", 1 - i),
                Edit::Save => "saved=a;".into(),
                Edit::Restore => "a=saved;".into(),
                Edit::Detach => format!("child={target};push(child.cells,{arg});"),
                Edit::Rejoin => format!("{target}=child;child.memo=0x;"),
                Edit::Helper => format!("{target}=update({target},{arg});"),
                Edit::Swap => "a=concat(slice(a,1,1),slice(a,0,1));".into(),
                Edit::Trim => "pop(a);push(a,child);".into(),
                Edit::Grow => format!("{target}.memo=concat({target}.memo,bytes({arg}));"),
            }
        }
    }

    struct RowHistory {
        rows: Vec<Row>,
        saved: Vec<Row>,
        child: Row,
    }

    impl RowHistory {
        fn apply(&mut self, op: Edit, i: usize, n: u128) -> Option<()> {
            let Self { rows, saved, child } = self;
            match op {
                Edit::Append => rows[i].cells.push(n),
                Edit::Remove => { rows[i].cells.pop()?; }
                Edit::Replace => *rows[i].cells.first_mut()? = n,
                Edit::Duplicate => rows[i] = rows[1 - i].clone(),
                Edit::Save => *saved = rows.clone(),
                Edit::Restore => *rows = saved.clone(),
                Edit::Detach => {
                    *child = rows[i].clone();
                    child.cells.push(n);
                }
                Edit::Rejoin => {
                    rows[i] = child.clone();
                    child.memo.clear();
                }
                Edit::Helper => rows[i] = rows[i].updated(n),
                Edit::Swap => rows.swap(0, 1),
                Edit::Trim => rows[1] = child.clone(),
                Edit::Grow => rows[i].memo.extend(word(n)),
            }
            Some(())
        }
    }

    fn history(value: u64, memo: &[u8], edits: &[(Edit, usize, u8)], reject: bool) -> Json {
        let mut source = format!("{ROW}{UPDATE}
            Row seed=Row([callvalue()],{},true);Row[] a=[seed,seed];
            Row[] saved=a;Row child=a[0];call({},1,'begin');", literal(memo), literal(&COUNTER));
        let seed = Row { cells: vec![value.into()], memo: memo.to_vec(), live: true };
        let rows = vec![seed.clone(), seed.clone()];
        let mut model = RowHistory { saved: rows.clone(), rows, child: seed };
        let mut calls = vec![event(COUNTER,1,b"begin")];
        let mut trapped = false;
        for &(op, index, byte) in edits {
            let i = index % model.rows.len();
            let n = u128::from(value) + u128::from(byte);
            source.push_str(&op.render(i, byte));
            trapped = trapped || model.apply(op, i, n).is_none();
        }
        let RowHistory { mut rows, saved, child } = model;
        let exit = if reject { "revert" } else { "halt" };
        source.push_str(&format!("call({},1,child.memo);push(saved,child);{exit} concat(a,saved);",
                                 literal(&COUNTER)));
        if trapped {
            return transaction(source, value, true, vec![], calls);
        }
        calls.push(event(COUNTER,1,&child.memo));
        rows.extend(saved);
        rows.push(child);
        transaction(source, value, reject, native(&rows), calls)
    }

    #[test]
    fn detached_children_and_restored_snapshots_survive_reallocation() {
        use Edit::*;
        let edits = [(Duplicate,1,0),(Detach,0,5),(Grow,1,4),(Save,0,0),(Remove,0,0),
                     (Trim,0,0),(Restore,0,0),(Rejoin,1,0),(Helper,0,8),(Swap,0,0)];
        for reject in [false,true] {
            check(&history(7,b"old",&edits,reject));
        }
    }

    #[test]
    fn first_bad_nested_access_prevents_recovery_and_later_calls() {
        use Edit::*;
        for op in [Remove, Replace] {
            check(&history(9,b"before",&[(Remove,0,0),(op,0,2),(Restore,0,0)],false));
        }
    }

    #[test]
    fn generated_nested_value_histories() {
        use Edit::*;
        let op = prop::sample::select(vec![Append,Remove,Replace,Duplicate,Save,Restore,
                                           Detach,Rejoin,Helper,Swap,Trim,Grow]);
        campaign("nested-value-histories", (
            2u64..=65535, prop::collection::vec(any::<u8>(),0..34),
            prop::collection::vec((op,0usize..2,any::<u8>()),1..=7), any::<bool>()
        ).prop_map(|(n,memo,edits,reject)| history(n,&memo,&edits,reject)));
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Fault {
        Clean, Head, Count, Duplicate, Reordered, OffsetBase, Gap, Overlap,
        Unaligned, Flag, Length, Padding, Short, Extra, CellCount, HighOffset,
    }

    const FAULTS: [Fault; 16] = [
        Fault::Clean, Fault::Head, Fault::Count, Fault::Duplicate, Fault::Reordered,
        Fault::OffsetBase, Fault::Gap, Fault::Overlap, Fault::Unaligned, Fault::Flag,
        Fault::Length, Fault::Padding, Fault::Short, Fault::Extra, Fault::CellCount,
        Fault::HighOffset,
    ];

    fn set_word(raw: &mut [u8], pos: usize, n: usize) {
        raw[pos..pos+32].copy_from_slice(&word(n as u128));
    }

    fn corrupt(rows: &[Row;2], fault: Fault) -> Vec<u8> {
        let mut raw = wire(rows);
        let first = 128;
        let second = first + 32 * (5 + rows[0].cells.len() + rows[0].memo.len().div_ceil(32));
        let cells = second + 96;
        let memo = cells + 32 * (1 + rows[1].cells.len());
        match fault {
            Fault::Clean => (),
            Fault::Head => set_word(&mut raw,0,0),
            Fault::Count => set_word(&mut raw,32,1usize << 32),
            Fault::Duplicate => set_word(&mut raw,96,64),
            Fault::Reordered => {
                set_word(&mut raw,64,second-64);
                set_word(&mut raw,96,64);
            }
            Fault::OffsetBase => set_word(&mut raw,96,second-32),
            Fault::Gap => {
                raw.splice(memo..memo, [0u8;32]);
                set_word(&mut raw,second+32,memo-second+32);
            }
            Fault::Overlap => set_word(&mut raw,second+32,96),
            Fault::Unaligned => set_word(&mut raw,second+32,memo-second+1),
            Fault::Flag => set_word(&mut raw,second+64,2),
            Fault::Length => raw[memo] = 1,
            Fault::Padding => {
                assert_ne!(rows[1].memo.len()%32,0);
                *raw.last_mut().unwrap() = 1;
            }
            Fault::Short => { raw.pop(); }
            Fault::Extra => raw.extend([0;32]),
            Fault::CellCount => set_word(&mut raw,cells,1usize << 32),
            Fault::HighOffset => raw[second+32] = 1,
        }
        raw
    }

    #[derive(Clone, Copy, Debug)]
    enum Consumer { Discard, Project, Native, Reencode, Digest, Reject }

    const CONSUMERS: [Consumer;6] = [Consumer::Discard,Consumer::Project,Consumer::Native,
                                    Consumer::Reencode,Consumer::Digest,Consumer::Reject];

    fn decoding(mut rows: [Row;2], fault: Fault, consumer: Consumer) -> Json {
        if fault == Fault::Padding && rows[1].memo.len()%32 == 0 {
            rows[1].memo.push(0);
        }
        let input = corrupt(&rows,fault);
        let valid = fault == Fault::Clean;
        let mut source = format!("{ROW}
            call({},2,'start');(bool ok,bytes input)=call({},1,{});
            if(!ok){{revert 'unexpected';}}", literal(&COUNTER), literal(&ECHO), literal(&input));
        source.push_str("Row[] decoded=(Row[]).decode(input);");
        source.push_str(&format!("call({},2,'after');",literal(&COUNTER)));
        let (exit,payload) = match consumer {
            Consumer::Discard => ("halt 7;",word(7)),
            Consumer::Project => ("halt decoded[0].live;",vec![u8::from(rows[0].live)]),
            Consumer::Native => ("halt decoded;",native(&rows)),
            Consumer::Reencode => ("halt (Row[]).encode(decoded);",framed(&wire(&rows))),
            Consumer::Digest => ("halt uint(keccak((Row[]).encode(decoded)));",Keccak256::digest(wire(&rows)).to_vec()),
            Consumer::Reject => ("revert decoded[1].memo;",framed(&rows[1].memo)),
        };
        source.push_str(exit);
        let mut calls = vec![event(COUNTER,2,b"start"),event(ECHO,1,&input)];
        if valid { calls.push(event(COUNTER,2,b"after")); }
        transaction(source,8,!valid || matches!(consumer,Consumer::Reject),
                    if valid { payload } else { vec![] },calls)
    }

    fn sample() -> [Row;2] {
        [Row { cells:vec![], memo:vec![], live:false },
         Row { cells:vec![0,u128::MAX], memo:vec![0x81;33], live:true }]
    }

    #[test]
    fn canonical_rows_are_observable_through_each_consumer() {
        for consumer in CONSUMERS {
            check(&decoding(sample(), Fault::Clean, consumer));
        }
    }

    #[test]
    fn malformed_unread_fields_abort_before_the_next_effect() {
        for fault in &FAULTS[1..] {
            for consumer in [Consumer::Discard,Consumer::Project] {
                check(&decoding(sample(), *fault, consumer));
            }
        }
    }

    #[test]
    fn generated_canonical_rows_preserve_native_and_wire_values() {
        campaign("nested-canonical", (row(),row(),prop::sample::select(CONSUMERS.to_vec()))
            .prop_map(|(a,b,consumer)| decoding([a,b],Fault::Clean,consumer)));
    }

    #[test]
    fn generated_recursive_corruptions_revert_before_consumption() {
        campaign("nested-corruptions", (row(),row(),prop::sample::select(FAULTS[1..].to_vec()),
            prop::sample::select(CONSUMERS.to_vec()))
            .prop_map(|(a,b,fault,consumer)| decoding([a,b],fault,consumer)));
    }

    fn scalar_case(n: u8, signed: i8, address: [u8;20], tag: [u8;3], fault: usize) -> Json {
        let fields = Token::Tuple(vec![
            Token::Uint(n.into()), Token::Bool(n != 0), Token::Address(address.into()),
            Token::Int(ethabi::ethereum_types::U256::from_big_endian(&[
                vec![if signed < 0 {255} else {0};31], vec![signed as u8]
            ].concat())), Token::FixedBytes(tag.to_vec()),
        ]);
        let mut input = encode(&[Token::Array(vec![fields.clone(),fields])]);
        let second = 64 + 5*32;
        match fault {
            0 => (),
            1 => input[second+30] = 1,
            2 => input[second+63] = 2,
            3 => input[second+64] = 1,
            4 => input[second+96] ^= 0xff,
            5 => input[second+131] = 1,
            _ => unreachable!(),
        }
        let source = format!("struct Item {{uint n;bool active;address owner;sint delta;bytes tag;}}
            (bool ok,bytes raw)=call({},1,{});
            Item[] items=((uint8,bool,address,int8,bytes3)[]).decode(raw);
            call({},1,items[0].tag);
            halt ((uint8,bool,address,int8,bytes3)[]).encode(items);",
            literal(&ECHO),literal(&input),literal(&COUNTER));
        let mut calls = vec![event(ECHO,1,&input)];
        if fault == 0 { calls.push(event(COUNTER,1,&tag)); }
        transaction(source,4,fault != 0,if fault == 0 { framed(&input) } else { vec![] },calls)
    }

    #[test]
    fn second_element_scalar_words_require_canonical_extension_and_padding() {
        for fault in 0..=5 {
            check(&scalar_case(255,-128,[0xff;20],[0,1,255],fault));
        }
    }

    #[test]
    fn generated_narrow_abi_fields_validate_before_the_first_projection() {
        campaign("nested-scalar-words", (any::<u8>(),any::<i8>(),any::<[u8;20]>(),
            any::<[u8;3]>(),0usize..6).prop_map(|(n,s,a,t,f)| scalar_case(n,s,a,t,f)));
    }

    #[derive(Clone, Copy, Debug)]
    enum Exit { Commit, Rollback, Bubble, Bounds, BadDecode, Early }

    fn batch(rows: Vec<Row>, to: [u8;20], amount: u64, value: u64, exit: Exit) -> Json {
        let raw = wire(&rows);
        let guard = match exit {
            Exit::Bubble => "if(!ok){revert reply;}",
            Exit::Bounds => "current[j].cells[len(current[j].cells)];",
            Exit::BadDecode => "(uint8).decode(slice(request,0,31));",
            _ => "",
        };
        let early = if matches!(exit,Exit::Early) { "if(rows[j].live){revert rows[j].memo;}" } else { "" };
        let finish = if matches!(exit,Exit::Rollback) { "revert" } else { "halt" };
        let source = format!("{ROW}{UPDATE}
            call({},1,'begin');
            (bool received,bytes input)=call({},0,{});
            Row[] rows=(Row[]).decode(input);
            Row[] current=rows;uint i=0;bytes replies=0x;
            while{{
                if(i==len(current)){{break;}}
                uint j=i;i=i+1;
                {early}
                if(!rows[j].live){{continue;}}
                current[j]=update(current[j],callvalue()+j);
                bytes request=keccak((Row).encode(current[j]));
                (bool ok,bytes reply)=call({},{amount},request);
                {guard}
                replies=concat(replies,concat(bytes(ok),reply));
            }}
            call({},0,replies);
            {finish} (Row[],Row[],bytes,uint256).encode(rows,current,replies,balance(self()));",
            literal(&COUNTER),literal(&ECHO),literal(&raw),literal(&to),literal(&COUNTER));
        let mut calls = vec![event(COUNTER,1,b"begin"),event(ECHO,0,&raw)];
        let mut balance = value-1;
        let mut counter = 1u128;
        let mut current = rows.clone();
        let mut replies = Vec::new();
        for (j,row) in rows.iter().enumerate().filter(|(_,r)| r.live) {
            if matches!(exit,Exit::Early) {
                return transaction(source,value,true,framed(&row.memo),calls);
            }
            current[j] = row.updated(u128::from(value)+j as u128);
            let request = Keccak256::digest(encode(&[current[j].token()])).to_vec();
            calls.push(event(to,amount,&request));
            let (ok,reply) = if amount > balance {
                (false,vec![])
            } else if to == COUNTER {
                counter += 1;
                (true,word(counter))
            } else if to == REJECT {
                (false,word(1))
            } else {
                (to == ECHO,request)
            };
            if ok { balance -= amount; }
            match exit {
                Exit::Bubble if !ok => return transaction(source,value,true,framed(&reply),calls),
                Exit::Bounds | Exit::BadDecode => return transaction(source,value,true,vec![],calls),
                _ => (),
            }
            replies.push(u8::from(ok));
            replies.extend(reply);
        }
        calls.push(event(COUNTER,0,&replies));
        let array = |items: &[Row]| Token::Array(items.iter().map(Row::token).collect());
        let output = encode(&[array(&rows),array(&current),Token::Bytes(replies),Token::Uint(balance.into())]);
        transaction(source,value,matches!(exit,Exit::Rollback),framed(&output),calls)
    }

    #[test]
    fn filtered_batches_preserve_input_and_commit_only_successful_subcalls() {
        let [mut a,b] = sample();
        a.live = true;
        for to in [COUNTER,ECHO,FAIL,REJECT] {
            for exit in [Exit::Commit,Exit::Rollback] {
                check(&batch(vec![a.clone(),b.clone()],to,3,5,exit));
            }
        }
    }

    #[test]
    fn failures_at_distinct_stages_have_distinct_payloads_and_call_prefixes() {
        let [skip,live] = sample();
        for (exit,to,expected_calls) in [
            (Exit::Early,ECHO,2), (Exit::Bounds,COUNTER,3), (Exit::BadDecode,COUNTER,3),
            (Exit::Bubble,FAIL,3), (Exit::Bubble,REJECT,3), (Exit::Rollback,COUNTER,5),
        ] {
            let input = batch(vec![skip.clone(),live.clone(),live.clone()],to,2,9,exit);
            assert_eq!(input["calls"].as_array().unwrap().len(),expected_calls);
            assert_eq!(input["revert"],true);
            check(&input);
        }
    }

    #[test]
    fn filtered_or_empty_batches_skip_traps_but_still_finalize() {
        for rows in [vec![],vec![sample()[0].clone()]] {
            check(&batch(rows,FAIL,1,2,Exit::BadDecode));
        }
    }

    #[test]
    fn generated_batches_combine_filtering_snapshots_and_effects() {
        let target = prop::sample::select(vec![COUNTER,ECHO,FAIL,REJECT]);
        campaign("batch-effects", (prop::collection::vec(row(),0..=3), target,0u64..5,1u64..10,
            any::<bool>()).prop_map(|(rows,to,amount,value,rollback)|
                batch(rows,to,amount,value,if rollback { Exit::Rollback } else { Exit::Commit })));
    }

    #[test]
    fn generated_first_failures_preserve_only_attempted_calls() {
        let exit = prop::sample::select(vec![Exit::Bubble,Exit::Bounds,Exit::BadDecode,Exit::Early]);
        campaign("batch-first-failure", (row(),row(),exit,any::<bool>(),1u64..8)
            .prop_map(|(mut a,mut b,exit,reject,value)| {
                a.live = false;
                b.live = true;
                let to = match exit {
                    Exit::Bubble if reject => REJECT,
                    Exit::Bubble => FAIL,
                    _ => COUNTER,
                };
                batch(vec![a,b.clone(),b],to,1,value,exit)
            }));
    }

    fn competing_failures(value: u64, first: usize, second: usize, memo: &[u8]) -> Json {
        let mut source = format!("bytes memo={};uint[] xs=[callvalue()];",literal(memo));
        let mut calls = vec![];
        let mut failure = None;
        for (index,kind) in [first,second].into_iter().enumerate() {
            let marker = word(index as u128);
            source.push_str(&format!("call({},1,bytes(callvalue()-callvalue()+{index}));",literal(&COUNTER)));
            if failure.is_none() { calls.push(event(COUNTER,1,&marker)); }
            let (statement,expected) = match kind {
                0 => ("if(callvalue()==0){revert memo;}",None),
                1 => ("if(callvalue()!=0){revert memo;}",Some(framed(memo))),
                2 => ("xs[callvalue()];",Some(vec![])),
                3 => ("(bool).decode(bytes(callvalue()));",Some(vec![])),
                4 => ("if(callvalue()!=0){revert callvalue();}",Some(word(value.into()))),
                _ => unreachable!(),
            };
            source.push_str(statement);
            if failure.is_none() { failure = expected; }
        }
        source.push_str(&format!("call({},1,memo);halt keccak(memo);",literal(&ECHO)));
        if let Some(payload) = failure {
            transaction(source,value,true,payload,calls)
        } else {
            calls.push(event(ECHO,1,memo));
            transaction(source,value,false,framed(&Keccak256::digest(memo)),calls)
        }
    }

    #[test]
    fn competing_traps_and_explicit_reverts_respect_source_order() {
        for (first,second) in [(1,2),(2,1),(3,4),(4,3),(0,1),(0,0)] {
            check(&competing_failures(7,first,second,b"first"));
        }
    }

    #[test]
    fn generated_competing_exits_keep_the_first_failure() {
        campaign("competing-exits", (3u64..=65535,0usize..5,0usize..5,
            prop::collection::vec(any::<u8>(),0..66))
            .prop_map(|(value,a,b,memo)| competing_failures(value,a,b,&memo)));
    }

    #[test]
    fn replay_needs_only_the_saved_case_and_preserves_the_expected_effects() {
        let case = competing_failures(7,0,1,&[0,255]);
        let record = json!({"campaign":"competing-exits","seed":41,"case":case});
        let encoded = serde_json::to_vec_pretty(&record).unwrap();
        let restored: Json = serde_json::from_slice(&encoded).unwrap();
        let replay = &restored["case"];
        assert_eq!(replay["payload"],"0200000000ff");
        assert_eq!(replay["revert"],true);
        assert_eq!(replay["calls"],json!([event(COUNTER,1,&word(0)),event(COUNTER,1,&word(1))]));
        check(replay);
    }
}
