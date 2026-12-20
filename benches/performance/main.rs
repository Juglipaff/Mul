mod engine;
mod hand {
    include!("hand.rs");
    include!("runtime_hand.rs");
    include!("scalar_reference.rs");
    include!("layout_reference.rs");
    include!("consumer_reference.rs");
    include!("composite_reference.rs");
}
mod records;
mod record_layouts;
mod consumer_controls;
mod composite_controls;
mod scalar_controls;
mod workloads;

use engine::Env;
use workloads::Case;
use ethabi::{Token,encode};
use revm::primitives::{Address,hex};
use serde_json::{Value,json};
use sha3::{Digest,Keccak256};
use std::collections::BTreeMap;

const FUNDS: u128 = 100_001;
const RESERVE_IN: u128 = 1_000_000;
const RESERVE_OUT: u128 = 2_000_000;

fn num(n: u128) -> Token {
    Token::Uint(n.into())
}

fn word(n: u128) -> Vec<u8> {
    encode(&[num(n)])
}

fn address(a: Address) -> Token {
    Token::Address(ethabi::Address::from_slice(a.as_slice()))
}

fn selector(signature: &str) -> Vec<u8> {
    Keccak256::digest(signature.as_bytes())[..4].to_vec()
}

fn abi(signature: &str, args: &[Token]) -> Vec<u8> {
    [selector(signature),encode(args)].concat()
}

fn compile(case: &Case, imports: &BTreeMap<String,String>) -> Vec<u8> {
    use mulc::{lexer::lex,parser::parse,sema::analyze,codegen::generate_typed};
    let source = &case.source;
    let tokens = lex(source).unwrap_or_else(|e| panic!("{}: {e}",case.name));
    let program = parse(&tokens,source.len()).unwrap_or_else(|e| panic!("{}: {e}\n{source}",case.name));
    let typed = analyze(&program,"main.mul",imports).unwrap_or_else(|e| panic!("{}: {e}\n{source}",case.name));
    generate_typed(&typed).unwrap_or_else(|e| panic!("{}: {e:#}",case.name))
}

fn delta(lhs: &Value, rhs: &Value) -> Value {
    let mut diff = serde_json::Map::new();
    for key in ["tx_gas","execution_gas","calldata_gas","calldata_bytes","refund","steps","peak_frame_bytes"] {
        diff.insert(key.into(),json!(lhs[key].as_i64().unwrap()-rhs[key].as_i64().unwrap()));
    }
    for key in ["copied_bytes", "dup_count", "root_mcopy_bytes"] {
        if let (Some(a),Some(b)) = (lhs[key].as_i64(),rhs[key].as_i64()) {
            diff.insert(key.into(), json!(a-b));
        }
    }
    if let (Some(a),Some(b)) = (lhs["program"]["bytes"].as_i64(),rhs["program"]["bytes"].as_i64()) {
        diff.insert("program_bytes".into(),json!(a-b));
    }
    for key in ["tx_gas","execution_gas"] {
        let denominator = rhs[key].as_f64().unwrap();
        if denominator>0.0 {
            diff.insert(format!("{key}_ratio"),json!(lhs[key].as_f64().unwrap()/denominator));
        }
    }
    Value::Object(diff)
}

fn catalog(env: &Env) -> (Vec<Case>, BTreeMap<String, String>) {
    let mut cases = workloads::all(env);
    let mut controls = BTreeMap::new();
    for (case, control) in records::cases(env) {
        if let Some(base) = control {
            controls.insert(case.name.clone(), base);
        }
        cases.push(case);
    }
    (cases, controls)
}

struct Comparison {
    name: String,
    source: String,
    control: String,
    value: u128,
    expected: Vec<u8>,
    calls: usize,
    revert: bool,
}

fn comparisons(env: &Env) -> Vec<Comparison> {
    let mut pairs = scalar_controls::cases();
    pairs.extend(scalar_controls::checked_inputs(env));
    pairs.extend(record_layouts::cases(env));
    pairs.extend(composite_controls::cases(env));
    pairs.extend(consumer_controls::cases(env));
    pairs
}

