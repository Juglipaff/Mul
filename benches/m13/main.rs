mod engine;
mod hand;
mod workloads;

use engine::Env;
use workloads::Case;
use ethabi::{Token,encode};
use revm::primitives::{Address,hex};
use serde_json::{Value,json};
use sha3::{Digest,Keccak256};
use std::collections::BTreeMap;
use std::process::Command;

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

fn paired(rows: &BTreeMap<String,Value>) -> Value {
    let mut comparisons = BTreeMap::new();
    for (name,row) in rows {
        let base = match name.split('/').next().unwrap() {
            "unused" | "affine_locals" | "affine_function" | "affine_guarded" | "affine_folded" => "affine".into(),
            "sum_calls" | "recursive" => name.replacen(name.split('/').next().unwrap(),"sum",1),
            "array_update" => name.replacen("array_update","array_literal",1),
            "grow" => name.replacen("grow","array_literal",1),
            _ => continue,
        };
        if let Some(reference) = rows.get(&base) {
            comparisons.insert(name,json!({"relative_to":base,"delta":delta(&row["mul"],&reference["mul"])}));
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
    let filter = std::env::var("M13_FILTER").unwrap_or_default();
    let compiled = Command::new("node").arg(concat!(env!("CARGO_MANIFEST_DIR"),"/benches/m13/compile.cjs"))
        .output().expect("Node.js required for pinned Solidity compiler");
    assert!(compiled.status.success(),"{}",String::from_utf8_lossy(&compiled.stderr));
    let artifacts: Value = serde_json::from_slice(&compiled.stdout).expect("Solidity artifacts");
    let imports = ["Asset","Router","Book"].into_iter()
        .map(|name| (format!("{name}.json"),artifacts[name]["abi"].to_string())).collect();
    let env = Env::new(&artifacts);
    let mut rows = BTreeMap::new();
    eprintln!("{:<23} {:^30} | {:^30} | {:^30} | {:^17}",
        "workload","Mul","handwritten V1","Solidity","Mul tx ratios");
    eprintln!("{:<23} {:>10} {:>10} {:>8} | {:>10} {:>10} {:>8} | {:>10} {:>10} {:>8} | {:>8} {:>8}",
        "","tx gas","exec gas","input B","tx gas","exec gas","input B","tx gas","exec gas","input B","vs hand","vs Sol");
    for case in workloads::all(&env).into_iter().filter(|c| c.name.contains(&filter)) {
        let code = compile(&case,&imports);
        let (native,reference) = env.measure(&case,"Solidity",None);
        let (manual,hand_effects) = env.measure(&case,"hand",Some(&case.hand));
        assert_eq!(hand_effects,reference,"{}: hand effects",case.name);
        let (mul,mul_effects) = env.measure(&case,"Mul",Some(&code));
        assert_eq!(mul_effects,reference,"{}: Mul effects",case.name);
        let row = json!({
            "mul":mul,"hand":manual,"solidity":native,
            "vs_hand":delta(&mul,&manual),"vs_solidity":delta(&mul,&native),
            "value_wei":case.value,"revert":case.revert,"payload_bytes":case.expected.len(),
            "mul_source":case.source,
        });
        report(&case,&row);
        assert!(rows.insert(case.name,row).is_none());
    }
    assert!(!rows.is_empty(),"no workloads matched {filter:?}");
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
    let report = json!({
        "schema":1,"evm":"Cancun","solc":"0.8.36+commit.8a079791","optimizer_runs":200,
        "chain_id":31337,"gas_limit":engine::LIMIT,"filter":filter,
        "deployment":env.deployment,"cases":rows,"count":rows.len(),
        "rankings":rankings,"mul_pairs":paired(&rows),
    });
    println!("{}",serde_json::to_string_pretty(&report).unwrap());
}
