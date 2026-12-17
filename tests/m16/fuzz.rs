use super::*;
use revm::primitives::hex;

fn cli(data: impl AsRef<[u8]>, expect: &str) -> Json {
    json!({"cli":hex::encode(data.as_ref()), "files":{}, "expect":expect})
}

fn valid(source: impl AsRef<[u8]>, n: u64) -> Json {
    let mut case = cli(source, "accept");
    case["answer"] = json!(n);
    case
}

#[test]
fn byte_streams_terminate_with_output_or_diagnostic() {
    campaign("bytes", prop::collection::vec(any::<u8>(), 0..512)
        .prop_map(|bytes| cli(bytes, "either")));
}

#[test]
fn invalid_utf8_never_publishes_partial_output() {
    campaign("utf8", (0usize..256, 0x80u8..=0xbf).prop_map(|(n, byte)| {
        let mut input = format!("// {}\nhalt 9;", "π".repeat(n)).into_bytes();
        input.push(byte);
        cli(input, "reject")
    }));
}

#[test]
fn token_mutations_have_a_bounded_outcome() {
    let token = prop::sample::select(vec!["uint", "x", "=", "0x", "00", "halt", "callvalue",
        "(", ")", "{", "}", "[", "]", ";", ",", "/*", "*/", "'", "λ", "\n", "-", "**", "!"]);
    campaign("tokens", prop::collection::vec(token, 0..80)
        .prop_map(|tokens| cli(tokens.join(" "), "either")));
}

#[test]
fn truncation_inside_required_expression_is_rejected() {
    campaign("truncation", (1usize..30, 0usize..30).prop_map(|(n, close)| {
        let src = format!("halt {}callvalue(){};", "(".repeat(n), ")".repeat(close % n));
        cli(src, "reject")
    }));
}

#[test]
fn semantic_mismatches_cannot_publish_output() {
    campaign("types", (any::<u16>(), 0u8..5).prop_map(|(n, kind)| {
        let body = match kind {
            0 => "bool b=x;halt b;",
            1 => "halt unknown(x);",
            2 => "uint[2] data=[x];halt data;",
            3 => "halt x+true;",
            _ => "bool b=(uint256).decode(bytes(x));halt b;",
        };
        cli(format!("uint x={n};{body}"), "reject")
    }));
}

#[test]
fn mixed_depth_programs_compute_or_report_limits() {
    campaign("depth", (1usize..513, 0u8..4).prop_map(|(n, kind)| {
        let (source, answer) = match kind {
            0 => (format!("halt callvalue(){};", "+1".repeat(n)), n as u64 + 7),
            1 => (format!("halt {}callvalue(){};", "(".repeat(n), ")".repeat(n)), 7),
            2 => (format!("fn unused(uint{} a){{halt len(a);}}halt 7;", "[]".repeat(n)), 7),
            _ => (format!("struct N {{N[] children;uint x;}}
                fn unused(N a)->uint{{return a{}.x;}}halt 7;", ".children[0]".repeat(n)), 7),
        };
        let mut case = valid(source, answer);
        if n > 16 { case["expect"] = json!("limit"); }
        case
    }));
}

#[test]
fn overload_depth_preserves_unique_match() {
    campaign("overloads", (1usize..18, any::<bool>()).prop_map(|(n, reverse)| {
        let a = "fn step(uint x,bool y)->uint{return x+1;}";
        let b = "fn step(uint x,bytes y)->uint{return x+2;}";
        let declarations = if reverse { format!("{b}{a}") } else { format!("{a}{b}") };
        let source = format!("{declarations}halt {}callvalue(){};",
            "step(".repeat(n), ",true)".repeat(n));
        valid(source, 7+n as u64)
    }));
}

#[test]
fn import_graphs_distinguish_chains_cycles_and_missing_files() {
    campaign("graphs", (1usize..12, 0u8..3).prop_map(|(n, kind)| {
        let mut case = valid("import first from 'm0.mul';halt first.run();", n as u64);
        if kind != 0 { case["expect"] = json!("reject"); }
        for i in 0..n {
            let next = if i+1 == n && kind == 1 { 0 } else { i+1 };
            let source = if i+1 == n && kind == 0 {
                "export fn run()->uint{return 1;}".to_owned()
            } else {
                format!("import dep from './m{next}.mul';export fn run()->uint{{return dep.run()+1;}}")
            };
            case["files"][format!("m{i}.mul")] = json!(source);
        }
        case
    }));
}

#[test]
fn truncated_json_imports_are_diagnostics() {
    let api = r#"[{"name":"read","type":"function","stateMutability":"view","inputs":[],"outputs":[]}]"#;
    campaign("abi-json", (0..api.len()).prop_map(move |end| {
        let mut case = cli("import api from 'api.json';halt 7;", "reject");
        case["files"]["api.json"] = json!(&api[..end]);
        case
    }));
}

#[test]
fn normalized_import_graphs_preserve_budget_and_identity() {
    campaign("identity", (1usize..8, any::<u16>()).prop_map(|(n, value)| {
        let source = format!("import a from 'lib.mul';import b from '{}lib.mul';
            a.Box item=b.Box({value});halt item.value;", "./".repeat(n));
        let mut case = valid(source, value.into());
        case["files"]["lib.mul"] = json!("export struct Box {uint value;}");
        case
    }));
}

#[test]
fn fixed_diagnostic_corpus() {
    for source in ["/*", "halt 0x1;", "halt 'unterminated;", "uint x=;", "break;",
        "struct A {A a;}", "halt missing;", "import dep from 'missing.mul';"] {
        check(&cli(source, "reject"));
    }
    check(&valid("\u{feff}// λ\nhalt callvalue();", 7));
}
