mod common;

use common::Workspace;
use std::fs;

fn binary(source: &str) -> Vec<u8> {
    let dir = Workspace::new();
    fs::write(dir.0.join("in.mul"), source).unwrap();
    let output = dir.run(&["in.mul", "out.bin"]);
    assert!(output.status.success(), "{output:?}");
    fs::read(dir.0.join("out.bin")).unwrap()
}

#[test]
fn changing_the_return_value_changes_the_binary() {
    assert_ne!(binary("halt 1;"), binary("halt 2;"));
}

const EMPTY_RETURN: &[u8] = &[0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 2];
const EMPTY_REVERT: &[u8] = &[0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 3];
const RETURN_42: &[u8] = &[
    0, 0, 0, 0, 32,
    0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 42,
    0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 32, 2,
];

#[test]
fn explicit_halt_emits_v1_empty_return() {
    assert_eq!(binary("halt;"), EMPTY_RETURN);
}

#[test]
fn explicit_revert_emits_v1_empty_revert() {
    assert_eq!(binary("revert;"), EMPTY_REVERT);
}

#[test]
fn utf8_source_emits_v1_return_of_big_endian_uint256() {
    assert_eq!(binary("// café 世界\r\nhalt 42;\n"), RETURN_42);
}

#[test]
fn repeat_compilation_is_deterministic_across_processes() {
    let first = binary("halt 42;");
    assert_eq!(first, binary("halt 42;"));
    assert!(!first.is_empty());
}

#[test]
fn crlf_and_lf_produce_identical_programs() {
    let lf = binary("// input\nhalt 42;\n");
    assert_eq!(lf, binary("// input\r\nhalt 42;\r\n"));
    assert!(!lf.is_empty());
}

#[test]
fn leading_utf8_bom_does_not_change_program() {
    let plain = binary("halt 42;");
    assert_eq!(plain, binary("\u{feff}halt 42;"));
    assert!(!plain.is_empty());
}

macro_rules! rejects_source {
    ($($name:ident: $source:expr),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                let dir = Workspace::new();
                fs::write(dir.0.join("bad.mul"), $source).unwrap();
                fs::write(dir.0.join("old.bin"), b"previous").unwrap();
                let fresh = dir.run(&["bad.mul", "new.bin"]);
                let existing = dir.run(&["bad.mul", "old.bin"]);
                let preserved = fs::read(dir.0.join("old.bin")).unwrap();
                assert_eq!(
                    (dir.0.join("new.bin").exists(), preserved.as_slice()),
                    (false, b"previous".as_slice())
                );
                for output in [fresh, existing] {
                    assert_eq!(output.status.code(), Some(1), "{output:?}");
                    assert!(!output.stderr.is_empty() && output.stdout.is_empty());
                }
            }
        )+
    };
}

rejects_source! {
    lexical_error_after_valid_statement_preserves_output: "halt; @",
    unclosed_comment_preserves_output: "/* unfinished",
    syntax_error_preserves_output: "halt (42;",
    type_error_preserves_output: "bool flag = 42;",
    unresolved_name_preserves_output: "halt unknownVariable;",
    missing_import_preserves_output: "import token from \"missing.json\";",
    invalid_utf8_preserves_output: b"\xff",
    large_file_error_at_eof_preserves_output: format!("{}@", "// abc\n".repeat(150_000)),
}

#[path = "common/runtime.rs"]
mod runtime;
mod programs {
    use super::*;

    macro_rules! programs {
        ($($name:ident: $source:expr, $value:expr => $expected:expr);+ $(;)?) => {
            $(
                #[test]
                fn $name() {
                    check_program($source, $value, $expected);
                }
            )+
        };
    }