fn transfer_stats(code: &[u8]) -> Value {
    let mut pc = 0;
    let mut previous: Option<&[u8]> = None;
    let mut words = std::collections::BTreeSet::new();
    let (mut adjacent, mut repeated, mut jumps, mut fallthrough) = (0, 0, 0, 0);
    while pc < code.len() {
        let op = code[pc];
        pc += 1;
        if op == 0 {
            let len = u32::from_be_bytes(code[pc..pc+4].try_into().unwrap()) as usize;
            pc += 4;
            let data = &code[pc..pc+len];
            pc += len;
            if previous.is_some() { adjacent += 1; }
            if len == 32 && !words.insert(data) { repeated += 1; }
            previous = Some(data);
        } else {
            if op == 1 {
                jumps += 1;
                if let Some(data) = previous && data.len() >= 4 {
                    let target = u32::from_be_bytes(data[data.len()-4..].try_into().unwrap());
                    if target as usize == pc { fallthrough += 1; }
                }
            }
            previous = None;
        }
    }
    json!({"adjacent_pushes":adjacent,"repeated_words":repeated,"jumps":jumps,
           "fallthrough_jumps":fallthrough})
}

fn reference_programs(env: &Env, pair: &Comparison) -> (Vec<u8>, Vec<u8>, bool, &'static str) {
    let name = pair.name.as_str();
    if name.starts_with("scalar_path/") {
        return (hand::scalar("affine"), selector("affine()"), false, "affine");
    }
    if name.starts_with("discard/") {
        return (hand::scalar("identity"), selector("identity()"), false, "identity");
    }
    if name.starts_with("reduction/recursive/") {
        return (hand::counted(env,"sum"), selector("sum()"), false, "iterative sum");
    }
    if name.starts_with("reduction/rotation/") {
        return (hand::counted(env,"fibonacci"), selector("fibonacci()"), false, "iterative Fibonacci");
    }
    if name.starts_with("retention/") {
        let pool = records::pool();
        let code = hand::scratch(&pool, pair.value as u8 as u32, (pair.value >> 8) as u8 as u32,
                                  (pair.value >> 16) as u32, false);
        let native = abi("scratch(bytes,bool)", &[Token::Bytes(pool),Token::Bool(false)]);
        return (code, native, false, "unrolled V1 scratch");
    }
    let (code, input) = hand::scalar_reference(env, pair)
        .or_else(|| hand::layout_reference(pair))
        .or_else(|| hand::consumer_reference(env, pair))
        .or_else(|| hand::composite_reference(env, pair))
        .unwrap_or_else(|| panic!("missing references for {name}"));
    let description = if name.starts_with("helper/") { "shared V1 subroutine and Solidity internal helper" }
        else if name.starts_with("response/probe/") { "fixed reply fixture, deployment included" }
        else if name.starts_with("layout/") || name.starts_with("runtime_frame/") { "shape-specialized V1" }
        else if name.starts_with("lifetime/") { "unrolled V1" }
        else { "equivalent workload" };
    (code, input, true, description)
}

