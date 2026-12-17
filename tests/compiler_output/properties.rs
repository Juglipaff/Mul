use super::*;
use proptest::prelude::*;

fn name() -> impl Strategy<Value = String> {
    "_[A-Za-z][a-zA-Z0-9_]{0,14}"
}

fn payload() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        prop::collection::vec(any::<u8>(),0..128),
        prop::sample::select(vec![0usize,1,19,20,21,31,32,33,63,64,65,255,256])
            .prop_flat_map(|n| prop::collection::vec(any::<u8>(),n)),
    ]
}

fn expression() -> impl Strategy<Value = (String,u128)> {
    (0u16..=1000).prop_map(|n| (n.to_string(),u128::from(n)))
        .prop_recursive(4,32,2,|child| {
            (child.clone(),child,prop::sample::select(vec!["+","^","&","|"]))
                .prop_map(|((a,x),(b,y),op)| {
                    let expected = match op {
                        "+" => x+y,
                        "^" => x^y,
                        "&" => x&y,
                        "|" => x|y,
                        _ => unreachable!(),
                    };
                    (format!("({a}{op}{b})"),expected)
                })
        })
}

fn invalid_program() -> impl Strategy<Value = String> {
    (name(),any::<u32>(),0u8..7).prop_map(|(id,n,case)| {
        let statement = format!("uint {id}={n};");
        let bad = match case {
            0 => "halt @;".to_string(),
            1 => format!("halt ({id};"),
            2 => format!("halt {id}+;"),
            3 => format!("{id}=false;"),
            4 => format!("halt {id}_missing;"),
            5 => format!("uint {id}=0;"),
            _ => "return;".to_string(),
        };
        format!("{statement}\n{bad}")
    })
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 64,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn arbitrary_utf8_never_panics_or_silently_returns_empty_output(
        chars in prop::collection::vec(any::<char>(),0..128)
    ) {
        let source: String = chars.into_iter().collect();
        match mulc::compile(&source) {
            Ok(code) => prop_assert!(!code.is_empty()),
            Err(error) => prop_assert!(!error.to_string().trim().is_empty()),
        }
    }

    #[test]
    fn arithmetic_survives_both_public_entry_points((expr,n) in expression(), value in any::<u32>()) {
        let source = format!("halt callvalue()+{expr};");
        check_program(&source,value.into(),Returned(word(u128::from(value)+n)));
    }

    #[test]
    fn emitted_program_preserves_arbitrary_bytes(raw in payload()) {
        let source = format!("bytes b=0x{}; halt b;",revm::primitives::hex::encode(&raw));
        check_program(&source,0,Returned(bytes(&raw)));
    }

    #[test]
    fn arbitrary_revert_payloads_are_successful_compilations(raw in payload()) {
        let source = format!("bytes b=0x{}; revert b;",revm::primitives::hex::encode(&raw));
        check_program(&source,0,Reverted(bytes(&raw)));
    }

    #[test]
    fn unicode_literal_is_encoded_as_utf8(text in "[^'\r\n]{0,40}") {
        let source = format!("halt '{text}';");
        let code = library(&source);
        prop_assert_eq!(execute(&code,0),Returned(bytes(text.as_bytes())));
    }

    #[test]
    fn source_trivia_does_not_affect_output(
        (expr,_) in expression(), sep in prop::sample::select(vec!["  ","\t","\n","\r\n"," /* λ */ "," // λ\n"])
    ) {
        let plain = format!("halt {expr};");
        let alternate = format!("{sep}halt{sep}{expr}{sep};{sep}");
        prop_assert_eq!(library(&plain),library(&alternate));
    }

    #[test]
    fn source_bom_and_newline_variants_are_equivalent(n in any::<u64>()) {
        let source = format!("// λ\nhalt {n};\n");
        let alternate = format!("\u{feff}// λ\r\nhalt {n};\r\n");
        prop_assert_eq!(library(&source),library(&alternate));
    }

    #[test]
    fn deterministic_after_interleaved_success_and_failure((expr,_) in expression(), bad in invalid_program()) {
        let source = format!("halt {expr};");
        let first = library(&source);
        prop_assert!(mulc::compile(&bad).is_err());
        library("revert 'other';");
        prop_assert_eq!(first,library(&source));
    }

    #[test]
    fn renaming_bindings_preserves_observable_result(id in name(), n in any::<u16>()) {
        let source = format!("uint {id}=callvalue(); halt {id}*2+1;");
        let expected = word(u128::from(n)*2+1);
        prop_assert_eq!(execute(&library(&source),n.into()),Returned(expected));
    }

    #[test]
    fn same_program_branches_at_execution_time(limit in 1u16..500, delta in 1u16..500) {
        let source = format!("if(callvalue()<{limit}){{revert callvalue();}} halt callvalue()+{delta};");
        let program = library(&source);
        let n = u128::from(limit);
        prop_assert_eq!(execute(&program,n-1),Reverted(word(n-1)));
        prop_assert_eq!(execute(&program,n),Returned(word(n+u128::from(delta))));
    }

    #[test]
    fn invalid_programs_produce_deterministic_errors(source in invalid_program()) {
        let first = mulc::compile(&source).unwrap_err().to_string();
        let second = mulc::compile(&source).unwrap_err().to_string();
        prop_assert!(!first.trim().is_empty());
        prop_assert_eq!(first,second);
    }

    #[test]
    fn invalid_cli_input_neither_creates_nor_truncates(source in invalid_program(), previous in payload()) {
        let dir = Workspace::new();
        write(&dir,"bad.mul",&source);
        write(&dir,"old.bin",&previous);
        failure(&dir,"bad.mul","new.bin");
        failure(&dir,"bad.mul","old.bin");
        prop_assert!(!dir.0.join("new.bin").try_exists().unwrap());
        prop_assert_eq!(fs::read(dir.0.join("old.bin")).unwrap(),previous);
        prop_assert_eq!(fs::read_to_string(dir.0.join("bad.mul")).unwrap(),source);
    }

    #[test]
    fn replacement_output_has_exact_length_and_content(
        previous in prop::collection::vec(any::<u8>(),0..4096), n in any::<u64>()
    ) {
        let dir = Workspace::new();
        let source = format!("halt {n};");
        write(&dir,"in.mul",&source);
        write(&dir,"out.bin",previous);
        let code = compile_file(&dir,"in.mul","out.bin");
        prop_assert_eq!(&code,&library(&source));
        prop_assert_eq!(execute(&code,0),Returned(word(n.into())));
    }

    #[test]
    fn import_location_and_names_do_not_change_linked_behavior(
        module in name(), function in name(), n in any::<u16>(), value in any::<u16>()
    ) {
        let dir = Workspace::new();
        write(&dir,"src/main.mul",format!("import {module} from 'sub/lib.mul'; halt {module}.{function}(callvalue());"));
        write(&dir,"src/sub/lib.mul",format!("export fn {function}(uint x)->uint{{return x+{n};}}"));
        let code = compile_file(&dir,"src/main.mul","out.bin");
        prop_assert_eq!(execute(&code,value.into()),Returned(word(u128::from(n)+u128::from(value))));
    }

    #[test]
    fn generated_import_cycles_fail_without_output(depth in 1usize..10) {
        let dir = Workspace::new();
        for i in 0..depth {
            let next = (i+1)%depth;
            write(&dir,&format!("m{i}.mul"),format!("import dep from './m{next}.mul';"));
        }
        rejects_file(&dir,"m0.mul");
    }

    #[test]
    fn invalid_utf8_at_any_comment_offset_is_rejected(offset in 0usize..256, byte in 0xf5u8..=255) {
        let dir = Workspace::new();
        let mut raw = format!("// {}", "x".repeat(offset)).into_bytes();
        raw.push(byte);
        raw.extend(b"\nhalt 1;");
        write(&dir,"in.mul",raw);
        rejects_file(&dir,"in.mul");
    }
}
