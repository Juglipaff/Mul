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