    programs! {
        empty_source: "", 0 => Returned(vec![]);
        whitespace_only: " \n\t\r\n", 0 => Returned(vec![]);
        comments_only: "// 🦀\n/**/", 0 => Returned(vec![]);
        declaration_only: "export fn f(){revert;}", 0 => Returned(vec![]);
        implicit_exit: "uint n=callvalue(); n=n+1;", 12 => Returned(vec![]);
        no_final_newline: "halt 42;", 0 => Returned(word(42));
        leading_bom: "\u{feff}halt 9;", 0 => Returned(word(9));
        embedded_bom_is_data: "halt 'x\u{feff}y';", 0 => Returned(bytes("x\u{feff}y".as_bytes()));
        utf8_text: "halt 'λ🦀';", 0 => Returned(bytes("λ🦀".as_bytes()));
        nul_in_payload: "halt 'a\0b';", 0 => Returned(bytes(b"a\0b"));
        raw_byte_payload: "halt 0x00ff80000a0d;", 0 => Returned(bytes(&[0,255,128,0,10,13]));
        boolean: "halt callvalue()>2;", 3 => Returned(vec![1]);
        signed: "halt -1;", 0 => Returned(vec![255;32]);
        max_uint: "halt 115792089237316195423570985008687907853269984665640564039457584007913129639935;", 0 => Returned(vec![255;32]);
        address: "halt caller();", 0 => Returned(runtime::USER.to_vec());
        empty_revert: "revert;", 0 => Reverted(vec![]);
        revert_reason: "revert 'stop';", 0 => Reverted(bytes(b"stop"));
        runtime_guard: "halt 1/callvalue();", 0 => Reverted(vec![]);
        short_circuit: "halt callvalue()==0 || 1/callvalue()==1;", 0 => Returned(vec![1]);
        precedence: "halt 2+callvalue()*3**2;", 5 => Returned(word(47));
        lexical_scopes: "uint x=3; { uint y=callvalue(); x=x*y; } halt x;", 7 => Returned(word(21));
        loop_and_branch: "uint x=0; while{if(x==callvalue()){break;} x=x+1;} halt x;", 6 => Returned(word(6));
        forward_reference: "halt f(callvalue()); fn f(uint x)->uint{return x+1;}", 7 => Returned(word(8));
        recursive_call: "fn f(uint n)->uint{if(n==0){return 1;} return n*f(n-1);} halt f(callvalue());", 5 => Returned(word(120));
        overload_resolution: "fn f(bool x)->uint{return 3;} fn f(uint x)->uint{return x;} halt f(true)+f(callvalue());", 5 => Returned(word(8));
        tuple_return: "fn f()->(bytes x,bool y){return ('yes',true);} (bytes b,bool ok)=f(); if(ok){halt b;} revert;", 0 => Returned(bytes(b"yes"));
        mutable_struct: "struct P {uint n;bytes b;} P p=P(1,'a'); p.b='xyz'; halt p.n+len(p.b);", 0 => Returned(word(4));
        nested_arrays: "uint[][] a=[[1],[2,3]]; push(a[0],7); halt a[0][1]+a[1][0];", 0 => Returned(word(9));
        dynamic_copy: "bytes x='abc'; bytes y=x; x=concat(x,'d'); halt y;", 0 => Returned(bytes(b"abc"));
        abi_roundtrip: "bytes raw=(uint256,bytes).encode(callvalue(),'abc'); (uint n,bytes b)=(uint256,bytes).decode(raw); halt n+len(b);", 8 => Returned(word(11));
        external_call: &format!("(bool ok,bytes b)=call(0x{},0,'msg'); if(!ok){{revert;}} halt b;",revm::primitives::hex::encode(runtime::ECHO)), 0 => Returned(bytes(b"msg"));
        external_revert: &format!("(bool ok,bytes b)=call(0x{},0,'bad'); if(!ok){{revert b;}} halt;",revm::primitives::hex::encode(runtime::FAIL)), 0 => Reverted(bytes(b"bad"));
        create_result: "(bool ok,address deployed)=create(0,0x60015ff3); if(!ok){revert;} halt extcodesize(deployed);", 0 => Returned(word(1));
    }

    #[test]
    fn emitted_file_is_reusable_without_source_or_compiler_state() {
        let code = binary("if(callvalue()==0){revert 'empty';} halt callvalue()*2;");
        for n in [1, 13, 0, 500, 1] {
            let expected = if n == 0 { Reverted(bytes(b"empty")) } else { Returned(word(n*2)) };
            assert_eq!(execute(&code,n),expected);
        }
    }

