use super::*;
use mulc::{codegen::generate_typed, sema::{Analysis, SemanticType}};
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn emit(analysis: &Analysis) -> Vec<u8> {
    let generate: fn(&Analysis) -> anyhow::Result<Vec<u8>> = generate_typed;
    let code = generate(analysis).expect("generate from complete analysis");
    assert!(!code.is_empty());
    code
}

fn standalone(source: &str) -> Vec<u8> {
    let analysis = support::checked(source, &[]);
    let code = emit(&analysis);
    assert_eq!(code, mulc::compile(source).unwrap(), "{source}");
    assert_eq!(code, emit(&analysis), "second emission changed bytes");
    code
}

fn published(source: &str, imports: &[(&str, &str)]) -> Vec<u8> {
    let analysis = support::checked(source, imports);
    let code = emit(&analysis);
    let dir = tempdir().unwrap();
    let input = dir.path().join("main.mul");
    let output = dir.path().join("out.bin");
    fs::write(&input, source).unwrap();
    for (name, text) in imports {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    mulc::compile_to_file(&input, &output).unwrap();
    assert_eq!(code, fs::read(output).unwrap(), "published bytes differ");
    drop(dir);
    assert_eq!(code, emit(&analysis), "generation required original files");
    code
}

#[test]
fn legacy_client_must_fail_to_import_four_argument_generator() {
    let client = tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = format!(r#"[package]
name = "mulc-legacy-client"
version = "0.0.0"
edition = "2024"

[dependencies]
mulc = {{ path = {:?} }}
"#, root);
    fs::write(client.path().join("Cargo.toml"), manifest).unwrap();
    fs::copy(root.join("Cargo.lock"), client.path().join("Cargo.lock")).unwrap();
    fs::create_dir(client.path().join("src")).unwrap();
    fs::write(client.path().join("src/main.rs"), include_str!("legacy_client.rs")).unwrap();
    let result = Command::new(env!("CARGO"))
        .args(["run", "--offline", "--quiet", "--message-format=json"])
        .current_dir(client.path())
        .env("CARGO_TARGET_DIR", client.path().join("target"))
        .output().expect("launch isolated Rust API consumer");
    assert!(!result.status.success(),
        "legacy and typed outputs agree, but mulc::codegen::generate is still public");
    let stdout = String::from_utf8_lossy(&result.stdout);
    let messages: Vec<serde_json::Value> = stdout.lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|m| m["reason"] == "compiler-message" && m["message"]["level"] == "error")
        .collect();
    assert!(!messages.is_empty(), "client failed without Rust diagnostics: {}",
        String::from_utf8_lossy(&result.stderr));
    for message in messages {
        let error = &message["message"];
        assert!(matches!(error["code"]["code"].as_str(), Some("E0432" | "E0603")),
            "unrelated consumer error: {error}");
        assert!(error["spans"].as_array().unwrap().iter().any(|span|
            span["is_primary"] == true && span["file_name"] == "src/main.rs"
                && span["text"][0]["text"] == "use mulc::codegen::generate;"),
            "unexpected API failure: {error}");
    }
}

#[test]
fn empty_source_is_distinct_from_missing_analysis() {
    let code = standalone("");
    assert_eq!(execute(&code, 0), Returned(vec![]));
    let missing = Analysis::default();
    let first = generate_typed(&missing).unwrap_err().to_string();
    assert!(first.to_lowercase().contains("analy"), "{first}");
    assert_eq!(generate_typed(&missing).unwrap_err().to_string(), first);
}

#[test]
fn imported_module_analysis_is_not_an_entry_program() {
    let root = support::checked("import m from 'lib.mul';halt m.answer();",
        &[("lib.mul", "export fn answer()->uint{return 17;}halt 99;")]);
    let child = &root.imports["lib.mul"];
    let error = generate_typed(child).unwrap_err().to_string();
    assert!(error.to_lowercase().contains("analy"), "{error}");
    assert_eq!(execute(&emit(&root), 0), Returned(word(17)));
}

#[test]
fn oversized_abi_layout_preserves_cause_and_existing_output() {
    let source = "uint[134217728] xs=(uint256[134217728]).decode(bytes(callvalue()));halt xs[0];";
    let analysis = support::checked(source, &[]);
    let error = generate_typed(&analysis).unwrap_err();
    let cause = error.root_cause().to_string();
    assert!(cause.contains("ABI"), "{error:#}");
    assert_eq!(mulc::compile(source).unwrap_err().root_cause().to_string(), cause);
    let dir = tempdir().unwrap();
    let input = dir.path().join("order.mul");
    let output = dir.path().join("order.bin");
    fs::write(&input, source).unwrap();
    fs::write(&output, b"previous").unwrap();
    let published = mulc::compile_to_file(&input, &output).unwrap_err();
    assert_eq!(published.root_cause().to_string(), cause);
    assert!(format!("{published:#}").contains("order.mul"));
    assert_eq!(fs::read(output).unwrap(), b"previous");
    assert_eq!(generate_typed(&analysis).unwrap_err().root_cause().to_string(), cause);
}

#[test]
fn emission_preserves_public_type_and_constant_queries() {
    let source = "uint n=2+3;halt n*callvalue();";
    let analysis = support::checked(source, &[]);
    let start = source.find("2+3").unwrap();
    let span = start..start+3;
    for _ in 0..2 {
        assert_eq!(analysis.type_at(span.clone()), Some(&SemanticType::Uint));
        assert_eq!(analysis.constant_bytes(span.clone()), Some(word(5).as_slice()));
        assert_eq!(execute(&emit(&analysis), 7), Returned(word(35)));
    }
}

#[test]
fn generated_buffers_are_independently_owned() {
    let analysis = support::checked("halt callvalue()+3;", &[]);
    let mut previous = emit(&analysis);
    let expected = previous.clone();
    previous.fill(0xff);
    assert_eq!(emit(&analysis), expected);
    drop(analysis);
    assert_eq!(execute(&expected, 8), Returned(word(11)));
}

#[test]
fn aliased_transitive_imports_keep_nominal_identity_after_publication() {
    let code = published("import a from 'lib/a.mul';import t from 'types.mul';
        t.Box x=a.make(callvalue());halt x.n;", &[
        ("lib/a.mul", "import t from '../types.mul';export fn make(uint x)->t.Box{return t.Box(x+1);}"),
        ("types.mul", "export struct Box {uint n;}"),
    ]);
    assert_eq!(execute(&code, 19), Returned(word(20)));
}

