use super::*;
use mulc::codegen::generate_typed;

const FIRST_OVERFLOW: u32 = 134_217_728;

fn expression(count: u32) -> String {
    format!("(uint256[{count}]).decode(bytes(callvalue()))")
}

fn source(count: u32, prefix: &str) -> String {
    format!("{prefix}uint[{count}] items = {}; halt items[0];", expression(count))
}

fn stage(message: &str) {
    let text = message.to_lowercase();
    assert!(["codegen", "code generation", "bytecode", "emission", "emit"]
        .iter().any(|term| text.contains(term)), "missing stage in {message}");
}

fn cause(message: &str) {
    let text = message.to_lowercase();
    assert!(text.contains("abi"), "missing ABI context in {message}");
    assert!(["too large", "overflow", "exceeds", "limit", "too big"]
        .iter().any(|term| text.contains(term)), "missing size reason in {message}");
}

fn emission_failure(entry: &str, imports: &[(&str, &str)]) -> String {
    let analysis = checked(entry.strip_prefix('\u{feff}').unwrap_or(entry), imports);
    let failure = generate_typed(&analysis).expect_err("unrepresentable ABI layout emitted");
    let reason = failure.root_cause().to_string();
    cause(&reason);
    reason
}

fn reported(message: &str, file: &str, text: &str, target: &str) {
    cause(message);
    location(message, file, text, target);
    stage(message);
}

fn cli_case(entry: &str, imports: &[(&str, &str)], file: &str, text: &str, target: &str, restricted: bool) {
    let reason = emission_failure(entry, imports);
    let dir = project(entry, imports);
    let message = cli_error(&dir, restricted);
    assert!(message.contains(&reason), "{message}");
    reported(&message, file, text, target);
}

#[test]
fn diagnostic_points_to_failing_expression_after_valid_code() {
    let entry = source(FIRST_OVERFLOW, "uint earlier=callvalue();\n\n");
    cli_case(&entry, &[], "main.mul", &entry, &expression(FIRST_OVERFLOW), false);
}

#[test]
fn same_line_preceding_decode_is_not_the_error_site() {
    let entry = source(FIRST_OVERFLOW, "uint small=(uint256).decode(bytes(callvalue())); ");
    cli_case(&entry, &[], "main.mul", &entry, &expression(FIRST_OVERFLOW), true);
}

#[test]
fn unicode_bom_tabs_and_crlf_preserve_character_coordinates() {
    let entry = source(FIRST_OVERFLOW, "\u{feff}// 🦀\r\n\r\n\t/* λ 漢字 */ ");
    cli_case(&entry, &[], "main.mul", &entry, &expression(FIRST_OVERFLOW), false);
}

#[test]
fn multiline_call_marks_start_of_abi_receiver() {
    let entry = "uint[134217728] items =\n    (uint256[134217728]).decode(\n        bytes(callvalue())\n    );\nhalt items[0];";
    cli_case(entry, &[], "main.mul", entry, "(uint256[134217728])", true);
}

#[test]
fn nested_array_dimension_product_has_source_context() {
    let target = "(uint256[65536][2048]).decode(bytes(callvalue()))";
    let entry = format!("uint[65536][2048] rows={target};\nhalt rows[0][0];");
    cli_case(&entry, &[], "main.mul", &entry, target, false);
}

#[test]
fn tuple_head_sum_overflow_points_to_decode() {
    let target = "(uint256[67108864],uint256[67108864]).decode(bytes(callvalue()))";
    let entry = format!("(uint[67108864] a,uint[67108864] b)={target};halt a[0]+b[0];");
    cli_case(&entry, &[], "main.mul", &entry, target, false);
}

fn module(count: u32, prefix: &str) -> String {
    format!("export fn unpack()->uint{{\n{prefix}uint[{count}] values={};\nreturn values[0];\n}}", expression(count))
}

#[test]
fn imported_function_points_to_definition_instead_of_caller() {
    let entry = "import data from 'lib/data.mul';\nhalt data.unpack();";
    let text = module(FIRST_OVERFLOW, "    ");
    let file = "lib/data.mul";
    cli_case(entry, &[(file, &text)], file, &text, &expression(FIRST_OVERFLOW), false);
}

#[test]
fn normalized_transitive_import_keeps_original_file_and_line() {
    let entry = "import outer from 'api/wrapper.mul';halt outer.run();";
    let wrapper = "import data from '../lib/data.mul'; export fn run()->uint{return data.unpack();}";
    let text = module(FIRST_OVERFLOW, "// helper\r\n    /* Δ */ ");
    let file = "lib/data.mul";
    cli_case(entry, &[("api/wrapper.mul", wrapper), (file, &text)], file, &text, &expression(FIRST_OVERFLOW), true);
}

