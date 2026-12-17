use mulc::codegen::generate;
use mulc::{codegen::generate_typed, lexer::lex, parser::parse, sema::{analyze, Analysis}};
use std::collections::BTreeMap;

fn compare(source: &str, imports: &[(&str, &str)], error: bool) {
    let files: BTreeMap<String, String> = imports.iter()
        .map(|(name, text)| (name.to_string(), text.to_string())).collect();
    let entry = "start.mul";
    let ast = parse(&lex(source).unwrap(), source.len()).unwrap();
    let analysis = analyze(&ast, entry, &files).unwrap();
    let old = generate(&ast, &analysis, entry, &files).map_err(|e| format!("{e:#}"));
    let typed = generate_typed(&analysis).map_err(|e| format!("{e:#}"));
    assert_eq!(typed.is_err(), error, "{source}");
    assert_eq!(old, typed, "{source}");

    let missing = Analysis::default();
    let old_error = generate(&ast, &missing, entry, &files).unwrap_err();
    let typed_error = generate_typed(&missing).unwrap_err();
    assert_eq!(format!("{old_error:#}"), format!("{typed_error:#}"));
}

fn main() {
    for source in [
        "",
        "halt 7;",
        "revert 'denied';",
        "uint[] xs=[callvalue(),3];push(xs,9);halt xs;",
        "if(callvalue()==0){revert;}halt 30/callvalue();",
        "halt (uint256,bytes).encode(callvalue(),'abc');",
    ] {
        compare(source, &[], false);
    }
    compare("import lib from 'lib.mul';halt lib.f(callvalue());",
        &[("lib.mul", "export fn f(uint x)->uint{return x+3;}")], false);
    compare("uint[134217728] xs=(uint256[134217728]).decode(bytes(callvalue()));halt xs[0];",
        &[], true);
}
