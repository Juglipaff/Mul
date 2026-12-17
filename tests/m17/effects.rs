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
    campaign("m17-transitive", (0u64..7).prop_map(|n| {
        ticks("fn visit(uint n)->uint{if(n==0){return 0;}uint unused=tick();
            return visit(n-1);}fn wrap(uint n)->uint{return visit(n);}
            uint dead=wrap(callvalue());halt tick();", n, n as usize+1, false, word(n as u128+1))
    }));
}

#[test]
fn dead_short_circuit_results_retain_exactly_taken_effects() {
    campaign("m17-lazy", (any::<bool>(), any::<bool>(), any::<bool>())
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
    campaign("m17-balance", (1u64..10, 0usize..4).prop_map(|(amount, kind)| {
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
    campaign("m17-escape-response", (prop::collection::vec(any::<u8>(), 0..70),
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