#[test]
fn repeated_basename_and_matching_local_offsets_do_not_confuse_modules() {
    let entry = "import a from 'left/read.mul';import b from 'right/read.mul';halt a.unpack()+b.unpack();";
    let good = "export fn unpack()->uint{\n    uint n=callvalue();\nreturn n;\n}";
    let bad = module(FIRST_OVERFLOW, "    ");
    let file = "right/read.mul";
    cli_case(entry, &[("left/read.mul", good), (file, &bad)], file, &bad, &expression(FIRST_OVERFLOW), true);
}

#[test]
fn in_memory_compilation_includes_stage_line_caret_and_abi_cause() {
    let entry = source(FIRST_OVERFLOW, "// first line\n    ");
    let reason = emission_failure(&entry, &[]);
    let failure = mulc::compile(&entry).unwrap_err();
    assert_eq!(failure.root_cause().to_string(), reason);
    let message = format!("{failure:#}");
    assert_eq!(format!("{:#}", mulc::compile(&entry).unwrap_err()), message);
    reported(&message, "main.mul", &entry, &expression(FIRST_OVERFLOW));
}

#[test]
fn file_api_preserves_destination_and_renders_dependency_context() {
    let entry = "import inner from 'code/helper.mul';halt inner.unpack();";
    let text = module(FIRST_OVERFLOW, "  ");
    let file = "code/helper.mul";
    let files = [(file, text.as_str())];
    let reason = emission_failure(entry, &files);
    let dir = project(entry, &files);
    let input = dir.0.join("main.mul");
    let output = dir.0.join("previous.bin");
    fs::write(&output, b"known good").unwrap();
    let err = mulc::compile_to_file(&input, &output).unwrap_err();
    assert_eq!(fs::read(output).unwrap(), b"known good");
    assert_eq!(err.root_cause().to_string(), reason);
    reported(&format!("{err:#}"), file, &text, &expression(FIRST_OVERFLOW));
}

#[test]
fn direct_typed_emission_reports_origin_without_filesystem_access() {
    let entry = "import lib from 'virtual/items.mul';halt lib.unpack();";
    let text = module(FIRST_OVERFLOW, "   ");
    let analysis = checked(entry, &[("virtual/items.mul", &text)]);
    let first = format!("{:#}", generate_typed(&analysis).unwrap_err());
    let second = format!("{:#}", generate_typed(&analysis).unwrap_err());
    assert_eq!(first, second);
    reported(&first, "virtual/items.mul", &text, &expression(FIRST_OVERFLOW));
}

#[test]
fn missing_entry_analysis_identifies_stage_without_inventing_source() {
    let error = generate_typed(&mulc::sema::Analysis::default()).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.to_lowercase().contains("analy"), "{message}");
    assert!(!message.contains(".mul:") && !message.contains('^'), "{message}");
    stage(&message);
}

#[test]
fn emission_failure_does_not_publish_or_leave_staging_files() {
    let entry = source(FIRST_OVERFLOW, "");
    emission_failure(&entry, &[]);
    let dir = project(&entry, &[]);
    let message = cli_error(&dir, true);
    cause(&message);
    let mut files: Vec<_> = fs::read_dir(&dir.0).unwrap()
        .map(|path| path.unwrap().file_name().into_string().unwrap()).collect();
    files.sort();
    assert_eq!(files, ["main.mul", "old.bin"]);
}

#[test]
fn earlier_semantic_error_keeps_its_own_diagnostic() {
    let entry = source(FIRST_OVERFLOW, "uint x=missing;\n");
    let message = cli_error(&project(&entry, &[]), false);
    location(&message, "main.mul", &entry, "missing");
    assert!(message.contains("UnknownName") && !message.contains("ABI array"), "{message}");
}

#[test]
fn small_layout_still_compiles_and_executes() {
    let entry = source(1, "/* λ */ ");
    expect(&entry, 42, Returned(word(42)));
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 16, max_shrink_iters: 12, failure_persistence: None, ..Default::default()
    })]

    #[test]
    fn generated_line_endings_and_indentation_keep_the_same_origin(
        count in FIRST_OVERFLOW..=FIRST_OVERFLOW+4096,
        blank in 0usize..6, spaces in 0usize..10, crlf in any::<bool>(),
        marker in prop::sample::select(vec!["ascii", "é", "λ🦀", "漢字"]),
        restricted in any::<bool>(),
    ) {
        let newline = if crlf { "\r\n" } else { "\n" };
        let prefix = format!("{}{}/* {marker} */ ", newline.repeat(blank), " ".repeat(spaces));
        let entry = source(count, &prefix);
        cli_case(&entry, &[], "main.mul", &entry, &expression(count), restricted);
    }

    #[test]
    fn generated_module_names_and_aliases_keep_definition_location(
        id in 0u16..1000, alias in 0u16..1000, count in FIRST_OVERFLOW..=FIRST_OVERFLOW+1024,
        lines in 0usize..5,
    ) {
        let file = format!("lib{alias}/items{id}.mul");
        let entry = format!("import m{alias} from '{file}';halt m{alias}.unpack();");
        let text = module(count, &"\n".repeat(lines));
        cli_case(&entry, &[(&file, &text)], &file, &text, &expression(count), true);
    }
}
