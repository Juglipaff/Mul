use super::*;

const LIB: &str = "
    fn private(uint n)->uint{return n+1;}
    export fn next(uint n)->uint{return private(n);}
    struct Hidden {uint n;}
    export struct Order {address maker; uint amount;}
    uint local=1;
";

fn library(body: &str) -> Result<Analysis, SemanticError> {
    check_files(&format!("import m from 'lib.mul'; {body}"), &[("lib.mul", LIB)])
}

#[test]
fn qualified_exports_can_call_private_helpers() {
    library("m.Order o=m.Order(self(),m.next(1)); halt o.amount;").unwrap();
}

#[test]
fn exported_and_local_names_do_not_collide() {
    library("fn next(){} next(); uint n=m.next(1);").unwrap();
}

#[test]
fn two_namespaces_may_export_same_symbol() {
    check_files("import a from 'a.mul'; import b from 'b.mul'; uint x=a.f(); bool y=b.f();", &[
        ("a.mul","export fn f()->uint{return 1;}"),
        ("b.mul","export fn f()->bool{return true;}"),
    ]).unwrap();
}

#[test]
fn relative_imports_and_shared_dependencies() {
    check_files("import a from 'src/a.mul'; import b from 'b.mul'; halt a.f()+b.g();", &[
        ("src/a.mul","import x from '../shared.mul'; export fn f()->uint{return x.value();}"),
        ("b.mul","import x from './shared.mul'; export fn g()->uint{return x.value();}"),
        ("shared.mul","export fn value()->uint{return 3;}"),
    ]).unwrap();
}

#[test]
fn namespaces_do_not_export_private_or_executable_bindings() {
    for (body, kind) in [
        ("m.private(1);", PrivateItem),
        ("m.Hidden h=m.Hidden(1);", PrivateItem),
        ("halt m.local;", UnknownName),
        ("next(1);", UnknownName),
        ("halt m;", TypeMismatch),
        ("m.next(false);", TypeMismatch),
    ] {
        invalid_files(&format!("import m from 'lib.mul'; {body}"), &[("lib.mul",LIB)], kind);
    }
}

#[test]
fn imported_struct_identity_includes_origin() {
    invalid_files("import a from 'a.mul'; import b from 'b.mul'; a.Order o=b.Order(self(),1);",
        &[("a.mul", LIB), ("b.mul", LIB)], TypeMismatch);
}

#[test]
fn case_sensitive_imports() {
    invalid_files("import m from 'LIB.mul';", &[("lib.mul",LIB)], MissingImport);
}

#[test]
fn duplicate_namespace() {
    invalid_files("import a from 'a.mul'; import a from 'b.mul';",
        &[("a.mul",""), ("b.mul","")], DuplicateName);
}

#[test]
fn self_import_cycle() {
    invalid("import m from './main.mul';", ImportCycle);
}

#[test]
fn indirect_cycle_through_relative_aliases() {
    invalid_files("import a from 'a.mul';", &[
        ("a.mul", "import b from 'dir/b.mul';"),
        ("dir/b.mul", "import a from '../a.mul';"),
    ], ImportCycle);
}

#[test]
fn imported_error_reports_own_file_and_span() {
    let lib = "export fn f()->uint {return missing;}";
    let err = invalid_files("import m from 'lib.mul'; halt m.f();", &[("lib.mul",lib)], UnknownName);
    assert_eq!(err.file, "lib.mul");
    assert_eq!(&lib[err.span], "missing");
}

rejects! {
    missing_module: MissingImport => "import m from 'missing.mul';",
    missing_abi: MissingImport => "import a from 'missing.json';",
    no_extension: InvalidImport => "import m from 'lib';",
    unsupported_extension: InvalidImport => "import m from 'lib.sol';",
    absolute_path: InvalidImport => "import m from '/lib.mul';",
    backslash_path: InvalidImport => "import m from 'lib\\m.mul';",
}