    #[test]
    fn library_and_cli_share_existing_binary_snapshots() {
        for (source,expected) in [("halt;",EMPTY_RETURN),("revert;",EMPTY_REVERT),("halt 42;",RETURN_42)] {
            assert_eq!(library(source),expected,"{source}");
        }
    }

    #[test]
    fn all_byte_values_survive_file_output() {
        let payload: Vec<u8> = (0..=255).collect();
        let source = format!("halt 0x{};",revm::primitives::hex::encode(&payload));
        check_program(&source,0,Returned(bytes(&payload)));
    }

    #[test]
    fn large_source_does_not_embed_comments_in_binary() {
        let source = format!("{}halt 42;", "/* λ abc */\r\n".repeat(100_000));
        assert_eq!(binary(&source),library("halt 42;"));
    }

    #[test]
    fn trivia_does_not_change_branch_destinations_or_emitted_bytes() {
        let plain = "fn f(uint x)->uint{if(x==0){return 1;}return x*2;} halt f(callvalue());";
        let decorated = "// entry\r\nfn f (uint x) -> uint {\n if (x == 0) {return 1;} /*λ*/ return x * 2; }\nhalt f(callvalue());";
        let code = library(plain);
        assert_eq!(binary(decorated),code);
        assert_eq!(execute(&code,0),Returned(word(1)));
        assert_eq!(execute(&code,9),Returned(word(18)));
    }

    #[test]
    fn library_recovers_after_error_and_keeps_results_independent() {
        let first = library("uint n=1; halt n;");
        assert!(mulc::compile("halt n;").is_err());
        let second = library("uint n=2; halt n;");
        assert_eq!(execute(&first,0),Returned(word(1)));
        assert_eq!(execute(&second,0),Returned(word(2)));
        assert_eq!(library("uint n=1; halt n;"),first);
    }

    #[test]
    fn simultaneous_library_calls_keep_symbol_tables_separate() {
        let tasks: Vec<_> = (1u128..=8).map(|n| std::thread::spawn(move || {
            let code = library(&format!("fn f()->uint{{return {n};}} halt f();"));
            (n,code)
        })).collect();
        for task in tasks {
            let (n,code) = task.join().unwrap();
            assert_eq!(execute(&code,0),Returned(word(n)));
        }
    }

    #[test]
    fn recompile_success_failure_success_preserves_last_good_program() {
        let dir = Workspace::new();
        write(&dir,"in.mul","halt 'a long original value';");
        let old = compile_file(&dir,"in.mul","out.bin");
        assert_eq!(execute(&old,0),Returned(bytes(b"a long original value")));
        write(&dir,"in.mul","halt missing;");
        failure(&dir,"in.mul","out.bin");
        assert_eq!(fs::read(dir.0.join("out.bin")).unwrap(),old);
        write(&dir,"in.mul","halt;");
        let new = compile_file(&dir,"in.mul","out.bin");
        assert_eq!(new,library("halt;"));
        assert_eq!(execute(&new,0),Returned(vec![]));
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(),2);
    }
}

mod imports {
    use super::*;

    const ABI: &str = r#"[{"type":"function","name":"transfer","stateMutability":"nonpayable","inputs":[{"name":"to","type":"address"},{"name":"n","type":"uint256"}],"outputs":[{"name":"ok","type":"bool"}]}]"#;
    const ENTRY: &str = "import m from 'lib.mul'; halt m.run(callvalue());";
    const LIB: &str = "export fn run(uint n)->uint{return n+1;}";

    #[test]
    fn imports_resolve_against_source_instead_of_working_or_output_directory() {
        let dir = Workspace::new();
        write(&dir,"src/main.mul",ENTRY);
        write(&dir,"src/lib.mul",LIB);
        write(&dir,"lib.mul","export fn run(uint n)->uint{return 91;}");
        write(&dir,"build/lib.mul","export fn run(uint n)->uint{return 92;}");
        let code = compile_file(&dir,"src/main.mul","build/result.bin");
        assert_eq!(execute(&code,5),Returned(word(6)));
        assert_eq!(fs::read_to_string(dir.0.join("src/lib.mul")).unwrap(),LIB);
    }