#[test]
fn imported_abi_keeps_selector_and_narrowing_check() {
    let api = r#"[{"type":"function","name":"read","stateMutability":"view",
        "inputs":[{"type":"uint8"}],"outputs":[]}]"#;
    let code = published("import api from 'api.json';halt api.read(uint8).encode(callvalue());",
        &[("api.json", api)]);
    let selector = ethabi::short_signature("read", &[ethabi::ParamType::Uint(8)]);
    assert_eq!(execute(&code, 255), returned_bytes(&[selector.to_vec(), word(255)].concat()));
    assert_eq!(execute(&code, 256), Reverted(vec![]));
}

#[test]
fn effectful_calls_keep_order_and_exact_revert_payload() {
    let source = format!("(bool ok,bytes a)=call({},0,0x);
        (bool done,bytes b)=call({},0,0x);
        if(!ok||!done){{revert;}}if(callvalue()==0){{revert 'zero';}}halt uint(a)*10+uint(b);",
        literal(&runtime::COUNTER), literal(&runtime::COUNTER));
    let code = standalone(&source);
    assert_eq!(execute(&code, 0), Reverted([4u32.to_le_bytes().as_slice(), b"zero"].concat()));
    assert_eq!(execute(&code, 1), Returned(word(12)));
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 32, failure_persistence: None, ..Default::default() })]

    #[test]
    fn generated_arithmetic_preserves_model_and_exact_bytes(
        seed in any::<u32>(), ops in prop::collection::vec((any::<bool>(), 1u8..16), 1..10)
    ) {
        let mut expected = u128::from(seed);
        let mut source = String::from("uint x=callvalue();");
        for (multiply, value) in ops {
            if multiply {
                source.push_str(&format!("x=x*{value};"));
                expected *= u128::from(value);
            } else {
                source.push_str(&format!("x=x+{value};"));
                expected += u128::from(value);
            }
        }
        source.push_str("halt x;");
        let code = standalone(&source);
        prop_assert_eq!(execute(&code, seed.into()), Returned(word(expected)));
    }

    #[test]
    fn literal_payloads_keep_framing_and_exit_kind(
        data in prop::collection::vec(any::<u8>(), 0..97), revert in any::<bool>()
    ) {
        let op = if revert { "revert" } else { "halt" };
        let code = standalone(&format!("bytes data={};{op} data;", literal(&data)));
        let mut payload = (data.len() as u32).to_le_bytes().to_vec();
        payload.extend(data);
        let expected = if revert { Reverted(payload) } else { Returned(payload) };
        prop_assert_eq!(execute(&code, 0), expected);
    }

    #[test]
    fn interleaved_import_graphs_remain_independent(
        first in 0u16..1000, delta in 1u16..1000, input in any::<u16>()
    ) {
        let source = "import m from 'lib.mul';halt m.run(callvalue());";
        let graph = |n| {
            let lib = format!("export fn run(uint x)->uint{{return x+{n};}}");
            support::checked(source, &[("lib.mul", &lib)])
        };
        let a = graph(first);
        let b = graph(first + delta);
        let original = emit(&a);
        let expected = u128::from(input) + u128::from(first);
        prop_assert_eq!(execute(&emit(&b), input.into()), Returned(word(expected + u128::from(delta))));
        prop_assert_eq!(execute(&original, input.into()), Returned(word(expected)));
        prop_assert_eq!(emit(&a), original);
    }

    #[test]
    fn generated_fixed_array_bounds_preserve_exact_traps(
        values in prop::collection::vec(any::<u16>(), 1..9), index in 0usize..10
    ) {
        let items = values.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
        let code = standalone(&format!("uint[{}] a=[{items}];halt a[callvalue()];", values.len()));
        let expected = values.get(index).map_or_else(|| Reverted(vec![]), |n| Returned(word((*n).into())));
        prop_assert_eq!(execute(&code, index as u128), expected);
    }
}