fn compare_programs(
    env: &Env,
    imports: &BTreeMap<String, String>,
    pairs: &[Comparison],
    filter: &str,
) -> BTreeMap<String, Value> {
    static EXTRA: std::sync::OnceLock<Env> = std::sync::OnceLock::new();
    let mut programs = BTreeMap::new();
    let mut rows = BTreeMap::new();
    for pair in pairs.iter().filter(|p| p.name.contains(filter)) {
        let mut measure = |label: &str, source: &str| {
            let case = Case {
                name: pair.name.clone(), source: source.into(), value: pair.value,
                expected: pair.expected.clone(), calls: pair.calls, revert: pair.revert,
                hand: vec![], native: vec![],
            };
            let code = programs.entry(case.source.clone()).or_insert_with(|| compile(&case, imports));
            let (mut metrics, effects) = env.measure(&case, label, Some(code.as_slice()));
            metrics["program"]["transfers"] = transfer_stats(code);
            (metrics, effects)
        };
        let (actual, effects) = measure("candidate", &pair.source);
        let (base, expected) = measure("control", &pair.control);
        assert_eq!(effects, expected, "{}: mismatched effects", pair.name);
        let mut row = json!({
            "candidate":actual, "control":base, "delta":delta(&actual,&base),
            "source":pair.source, "control_source":pair.control,
            "value_wei":pair.value, "revert":pair.revert, "payload_bytes":pair.expected.len(),
        });
        let (hand, native, comparison_runner, description) = reference_programs(env, pair);
        let reference = Case {
            name: pair.name.clone(), source: String::new(), value: pair.value,
            expected: pair.expected.clone(), calls: pair.calls, revert: pair.revert, hand, native,
        };
        let native_env = if comparison_runner {
            EXTRA.get_or_init(|| {
                let artifacts = engine::solidity::compile("benches/performance/compile-comparisons.cjs", &["Runner"]);
                Env::from_artifacts(&artifacts).0
            })
        } else {
            env
        };
        assert_eq!(native_env.executor, env.executor);
        row["reference"] = json!(description);
        row["runner"] = json!(if comparison_runner { "comparison" } else { "original" });
        for (key, target, code) in [("hand", env, Some(reference.hand.as_slice())), ("solidity", native_env, None)] {
            let (mut metrics, observed) = target.measure(&reference, key, code);
            assert_eq!(observed, effects, "{}: {key} effects", pair.name);
            if let Some(program) = code { metrics["program"]["transfers"] = transfer_stats(program); }
            row[format!("vs_{key}")] = delta(&actual, &metrics);
            row[key] = metrics;
        }
        let runtime_reference = hand::runtime_layout_reference(pair)
            .or_else(|| pair.name.starts_with("runtime_frame/").then(hand::variable_entries));
        if let Some(code) = runtime_reference {
            let (mut runtime, observed) = env.measure(&reference, "runtime hand", Some(&code));
            assert_eq!(observed, effects, "{}: runtime V1 effects", pair.name);
            runtime["program"]["transfers"] = transfer_stats(&code);
            row["vs_hand_runtime"] = delta(&actual, &runtime);
            row["hand_runtime"] = runtime;
        }
        assert!(rows.insert(pair.name.clone(), row).is_none(), "duplicate comparison {}", pair.name);
    }
    rows
}

fn paired(rows: &BTreeMap<String,Value>, controls: &BTreeMap<String,String>, implementation: &str) -> Value {
    let mut comparisons = BTreeMap::new();
    for (name,row) in rows {
        let base = match name.split('/').next().unwrap() {
            "unused" | "affine_locals" | "affine_function" | "affine_guarded" | "affine_folded" => "affine".into(),
            "sum_calls" | "recursive" => name.replacen(name.split('/').next().unwrap(),"sum",1),
            "array_update" => name.replacen("array_update","array_literal",1),
            "grow" => name.replacen("grow","array_literal",1),
            _ => match controls.get(name) {
                Some(base) => base.clone(),
                None => continue,
            },
        };
        if let Some(reference) = rows.get(&base) {
            comparisons.insert(name,json!({"relative_to":base,"delta":delta(&row[implementation],&reference[implementation])}));
        }
    }
    json!(comparisons)
}

fn ranking(rows: &BTreeMap<String,Value>, key: &str, metric: &str) -> Vec<Value> {
    let mut list: Vec<_> = rows.iter().map(|(name,row)| {
        (name,row[key][metric].as_i64().unwrap())
    }).collect();
    list.sort_by_key(|(_,value)| std::cmp::Reverse(*value));
    list.into_iter().map(|(name,value)| json!({"case":name,"excess":value})).collect()
}

fn report(case: &Case, result: &Value) {
    eprint!("{:<23}",case.name);
    for label in ["mul","hand","solidity"] {
        let m = &result[label];
        eprint!(" {:>10} {:>10} {:>8} |",m["tx_gas"].as_u64().unwrap(),
            m["execution_gas"].as_u64().unwrap(),m["calldata_bytes"].as_u64().unwrap());
    }
    eprintln!(" {:>7.2}x {:>7.2}x",result["vs_hand"]["tx_gas_ratio"].as_f64().unwrap(),
        result["vs_solidity"]["tx_gas_ratio"].as_f64().unwrap());
}

