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
