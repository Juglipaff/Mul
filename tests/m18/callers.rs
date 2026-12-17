use super::*;
use mulc::{SourcePolicy, compile_to_file};
use std::{fs, path::Path, process::{Command, Output}};
use tempfile::tempdir;

fn cli(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mulc"))
        .current_dir(root)
        .args(["--import-root", ".", "main.mul", "out.bin"])
        .output().unwrap()
}

fn publish(source: &str, files: &[(&str, &str)]) -> Vec<u8> {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let input = root.join("main.mul");
    let output = root.join("out.bin");
    fs::write(&input, source).unwrap();
    let mut imports = BTreeMap::new();
    for &(name, text) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        imports.insert(name.to_owned(), text.to_owned());
    }
    let analysis = typed(source, &imports);
    let expected = generate_typed(&analysis).unwrap();
    if files.is_empty() { assert_eq!(compile(source).unwrap(), expected); }
    let policy = SourcePolicy {
        import_root: Some(root.to_owned()),
        max_source_files: Some(files.len()+1),
        max_source_bytes: Some((source.len()+files.iter().map(|(_,s)| s.len()).sum::<usize>()) as u64),
    };
    for mode in 0..3 {
        fs::write(&output, b"stale output").unwrap();
        match mode {
            0 => compile_to_file(&input, &output).unwrap(),
            1 => policy.compile_to_file(&input, &output).unwrap(),
            _ => {
                let run = cli(root);
                assert!(run.status.success(), "{run:?}");
                assert!(run.stdout.is_empty() && run.stderr.is_empty(), "{run:?}");
            }
        }
        assert_eq!(fs::read(&output).unwrap(), expected, "publication mode {mode}");
    }
    drop(dir);
    assert_eq!(generate_typed(&analysis).unwrap(), expected);
    expected
}

#[test]
fn cli_and_library_share_transitive_import_and_abi_resolution() {
    let source = "import m from 'lib/run.mul';halt m.pack(callvalue());";
    let module = "import t from '../token.json';export fn pack(uint n)->bytes{
        return t.transfer(address,uint256).encode(caller(),n);}";
    let abi = r#"[{"type":"function","name":"transfer","stateMutability":"nonpayable",
        "inputs":[{"name":"to","type":"address"},
        {"name":"amount","type":"uint256"}],"outputs":[{"name":"ok","type":"bool"}]}]"#;
    let code = publish(source, &[("lib/run.mul", module), ("token.json", abi)]);
    for n in [0, 1, 255, u128::MAX] {
        let data = [vec![0xa9,0x05,0x9c,0xbb], vec![0;12], runtime::USER.to_vec(), word(n)].concat();
        assert_eq!(execute(&code,n), Returned(frame(&data)));
    }
}

#[test]
fn failures_preserve_published_output_and_allow_retry() {
    let dir = tempdir().unwrap();
    let input = dir.path().join("main.mul");
    let output = dir.path().join("out.bin");
    let policy = SourcePolicy { import_root: Some(dir.path().into()), ..Default::default() };
    let good = "halt callvalue()+1;";
    fs::write(&input, good).unwrap();
    policy.compile_to_file(&input, &output).unwrap();
    let previous = fs::read(&output).unwrap();
    for (bad, cause) in [
        ("halt @;", "unexpected token"),
        ("halt (1+);", "main.mul:1:"),
        ("halt missing;", "UnknownName"),
        ("uint[134217728] a=(uint256[134217728]).decode(bytes(callvalue()));halt a[0];", "ABI"),
    ] {
        fs::write(&input, bad).unwrap();
        let err = compile(bad).unwrap_err();
        let published = policy.compile_to_file(&input, &output).unwrap_err();
        let run = cli(dir.path());
        assert_eq!(fs::read(&output).unwrap(), previous);
        assert!(run.status.code().is_some() && !run.status.success());
        for msg in [format!("{err:#}"), format!("{published:#}"),
            String::from_utf8(run.stderr).unwrap()] {
            assert!(msg.contains(cause) && msg.contains("main.mul"), "{msg}");
            assert!(!msg.contains("panicked"), "{msg}");
        }
    }
    fs::write(&input, "revert callvalue();").unwrap();
    assert!(cli(dir.path()).status.success());
    assert_eq!(execute(&fs::read(output).unwrap(), 8), Reverted(word(8)));
}

#[test]
fn concurrent_emissions_keep_analysis_and_results_independent() {
    let source = "import m from 'm.mul';halt m.f(callvalue());";
    let programs: Vec<_> = (1..=4u128).map(|k| {
        let library = format!("export fn f(uint x)->uint{{return x*{k}+1;}}");
        let a = typed(source, &BTreeMap::from([("m.mul".into(), library)]));
        let bytes = generate_typed(&a).unwrap();
        (a, bytes, k)
    }).collect();
    std::thread::scope(|scope| {
        for (analysis, expected, k) in &programs {
            for n in [0, 3, 257] {
                scope.spawn(move || {
                    let bytes = generate_typed(analysis).unwrap();
                    assert_eq!(&bytes, expected);
                    assert_eq!(execute(&bytes, n), Returned(word(n * *k + 1)));
                });
            }
        }
    });
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn all_public_callers_preserve_generated_branches(data in payloads(), n in 0u128..40) {
        let src = format!("// μ\r\nbytes b={};if(callvalue()>=len(b)){{revert b;}}
            halt slice(b,callvalue(),len(b)-callvalue());",literal(&data));
        let code = publish(&src, &[]);
        let expected = if n as usize >= data.len() { Reverted(frame(&data)) }
            else { Returned(frame(&data[n as usize..])) };
        prop_assert_eq!(execute(&code,n), expected);
    }
}
