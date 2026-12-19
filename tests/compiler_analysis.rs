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

    pub(super) use asm::Asm as TestAssembler;
}

mod runtime {
    include!("common/runtime.rs");
    include!("common/observe.rs");
}

#[path = "common/differential.rs"]
mod harness;
use harness::{campaign, check, example, framed, literal, word};

fn typed(source: &str) -> sema::Analysis {
    let tokens = lexer::lex(source).unwrap();
    let program = parser::parse(&tokens, source.len()).unwrap();
    sema::analyze(&program, "main.mul", &Default::default()).unwrap()
}

mod flow {
    use super::*;

    #[test]
    fn joins_keep_only_the_reaching_definition_on_each_path() {
        campaign("analysis-joins", (0u64..4, any::<u16>(), any::<u16>()).prop_map(|(path, a, b)| {
            let src = format!("uint x=callvalue()+11;uint y=x;
            if(callvalue()<2){{x={a};if(callvalue()==1){{y=x;}}}}
            else{{y={b};if(callvalue()==3){{x=y+1;}}}}
            halt x*100000+y;");
            let (x, y) = match path {
                0 => (a as u64, 11),
                1 => (a as u64, a as u64),
                2 => (13, b as u64),
                _ => (b as u64 + 1, b as u64),
            };
            example(src, path, false, word((x * 100000 + y).into()))
        }));
    }

    #[test]
    fn loop_carried_definitions_survive_continue_and_break() {
        campaign("analysis-backedge", (0u64..15, 1u64..16, 2u64..6).prop_map(|(n, stop, skip)| {
            let src = format!("uint i=0;uint a=1;uint b=2;
            while{{if(i==callvalue()){{break;}}i=i+1;uint old=a;a=b;
                if(i=={stop}){{break;}}if(i%{skip}==0){{continue;}}b=old+b;
            }}halt a*10000+b;");
            let (mut a, mut b) = (1u128, 2u128);
            for i in 1..=n {
                let old = a;
                a = b;
                if i == stop { break; }
                if i % skip != 0 { b += old; }
            }
            example(src, n, false, word(a * 10000 + b))
        }));
    }

    #[test]
    fn inner_loop_exit_does_not_kill_outer_live_values() {
        for n in 0..=5u64 {
            check(&example("uint i=0;uint sum=0;while{
            if(i==callvalue()){break;}i=i+1;uint j=0;
            while{if(j==i){break;}j=j+1;if(j==2){continue;}sum=sum+i;}
            sum=sum+10;}halt sum;", n, false,
                word((1..=n).map(|i| 10+i*(i-u64::from(i>=2))).sum::<u64>().into())));
        }
    }

    #[test]
    fn reads_in_index_target_and_repeated_operands() {
        campaign("analysis-target", (0u64..3, any::<u8>()).prop_map(|(i, k)| {
            let src = format!("uint[] a=[4,5,6];uint j=callvalue();uint x=a[j];
            a[j]=x*x+x+{k};halt a[0]*1000000+a[1]*1000+a[2];");
            let mut a = [4u128, 5, 6];
            let x = &mut a[i as usize];
            *x = *x * *x + *x + k as u128;
            example(src, i, false, word(a[0]*1000000 + a[1]*1000 + a[2]))
        }));
    }

    #[test]
    fn unused_tuple_slots_do_not_shift_live_results() {
        for (expr, expected) in [("x", 7), ("y", 8), ("z", 9), ("x+y+z+x", 31)] {
            check(&example(format!("fn split(uint n)->(uint a,uint b,uint c){{
            return (n,n+1,n+2);}}(uint x,uint y,uint z)=split(callvalue());halt {expr};"),
                7, false, word(expected)));
        }
    }

    #[test]
    fn identical_names_in_separate_modules_do_not_share_facts() {
        let mut case = example("import a from 'a.mul';import b from 'b.mul';
        uint x=callvalue();halt a.f(x)*100+b.f(x);", 3, false, word(415));
        case["imports"] = json!({
            "a.mul":"export fn f(uint x)->uint{uint y=x+1;return y;}",
            "b.mul":"export fn f(uint x)->uint{uint y=x*5;return y;}"
        });
        check(&case);
    }

    #[test]
    fn recursive_frames_preserve_locals_across_calls() {
        campaign("analysis-frames", (0u64..8).prop_map(|n| {
            example("fn f(uint x)->uint{if(x==0){return 0;}uint t=x*3;
            uint inner=f(x-1);return inner+t+x;}halt f(callvalue());",
                n, false, word((2*n*(n+1)).into()))
        }));
    }

    #[test]
    fn removing_dead_total_expressions_preserves_cost_of_live_path() {
        let clean = codegen::generate_typed(&typed("uint x=callvalue();halt x+1;")).unwrap();
        let dirty = codegen::generate_typed(&typed("uint x=callvalue();uint y=x+9;
        uint z=y*y;uint unused=z+x;halt x+1;")).unwrap();
        let (expected, budget) = runtime::observe(&clean, 6);
        let (actual, gas) = runtime::observe(&dirty, 6);
        assert_eq!(actual, expected);
        assert!(dirty.len() <= clean.len());
        assert!(gas <= budget);
    }
}

mod effects {
    use super::*;
    use revm::primitives::hex;
    use runtime::{COUNTER, ECHO, FAIL, REJECT};

    fn call(to: [u8; 20], amount: u64, data: &[u8]) -> Json {
        json!([hex::encode(to), amount, hex::encode(data)])
    }

    fn ticks(body: &str, value: u64, count: usize, revert: bool, payload: Vec<u8>) -> Json {
        let source = format!("fn tick()->uint{{(bool ok,bytes data)=call({},0,0x);
        if(!ok){{revert;}}return uint(data);}}{body}", literal(&COUNTER));
        let mut case = example(source, value, revert, payload);
        case["calls"] = Json::Array(vec![call(COUNTER, 0, &[]); count]);
        case
    }

    #[test]
    fn unused_calls_follow_transitive_effects_through_recursion() {
        campaign("analysis-transitive", (0u64..7).prop_map(|n| {
            ticks("fn visit(uint n)->uint{if(n==0){return 0;}uint unused=tick();
            return visit(n-1);}fn wrap(uint n)->uint{return visit(n);}
            uint dead=wrap(callvalue());halt tick();", n, n as usize+1, false, word(n as u128+1))
        }));
    }

    #[test]
    fn dead_short_circuit_results_retain_exactly_taken_effects() {
        campaign("analysis-lazy", (any::<bool>(), any::<bool>(), any::<bool>())
            .prop_map(|(lhs, and, invert)| {
                let op = if and { "&&" } else { "||" };
                let rhs = if invert { "tick()==0" } else { "tick()>0" };
                let count = 1 + usize::from(lhs == and);
                ticks(&format!("bool dead=(callvalue()!=0) {op} ({rhs});halt tick();"),
                    lhs.into(), count, false, word(count as u128))
            }));
    }

    #[test]
    fn discarded_nested_operands_run_once_in_source_order() {
        check(&ticks("struct R {uint[] values;uint id;}
        fn keep(uint x,uint y)->uint{return x;}
        R r=R([tick(),tick()],tick());uint x=keep(tick(),tick());
        uint[] a=[0,0];a[tick()-6]=tick();halt x*100+a[0]*10+tick();",
            0, 8, false, word(478)));
    }

    #[test]
    fn unused_fallible_expressions_stop_later_effects() {
        for stmt in [
            "uint bad=1/callvalue();",
            "uint bad=12%callvalue();",
            "uint[] a=[7];uint bad=a[callvalue()+1];",
            "bytes b='abc';bytes bad=slice(b,callvalue(),4);",
            "bytes b=bytes(callvalue()+2);bool bad=(bool).decode(b);",
            "bytes bad=(uint8).encode(callvalue()+256);",
        ] {
            check(&ticks(&format!("tick();{stmt}halt tick();"), 0, 1, true, vec![]));
        }
    }

    #[test]
    fn early_exits_inside_callees_prevent_later_effects() {
        for revert in [false, true] {
            let exit = if revert { "revert" } else { "halt" };
            check(&ticks(&format!("fn stop(uint x)->uint{{if(x>0){{{exit} tick();}}return x;}}
            uint unused=stop(callvalue());halt tick();"), 1, 1, revert, word(1)));
        }
    }

    #[test]
    fn balances_are_read_on_the_correct_side_of_unknown_calls() {
        campaign("analysis-balance", (1u64..10, 0usize..4).prop_map(|(amount, kind)| {
            let to = [ECHO, FAIL, COUNTER, REJECT][kind];
            let paid = if to == FAIL || to == REJECT { 0 } else { amount };
            let src = format!("uint start=balance(self());call({},{amount},'pay');
            uint end=balance(self());halt start*100+end;", literal(&to));
            let mut case = example(src, 10, false, word((1010-paid).into()));
            case["calls"] = json!([call(to, amount, b"pay")]);
            case
        }));
    }

    #[test]
    fn response_used_after_another_call_survives_all_projection_modes() {
        campaign("analysis-escape-response", (prop::collection::vec(any::<u8>(), 0..70),
            any::<bool>(), 0u64..4).prop_map(|(data, ok, mode)| {
            let to = if ok { ECHO } else { FAIL };
            let source = format!("struct R {{bytes data;bool ok;}}
            fn save(bytes x,bool success)->R{{return R(x,success);}}
            (bool success,bytes raw)=call({},0,{});
            R saved=save(raw,success);call({},0,'clobber');
            if(callvalue()==0){{halt bytes(saved.ok);}}
            if(callvalue()==1){{halt bytes(len(saved.data));}}
            if(callvalue()==2){{halt saved.data;}}revert concat(saved.data,raw);",
                literal(&to), literal(&data), literal(&COUNTER));
            let expected = match mode {
                0 => vec![ok as u8],
                1 => word(data.len() as u128),
                2 => data.clone(),
                _ => data.repeat(2),
            };
            let mut case = example(source, mode, mode == 3, framed(&expected));
            case["calls"] = json!([call(to,0,&data), call(COUNTER,0,b"clobber")]);
            case
        }));
    }

    #[test]
    fn imported_overloads_have_independent_effects() {
        let mut case = example("import m from 'm.mul';uint a=m.f(true);uint b=m.f(callvalue());
        halt 9;", 1, false, word(9));
        case["imports"] = json!({"m.mul": format!("export fn f(bool x)->uint{{return uint(x);}}
        export fn f(uint x)->uint{{call({},0,bytes(x));return x;}}", literal(&COUNTER))});
        case["calls"] = json!([call(COUNTER,0,&word(1))]);
        check(&case);
    }
}

mod ownership {
    use super::*;

    fn array(items: &[Vec<u8>]) -> Vec<u8> {
        let mut out = (items.len() as u32).to_le_bytes().to_vec();
        for item in items { out.extend(framed(item)); }
        out
    }

    #[test]
    fn returned_siblings_and_input_have_independent_storage() {
        campaign("analysis-siblings", (prop::collection::vec(any::<u8>(), 0..65),
            prop::collection::vec(any::<u8>(), 0..65)).prop_map(|(a, b)| {
            let src = format!("fn pair(bytes[] arg)->(bytes[] x,bytes[] y){{return (arg,arg);}}
            bytes[] original=[{}];(bytes[] left,bytes[] right)=pair(original);
            left[0]={};push(right,left[0]);left[0]='end';
            halt concat(original,concat(left,right));", literal(&a), literal(&b));
            example(src, 0, false, array(&[a.clone(), b"end".to_vec(), a, b]))
        }));
    }

    #[test]
    fn branch_selected_nested_aliases_keep_prior_versions() {
        campaign("analysis-records", (0u64..2, prop::collection::vec(any::<u8>(), 0..68))
            .prop_map(|(side, bytes)| {
                let src = format!("struct Pair {{bytes[] left;bytes[] right;}}
                bytes[] a=['a','b'];Pair p=Pair(a,a);bytes[] snap=p.left;
                if(callvalue()==1){{p.right[0]='r';snap=p.right;}}
                p.right[0]={};p.left[1]='l';a[0]='x';
                halt concat(concat(snap,p.left),concat(p.right,a));", literal(&bytes));
                let first = if side == 0 { b'a' } else { b'r' };
                example(src, side, false, array(&[vec![first], vec![98], vec![97], vec![108],
                    bytes, vec![98], vec![120], vec![98]]))
            }));
    }

    #[test]
    fn snapshots_escape_iteration_scratch_storage() {
        campaign("analysis-snapshots", (0u64..10, 1usize..18).prop_map(|(n, width)| {
            let suffix = vec![0xff; width];
            let src = format!("bytes current=0x;bytes[] saved=bytes[]();uint i=0;
            while{{if(i==callvalue()){{break;}}current=concat(current,{});
                push(saved,current);i=i+1;if(i%2==0){{continue;}}
                current=concat(current,'x');}}halt saved;", literal(&suffix));
            let mut cur = Vec::new();
            let mut saved = Vec::new();
            for i in 1..=n {
                cur.extend_from_slice(&suffix);
                saved.push(cur.clone());
                if i % 2 == 1 { cur.push(b'x'); }
            }
            example(src, n, false, array(&saved))
        }));
    }

    #[test]
    fn generated_copy_overwrite_and_rebind_sequences() {
        let edit = (0usize..3, 0usize..3, 0u8..4, any::<u8>());
        campaign("analysis-rebind", prop::collection::vec(edit, 1..12).prop_map(|edits| {
            let mut src = String::from("uint[] a=[1];uint[] b=a;uint[] c=b;");
            let mut model = [vec![1u128], vec![1], vec![1]];
            let names = ["a", "b", "c"];
            for (dst, from, op, n) in edits {
                let (x, y) = (names[dst], names[from]);
                match op {
                    0 => {
                        src.push_str(&format!("{x}={y};"));
                        model[dst] = model[from].clone();
                    }
                    1 => {
                        src.push_str(&format!("push({x},{y}[0]);"));
                        let item = model[from][0];
                        model[dst].push(item);
                    }
                    2 if model[dst].len() > 1 => {
                        src.push_str(&format!("pop({x});"));
                        model[dst].pop();
                    }
                    _ => {
                        src.push_str(&format!("{x}[0]={y}[0]+{n};"));
                        model[dst][0] = model[from][0] + n as u128;
                    }
                }
            }
            src.push_str("halt concat(a,concat(b,c));");
            let values = model.concat();
            let mut payload = (values.len() as u32).to_le_bytes().to_vec();
            payload.extend(values.into_iter().flat_map(word));
            example(src, 0, false, payload)
        }));
    }

    #[test]
    fn bounds_fact_cannot_follow_rebinding_or_shrink() {
        for change in ["pop(a);", "a=[7];", "if(callvalue()>0){pop(a);}"] {
            let src = format!("uint[] a=[1,2];uint i=callvalue();if(i>=len(a)){{halt 0;}}
            uint saved=a[i];{change}halt saved+a[i];");
            check(&example(src, 1, true, vec![]));
        }
    }

    #[test]
    fn denominator_fact_expires_after_assignment() {
        check(&example("uint x=callvalue();if(x==0){halt 0;}uint n=10/x;
        x=x-1;halt n+10/x;", 1, true, vec![]));
    }
}

mod validation {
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
}

mod bytecode {
    use super::*;
    use codegen::TestAssembler as Asm;
    use std::collections::BTreeSet;

    fn boundaries(code: &[u8]) {
        let mut starts = BTreeSet::new();
        let mut jumps = Vec::new();
        let mut pc = 0;
        let mut pushed = None;
        while pc < code.len() {
            starts.insert(pc);
            let op = code[pc];
            assert!(op <= 0x33, "invalid V1 opcode {op:#x} at {pc}");
            pc += 1;
            if op == 0 {
                let header = code.get(pc..pc+4).expect("truncated PUSH header");
                let len = u32::from_be_bytes(header.try_into().unwrap()) as usize;
                pc += 4;
                let data = code.get(pc..pc+len).expect("truncated PUSH data");
                pushed = Some(data);
                pc += len;
            } else {
                if op == 1 {
                    if let Some(data) = pushed.filter(|data| data.len() >= 4) {
                        let target = u32::from_be_bytes(data[data.len()-4..].try_into().unwrap());
                        jumps.push((pc-1, target as usize));
                    }
                }
                pushed = None;
            }
        }
        assert!(!starts.is_empty());
        for (origin, target) in jumps {
            assert!(starts.contains(&target), "jump at {origin} to non-instruction {target}");
        }
    }

    fn inspect(source: &str) {
        let analysis = typed(source);
        let optimized = codegen::generate_typed(&analysis).unwrap();
        let reference = codegen::before_passes(analysis).unwrap();
        boundaries(&optimized);
        boundaries(&reference);
    }

    fn rejected(a: Asm, reasons: &str) {
        let err = a.finish().expect_err("invalid V1 program accepted");
        let message = format!("{err:#}").to_lowercase();
        assert!(reasons.split('|').any(|s| message.contains(s)), "{message}");
    }

    fn tape(bytes: &[u8]) -> Asm {
        let a = Asm::default();
        for &b in bytes { a.op(b); }
        a
    }

    #[test]
    fn compiler_handles_literal_prefixes_loops_calls_and_dynamic_returns() {
        for source in [
            "halt;",
            "revert 0x00000000ff010203;",
            "uint i=0;while{if(i==callvalue()){break;}i=i+1;if(i==2){continue;}}halt i;",
            "fn f(uint n)->uint{if(n==0){return 1;}return n*f(n-1);}halt f(callvalue());",
            "bytes raw=(uint256,bytes).encode(callvalue(),'xyz');halt raw;",
            "uint[] a=[1,2,3];halt a[callvalue()];",
        ] {
            inspect(source);
        }
    }

    #[test]
    fn unconditional_transfers_fit_one_literal_and_one_jump() {
        let a = Asm::default();
        let end = a.label();
        a.jump(end);
        a.pair(0, 0, 3);
        a.mark(end);
        a.pair(0, 0, 2);
        let code = a.finish().unwrap();
        boundaries(&code);
        assert_eq!(runtime::execute(&code, 0), runtime::Outcome::Returned(vec![]));
        assert!(code.len() <= 2 * 14 + 11, "transfer used {} bytes", code.len() - 28);
    }

    #[test]
    fn unresolved_label_is_diagnostic() {
        let a = Asm::default();
        a.jump(a.label());
        rejected(a, "label|jump|target");
    }

    #[test]
    fn unknown_label_is_diagnostic() {
        let a = Asm::default();
        a.jump(93);
        rejected(a, "label|jump|target");
    }

    #[test]
    fn invalid_opcode_after_exit_is_still_rejected() {
        let a = Asm::default();
        a.pair(0,0,2);
        a.op(0xff);
        rejected(a, "opcode|instruction");
    }

    #[test]
    fn oversized_push_claim_is_rejected_without_allocating_payload() {
        rejected(tape(&[0,255,255,255,255]), "push|length|truncat|operand");
    }

    #[test]
    fn unconditional_jump_beyond_program_is_rejected() {
        let a = Asm::default();
        a.push(&[1]);
        a.push(&u32::MAX.to_be_bytes());
        a.op(1);
        a.pair(0,0,2);
        rejected(a, "jump|target|boundary|destination");
    }

    #[test]
    fn known_short_stack_operands_are_rejected() {
        for (op, needed) in [(1,5), (2,8), (3,8), (8,8), (0x1e,64)] {
            let a = Asm::default();
            a.push(&vec![0; needed-1]);
            a.op(op);
            rejected(a, "operand|stack|underflow|width|short|jump|return|revert|dup|add");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(32))]

        #[test]
        fn branch_relocation_keeps_backward_edges_and_zero_trip_exits(
            n in 0u128..21, first in any::<[u8; 8]>(), last in any::<[u8; 8]>()
        ) {
            let a = Asm::default();
            let head = a.label();
            let done = a.label();
            a.op(22);
            a.mark(head);
            a.pair(0, 32, 8);
            a.push(&word(0));
            a.op(40);
            a.branch_top(done);
            a.push(&word(1));
            a.op(31);
            a.jump(head);
            a.mark(done);
            a.push(&first);
            a.push(&last);
            a.pair(32, 16, 2);
            let code = a.finish().unwrap();
            boundaries(&code);
            prop_assert_eq!(runtime::execute(&code, n), runtime::Outcome::Returned([first,last].concat()));
        }

        #[test]
        fn position_reads_preserve_the_final_program_offset(
            left in prop::collection::vec(any::<u8>(), 1..48),
            right in prop::collection::vec(any::<u8>(), 1..48)
        ) {
            let a = Asm::default();
            a.push(&left);
            a.push(&right);
            a.op(4);
            a.pair((left.len()+right.len()) as u32, 4, 2);
            let code = a.finish().unwrap();
            boundaries(&code);
            let mut pc = 0;
            while code[pc] == 0 {
                pc += 5 + u32::from_be_bytes(code[pc+1..pc+5].try_into().unwrap()) as usize;
            }
            prop_assert_eq!(code[pc], 4);
            prop_assert_eq!(runtime::execute(&code, 0), runtime::Outcome::Returned((pc as u32).to_be_bytes().to_vec()));
        }

        #[test]
        fn inverse_swaps_preserve_live_bytes_across_unequal_gaps(
            left in any::<[u8;32]>(), right in any::<[u8;32]>(),
            gap in prop::collection::vec(any::<u8>(), 0..65)
        ) {
            let data = [left.to_vec(), gap, right.to_vec()].concat();
            let emit = |count: usize| {
                let a = Asm::default();
                a.push(&data);
                for _ in 0..count { a.pair(0,32,9); }
                a.pair(0,data.len() as u32,2);
                a.finish().unwrap()
            };
            let mut changed = data.clone();
            changed[..32].copy_from_slice(&right);
            changed[data.len()-32..].copy_from_slice(&left);
            prop_assert_eq!(runtime::execute(&emit(1),0), runtime::Outcome::Returned(changed));
            let (actual, gas) = runtime::execute_measured(&emit(2),0,20_000_000);
            let (_, base) = runtime::execute_measured(&emit(0),0,20_000_000);
            prop_assert_eq!(actual, runtime::Outcome::Returned(data));
            prop_assert!(gas <= base, "inverse swaps cost {} vs {}",gas,base);
        }

        #[test]
        fn redundant_copy_and_drop_cannot_increase_run_cost(
            data in prop::collection::vec(any::<u8>(), 1..128),
            index in any::<usize>(), count in 1usize..9,
        ) {
            let start = index % data.len();
            let size = (data.len() - start) as u32;
            let emit = |copies: usize| {
                let a = Asm::default();
                a.push(&data);
                for _ in 0..copies {
                    a.pair(start as u32, size, 8);
                    a.pair(data.len() as u32, size, 10);
                }
                a.pair(0, data.len() as u32, 2);
                a.finish().unwrap()
            };
            let control = emit(0);
            let candidate = emit(count);
            boundaries(&candidate);
            let (actual, gas) = runtime::execute_measured(&candidate, 0, 20_000_000);
            let (expected, base) = runtime::execute_measured(&control, 0, 20_000_000);
            prop_assert_eq!(&actual, &runtime::Outcome::Returned(data));
            prop_assert_eq!(actual, expected);
            prop_assert!(gas <= base, "copy/drop gas {} vs {}", gas, base);
        }

        #[test]
        fn repeated_constant_payloads_preserve_every_byte_and_exit_kind(
            word in any::<[u8;32]>(), count in 2usize..16, revert in any::<bool>(),
        ) {
            let data = word.repeat(count);
            let a = Asm::default();
            for _ in 0..count { a.push(&word); }
            a.pair(0, data.len() as u32, if revert { 3 } else { 2 });
            let code = a.finish().unwrap();
            boundaries(&code);
            prop_assert!(code.len() <= data.len()+5+14, "excess literal headers");
            let expected = if revert { runtime::Outcome::Reverted(data) } else { runtime::Outcome::Returned(data) };
            prop_assert_eq!(runtime::execute(&code, 0), expected);
        }

        #[test]
        fn adjacent_literal_fragments_cost_no_more_than_one_payload(
            fragments in prop::collection::vec(prop::collection::vec(any::<u8>(), 1..48), 2..10)
        ) {
            let data = fragments.concat();
            let emit = |parts: &[Vec<u8>]| {
                let a = Asm::default();
                for part in parts { a.push(part); }
                a.pair(0, data.len() as u32, 2);
                a.finish().unwrap()
            };
            let reference = emit(std::slice::from_ref(&data));
            let candidate = emit(&fragments);
            boundaries(&candidate);
            let expected = runtime::Outcome::Returned(data);
            let (actual, gas) = runtime::execute_measured(&candidate, 0, 20_000_000);
            let (control, budget) = runtime::execute_measured(&reference, 0, 20_000_000);
            prop_assert_eq!(&actual, &expected);
            prop_assert_eq!(&control, &expected);
            prop_assert!(candidate.len() <= reference.len());
            prop_assert!(gas <= budget);
        }

        #[test]
        fn jumping_to_the_next_instruction_costs_no_more_than_fallthrough(
            data in prop::collection::vec(any::<u8>(), 1..65), revert in any::<bool>()
        ) {
            let emit = |jump| {
                let a = Asm::default();
                a.push(&data);
                if jump {
                    let next = a.label();
                    a.jump(next);
                    a.mark(next);
                }
                a.pair(0, data.len() as u32, if revert { 3 } else { 2 });
                a.finish().unwrap()
            };
            let candidate = emit(true);
            let reference = emit(false);
            boundaries(&candidate);
            let expected = if revert { runtime::Outcome::Reverted(data) } else { runtime::Outcome::Returned(data) };
            prop_assert_eq!(runtime::execute(&candidate, 0), expected);
            prop_assert!(candidate.len() <= reference.len());
        }

        #[test]
        fn branch_target_between_literals_preserves_the_entry_offset(
            skipped in prop::collection::vec(any::<u8>(), 1..33),
            payload in prop::collection::vec(any::<u8>(), 1..65)
        ) {
            let a = Asm::default();
            let target = a.label();
            a.jump(target);
            a.push(&skipped);
            a.mark(target);
            a.push(&payload);
            a.pair(0, payload.len() as u32, 2);
            let program = a.finish().unwrap();
            boundaries(&program);
            prop_assert_eq!(runtime::execute(&program, 0), runtime::Outcome::Returned(payload));
        }

        #[test]
        fn unknown_v1_opcode(op in 0x34u8..=255) {
            rejected(tape(&[op]), "opcode|instruction");
        }

        #[test]
        fn incomplete_header(data in prop::collection::vec(any::<u8>(), 0..4)) {
            let mut raw = vec![0];
            raw.extend(data);
            rejected(tape(&raw), "push|header|operand|truncat");
        }

        #[test]
        fn incomplete_data(data in prop::collection::vec(any::<u8>(), 0..128), missing in 1u32..50) {
            let mut raw = vec![0];
            raw.extend((data.len() as u32 + missing).to_be_bytes());
            raw.extend(data);
            rejected(tape(&raw), "push|length|operand|truncat");
        }

        #[test]
        fn jump_into_push_header_or_payload(data in prop::collection::vec(any::<u8>(), 1..128),
            offset in 0usize..256) {
            let a = Asm::default();
            a.push(&data);
            a.push(&[1]);
            let target = (1 + offset % (data.len()+4)) as u32;
            a.push(&target.to_be_bytes());
            a.op(1);
            a.pair(0,0,2);
            rejected(a, "jump|target|boundary|destination");
        }

        #[test]
        fn arbitrary_data_is_opaque_and_relocated_forward_labels_are_valid(
            data in prop::collection::vec(any::<u8>(), 0..128), registers in 0u32..10
        ) {
            let a = Asm::default();
            a.reserve_prefix(registers*32);
            let end = a.label();
            a.jump(end);
            a.push(&data);
            a.mark(end);
            a.pair(0,0,2);
            let bytes = a.finish().unwrap();
            boundaries(&bytes);
            prop_assert_eq!(runtime::observe(&bytes,0).0,runtime::model(&example("",0,false,vec![])));
        }

        #[test]
        fn payload_bytes_never_confuse_control_flow_decoding(
            data in prop::collection::vec(any::<u8>(), 0..100), n in 1u8..8
        ) {
            inspect(&format!("bytes b={};uint i=0;while{{if(i=={n}){{break;}}
            i=i+1;if(i==callvalue()){{revert b;}}}}halt b;", literal(&data)));
        }
    }
}