    #[test]
    fn absolute_entry_path_keeps_relative_import_base() {
        let dir = Workspace::new();
        write(&dir,"src/main.mul",ENTRY);
        write(&dir,"src/lib.mul",LIB);
        let input = dir.0.join("src/main.mul");
        let code = compile_file(&dir,input.to_str().unwrap(),"out.bin");
        assert_eq!(execute(&code,7),Returned(word(8)));
    }

    #[test]
    fn normalized_diamond_dependency_links_and_ignores_imported_executable_statements() {
        let dir = Workspace::new();
        write(&dir,"app/main.mul","import a from 'a.mul'; import b from 'sub/b.mul'; halt a.f()+b.f();");
        write(&dir,"app/a.mul","import x from './shared.mul'; export fn f()->uint{return x.n();} revert;");
        write(&dir,"app/sub/b.mul","import x from '../shared.mul'; export fn f()->uint{return x.n()*2;}");
        write(&dir,"app/shared.mul","export fn n()->uint{return 7;} revert 404;");
        let code = compile_file(&dir,"app/main.mul","out.bin");
        assert_eq!(execute(&code,0),Returned(word(21)));
    }

    #[test]
    fn imported_abi_and_mul_module_can_share_a_basename() {
        let dir = Workspace::new();
        write(&dir,"src/token.json",ABI);
        write(&dir,"src/token.mul",LIB);
        write(&dir,"src/main.mul","import t from 'token.json'; import m from 'token.mul';
        halt t.transfer(address,uint256).encode(caller(),m.run(callvalue()));");
        let code = compile_file(&dir,"src/main.mul","out.bin");
        let mut expected = vec![0xa9,0x05,0x9c,0xbb];
        expected.extend(ethabi::encode(&[
            ethabi::Token::Address(runtime::USER.into()),ethabi::Token::Uint(6.into()),
        ]));
        assert_eq!(execute(&code,5),Returned(bytes(&expected)));
        assert_eq!(fs::read_to_string(dir.0.join("src/token.json")).unwrap(),ABI);
    }

    #[test]
    fn transitive_abi_resolves_relative_to_library() {
        let dir = Workspace::new();
        write(&dir,"main.mul","import m from 'modules/m.mul'; halt m.id();");
        write(&dir,"modules/m.mul","import t from 'abi/token.json';
        export fn id()->bytes{return t.transfer(address,uint256).selector;}");
        write(&dir,"modules/abi/token.json",ABI);
        let code = compile_file(&dir,"main.mul","out.bin");
        assert_eq!(execute(&code,0),Returned(bytes(&[0xa9,0x05,0x9c,0xbb])));
    }

    #[test]
    fn unicode_paths_bom_and_crlf_in_dependencies() {
        let dir = Workspace::new();
        write(&dir,"my app/main.mul","import m from 'λ file.mul'; halt m.run(9);");
        write(&dir,"my app/λ file.mul",format!("\u{feff}// λ\r\n{LIB}\r\n"));
        let code = compile_file(&dir,"my app/main.mul","result file.bin");
        assert_eq!(execute(&code,0),Returned(word(10)));
    }

    #[test]
    fn identical_projects_are_reproducible_after_relocation() {
        let project = |root: &str, output: &str| {
            let dir = Workspace::new();
            let input = format!("{root}/main.mul");
            write(&dir,&input,ENTRY);
            write(&dir,&format!("{root}/lib.mul"),LIB);
            compile_file(&dir,&input,output)
        };
        let code = project("src","one.bin");
        assert_eq!(code,project("other/nested","two.bin"));
        assert_eq!(execute(&code,0),Returned(word(1)));
    }

    #[test]
    fn changed_dependency_changes_output_and_broken_dependency_keeps_previous_binary() {
        let dir = Workspace::new();
        write(&dir,"main.mul",ENTRY);
        write(&dir,"lib.mul",LIB);
        let old = compile_file(&dir,"main.mul","out.bin");
        write(&dir,"lib.mul","export fn run(uint n)->uint{return n*2;}");
        let new = compile_file(&dir,"main.mul","out.bin");
        assert_ne!(old,new);
        assert_eq!(execute(&old,5),Returned(word(6)));
        assert_eq!(execute(&new,5),Returned(word(10)));
        write(&dir,"lib.mul","export fn run(uint n)->uint{return missing;}");
        failure(&dir,"main.mul","out.bin");
        assert_eq!(fs::read(dir.0.join("out.bin")).unwrap(),new);
    }

    #[test]
    fn unreachable_invalid_files_are_not_loaded() {
        let dir = Workspace::new();
        write(&dir,"main.mul",ENTRY);
        write(&dir,"lib.mul",LIB);
        write(&dir,"other.mul",b"\xff");
        write(&dir,"other.json","{");
        let code = compile_file(&dir,"main.mul","out.bin");
        assert_eq!(execute(&code,11),Returned(word(12)));
    }

    macro_rules! dependency_errors {
        ($($name:ident: $entry:expr, $path:literal, $data:expr);+ $(;)?) => {
            $(
                #[test]
                fn $name() {
                    let dir = Workspace::new();
                    write(&dir,"main.mul",$entry);
                    write(&dir,$path,$data);
                    let before = fs::read(dir.0.join($path)).unwrap();
                    rejects_file(&dir,"main.mul");
                    assert_eq!(fs::read(dir.0.join($path)).unwrap(),before);
                }
            )+
        };
    }

    dependency_errors! {
        imported_lexer_error: ENTRY, "lib.mul", "export fn run(uint n)->uint{return @;}";
        imported_parser_error: ENTRY, "lib.mul", "export fn run( {";
        imported_semantic_error: ENTRY, "lib.mul", "export fn run(uint n)->uint{return true;}";
        private_function: ENTRY, "lib.mul", "fn run(uint x)->uint{return x;}";
        invalid_module_utf8: ENTRY, "lib.mul", b"\xff";
        invalid_json: "import t from 'token.json';", "token.json", "[{";
        wrapped_abi: "import t from 'token.json';", "token.json", r#"{"abi":[]}"#;
        invalid_abi_utf8: "import t from 'token.json';", "token.json", b"\xff";
        missing_selector: "import t from 'token.json'; halt t.missing().selector;", "token.json", ABI;
        wrong_abi_overload: "import t from 'token.json'; halt t.transfer(bool).selector;", "token.json", ABI;
        indirect_cycle: ENTRY, "lib.mul", "import root from './main.mul'; export fn run(uint n)->uint{return n;}";
        missing_transitive_import: ENTRY, "lib.mul", "import item from 'missing.mul'; export fn run(uint n)->uint{return n;}";
        wrong_case: "import m from 'LIB.mul'; halt m.run(1);", "lib.mul", LIB;
        invalid_extension: "import m from 'lib.txt';", "lib.txt", LIB;
    }

    #[test]
    fn output_cannot_replace_imported_source_or_abi() {
        for path in ["lib.mul","token.json"] {
            let dir = Workspace::new();
            write(&dir,"main.mul","import m from 'lib.mul'; import t from 'token.json';
            halt t.transfer(address,uint256).encode(self(),m.run(1));");
            write(&dir,"lib.mul",LIB);
            write(&dir,"token.json",ABI);
            failure(&dir,"main.mul",path);
            assert_eq!(fs::read_to_string(dir.0.join("lib.mul")).unwrap(),LIB);
            assert_eq!(fs::read_to_string(dir.0.join("token.json")).unwrap(),ABI);
        }
    }

    #[test]
    fn output_cannot_alias_transitive_dependency() {
        let dir = Workspace::new();
        write(&dir,"main.mul",ENTRY);
        write(&dir,"lib.mul","import x from 'nested/shared.mul'; export fn run(uint n)->uint{return x.run(n);}");
        write(&dir,"nested/shared.mul",LIB);
        fs::hard_link(dir.0.join("nested/shared.mul"),dir.0.join("out.bin")).unwrap();
        failure(&dir,"main.mul","out.bin");
        assert_eq!(fs::read_to_string(dir.0.join("nested/shared.mul")).unwrap(),LIB);
        assert_eq!(fs::read_to_string(dir.0.join("out.bin")).unwrap(),LIB);
    }
}

mod diagnostics {
    use super::*;

    macro_rules! invalid {
        ($($name:ident: $source:expr),+ $(,)?) => {
            $(
                #[test]
                fn $name() {
                    let source = $source;
                    let error = mulc::compile(source).expect_err("invalid program produced bytecode");
                    assert!(!error.to_string().trim().is_empty());
                    let dir = Workspace::new();
                    write(&dir,"bad.mul",source);
                    rejects_file(&dir,"bad.mul");
                }
            )+
        };
    }

    invalid! {
        invalid_hex: "halt 0xabc;",
        unterminated_text: "halt 'abc;",
        unexpected_character: "halt @;",
        embedded_bom_outside_literal: "halt;\u{feff}halt;",
        unterminated_block_after_exit: "halt 1; /*",
        unexpected_eof: "if(true){halt 1;",
        incomplete_expression: "halt 1+;",
        missing_final_semicolon: "halt 3",
        trailing_unparsed_input: "halt 42; }",
        comparison_chain: "halt 1<2<3;",
        malformed_tuple_binding: "(uint n,)=f();",
        unknown_variable: "halt missing;",
        duplicate_binding: "uint x=1; bool x=true;",
        forbidden_shadow: "uint x=1; {uint x=2;}",
        invalid_cast: "halt address(true);",
        wrong_return: "fn f()->uint{return false;} halt f();",
        incomplete_return_paths: "fn f(bool b)->uint{if(b){return 1;}} halt f(true);",
        invalid_break: "break;",
        invalid_return: "return 1;",
        invalid_condition: "if(1){halt;}",
        wrong_argument_count: "halt len();",
        mismatched_array_length: "uint[3] a=[1,2];",
        recursive_type: "struct S {S x;}",
        bad_abi_slot: "halt (uint7).encode(1);",
        incompatible_abi_argument: "halt (address).encode(false);",
        oversized_number: "halt 115792089237316195423570985008687907853269984665640564039457584007913129639936;",
        invalid_function_after_halt: "halt 1; fn f(){halt unknown;}",
    }

    fn location(message: &str, file: &str, line: usize, col: usize, source_line: &str) {
        let expected = format!("{file}:{line}:{col}");
        assert!(message.contains(&expected),"expected {expected} in {message}");
        assert!(message.contains(source_line),"missing source context: {message}");
        assert!(message.lines().any(|line| line.contains('^')),"missing caret: {message}");
    }

    #[test]
    fn lexical_error_has_source_location() {
        let dir = Workspace::new();
        write(&dir,"bad.mul","// input\nhalt @;");
        location(&rejects_file(&dir,"bad.mul"),"bad.mul",2,6,"halt @;");
    }

    #[test]
    fn syntax_error_has_source_location_after_crlf() {
        let dir = Workspace::new();
        write(&dir,"bad.mul","// first\r\n\r\nhalt 1 + ;\r\n");
        location(&rejects_file(&dir,"bad.mul"),"bad.mul",3,10,"halt 1 + ;");
    }

    #[test]
    fn missing_terminator_points_at_end_of_input() {
        let dir = Workspace::new();
        write(&dir,"bad.mul","halt 42");
        location(&rejects_file(&dir,"bad.mul"),"bad.mul",1,8,"halt 42");
    }

    #[test]
    fn columns_count_unicode_characters_not_utf8_bytes() {
        let dir = Workspace::new();
        let line = "/* λ */ halt missing;";
        write(&dir,"bad.mul",line);
        location(&rejects_file(&dir,"bad.mul"),"bad.mul",1,14,line);
    }

    #[test]
    fn first_missing_name_is_reported_before_later_errors() {
        let dir = Workspace::new();
        write(&dir,"bad.mul","// λ\nhalt firstMissing;\nhalt secondMissing;");
        let message = rejects_file(&dir,"bad.mul");
        location(&message,"bad.mul",2,6,"halt firstMissing;");
        assert!(message.contains("firstMissing"));
    }

    #[test]
    fn imported_error_points_to_dependency_not_entry_point() {
        let dir = Workspace::new();
        write(&dir,"app/main.mul","import m from 'util/math.mul'; halt m.answer();");
        write(&dir,"app/util/math.mul","export fn answer()->uint {\n  return missing;\n}");
        let message = rejects_file(&dir,"app/main.mul");
        location(&message,"math.mul",2,10,"return missing;");
    }

    #[test]
    fn missing_import_diagnostic_identifies_requested_file() {
        let dir = Workspace::new();
        write(&dir,"main.mul","import missing from 'lib/absent.mul';");
        let message = rejects_file(&dir,"main.mul");
        assert!(message.contains("absent.mul"),"{message}");
    }

    #[test]
    fn source_error_takes_precedence_over_bad_destination() {
        let dir = Workspace::new();
        write(&dir,"main.mul","halt missing;");
        let message = failure(&dir,"main.mul","absent/out.bin");
        assert!(message.contains("missing"),"{message}");
        assert!(!dir.0.join("absent").exists());
    }

    #[test]
    fn repeated_failure_is_deterministic_and_leaves_no_partial_files() {
        let dir = Workspace::new();
        write(&dir,"main.mul","halt 5; halt missing;");
        let first = failure(&dir,"main.mul","out.bin");
        assert_eq!(first,failure(&dir,"main.mul","out.bin"));
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(),1);
    }

    #[test]
    fn code_generation_error_does_not_publish_output() {
        let source = "uint[134217728] xs=(uint256[134217728]).decode(bytes(callvalue())); halt xs[0];";
        let tokens = mulc::lexer::lex(source).unwrap();
        let program = mulc::parser::parse(&tokens,source.len()).unwrap();
        mulc::sema::analyze(&program,"main.mul",&Default::default()).unwrap();
        assert!(mulc::compile(source).is_err());
        let dir = Workspace::new();
        write(&dir,"main.mul",source);
        rejects_file(&dir,"main.mul");
    }
}

mod properties {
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
}


use runtime::{execute, Outcome, Outcome::{Returned, Reverted}};

fn word(n: u128) -> Vec<u8> {
    let mut output = vec![0; 16];
    output.extend(n.to_be_bytes());
    output
}

fn bytes(payload: &[u8]) -> Vec<u8> {
    let mut output = u32::try_from(payload.len()).unwrap().to_le_bytes().to_vec();
    output.extend(payload);
    output
}

fn library(source: &str) -> Vec<u8> {
    let code = mulc::compile(source).unwrap_or_else(|e| panic!("rejected {source:?}: {e:#}"));
    assert!(!code.is_empty(), "missing program for {source:?}");
    code
}

fn write(dir: &Workspace, path: &str, data: impl AsRef<[u8]>) {
    let path = dir.0.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn compile_file(dir: &Workspace, input: &str, output: &str) -> Vec<u8> {
    let before = fs::read(dir.0.join(input)).unwrap();
    let result = dir.run(&[input, output]);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert!(result.stdout.is_empty() && result.stderr.is_empty(), "{result:?}");
    assert_eq!(fs::read(dir.0.join(input)).unwrap(), before);
    let code = fs::read(dir.0.join(output)).unwrap();
    assert!(!code.is_empty(), "missing output for {input}");
    code
}

fn failure(dir: &Workspace, input: &str, output: &str) -> String {
    let result = dir.run(&[input, output]);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(result.stdout.is_empty(), "{result:?}");
    let message = String::from_utf8(result.stderr).unwrap();
    assert!(!message.trim().is_empty(), "missing compilation diagnostic");
    message
}

fn rejects_file(dir: &Workspace, input: &str) -> String {
    let before = fs::read(dir.0.join(input)).unwrap();
    let previous = b"\0\xfe\xfflast successful build\n";
    write(dir, "previous.bin", previous);
    let message = failure(dir, input, "fresh.bin");
    assert!(!dir.0.join("fresh.bin").try_exists().unwrap());
    failure(dir, input, "previous.bin");
    assert_eq!(fs::read(dir.0.join("previous.bin")).unwrap(), previous);
    assert_eq!(fs::read(dir.0.join(input)).unwrap(), before);
    message
}

fn check_program(source: &str, value: u128, expected: Outcome) {
    let code = library(source);
    let cli = binary(source);
    assert_eq!(cli, code, "CLI and library differ for {source:?}");
    assert_eq!(execute(&code, value), expected, "{source:?}");
}