fn main() {
    let filter = std::env::var("MUL_BENCH_FILTER").unwrap_or_default();
    let (env, imports, deployment) = Env::fixture();
    let mut rows = BTreeMap::new();
    eprintln!("{:<23} {:^30} | {:^30} | {:^30} | {:^17}",
        "workload","Mul","handwritten V1","Solidity","Mul tx ratios");
    eprintln!("{:<23} {:>10} {:>10} {:>8} | {:>10} {:>10} {:>8} | {:>10} {:>10} {:>8} | {:>8} {:>8}",
        "","tx gas","exec gas","input B","tx gas","exec gas","input B","tx gas","exec gas","input B","vs hand","vs Sol");
    let (cases, controls) = catalog(&env);
    for case in cases.into_iter().filter(|c| c.name.contains(&filter)) {
        let code = compile(&case,&imports);
        let (native,reference) = env.measure(&case,"Solidity",None);
        let (manual,hand_effects) = env.measure(&case,"hand",Some(&case.hand));
        assert_eq!(hand_effects,reference,"{}: hand effects",case.name);
        let (mul,mul_effects) = env.measure(&case,"Mul",Some(&code));
        assert_eq!(mul_effects,reference,"{}: Mul effects",case.name);
        let mut row = json!({
            "mul":mul,"hand":manual,"solidity":native,
            "vs_hand":delta(&mul,&manual),"vs_solidity":delta(&mul,&native),
            "value_wei":case.value,"revert":case.revert,"payload_bytes":case.expected.len(),
            "mul_source":case.source,
        });
        if case.name.starts_with("growth/") {
            let code = hand::runtime_growth(&records::pool(), case.name.starts_with("growth/echo"));
            let (runtime, effects) = env.measure(&case, "runtime hand", Some(&code));
            assert_eq!(effects, reference, "{}: runtime hand effects", case.name);
            row["hand_runtime"] = runtime;
        }
        report(&case,&row);
        assert!(rows.insert(case.name,row).is_none());
    }
    let comparisons = compare_programs(&env, &imports, &comparisons(&env), &filter);
    assert!(!rows.is_empty() || !comparisons.is_empty(),"no workloads matched {filter:?}");
    eprintln!("{} three-way workloads and {} paired workloads", rows.len(), comparisons.len());
    let mut rankings = BTreeMap::new();
    for key in ["vs_hand","vs_solidity"] {
        for metric in ["tx_gas","execution_gas","calldata_gas","peak_frame_bytes","steps"] {
            let order = ranking(&rows,key,metric);
            if metric=="tx_gas" {
                eprintln!("Largest transaction gas deltas {key}");
                for item in order.iter().take(5) {
                    eprintln!("  {:<23} {:+}",item["case"].as_str().unwrap(),item["excess"].as_i64().unwrap());
                }
            }
            rankings.insert(format!("{key}_{metric}"),order);
        }
    }
    let mut serialization = BTreeMap::new();
    for (name, row) in &rows {
        if !name.starts_with("growth/") || !name.contains("/return/") { continue; }
        let base = name.replace("/return/", "/length/");
        let Some(control) = rows.get(&base) else { continue };
        let mut comparison = json!({"relative_to":base});
        for key in ["mul", "hand", "hand_runtime", "solidity"] {
            comparison[key] = delta(&row[key], &control[key]);
        }
        serialization.insert(name, comparison);
    }
    let report = json!({
        "growth_serialization":serialization,
        "comparisons":comparisons,"comparison_count":comparisons.len(),
        "schema":1,"evm":"Cancun","solc":"0.8.36+commit.8a079791","optimizer_runs":200,
        "chain_id":31337,"gas_limit":engine::LIMIT,"filter":filter,
        "deployment":deployment,"cases":rows,"count":rows.len(),
        "rankings":rankings,"mul_pairs":paired(&rows,&controls,"mul"),
        "hand_pairs":paired(&rows,&controls,"hand"),"solidity_pairs":paired(&rows,&controls,"solidity"),
    });
    println!("{}",serde_json::to_string_pretty(&report).unwrap());
}
