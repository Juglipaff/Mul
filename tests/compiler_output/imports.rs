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
