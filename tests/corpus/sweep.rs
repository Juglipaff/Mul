use super::*;

fn param(kind: &str, field: &Value) -> P {
    if let Some(inner) = kind.strip_suffix("[]") {
        return P::Array(Box::new(param(inner, field)));
    }
    match kind {
        "tuple" => P::Tuple(params(&field["components"])),
        "address" => P::Address,
        "bool" => P::Bool,
        "bytes" => P::Bytes,
        "string" => P::String,
        s if s.starts_with("bytes") => P::FixedBytes(s[5..].parse().unwrap()),
        s if s.starts_with("uint") => P::Uint(s[4..].parse().unwrap()),
        s if s.starts_with("int") => P::Int(s[3..].parse().unwrap()),
        _ => panic!("unhandled corpus type {kind}"),
    }
}

fn params(fields: &Value) -> Vec<P> {
    fields.as_array().unwrap().iter()
        .map(|f| param(f["type"].as_str().unwrap(), f)).collect()
}

struct Sample {
    ty: String,
    expr: String,
    token: T,
    exit: Vec<u8>,
}

fn sample(ty: &P, n: u8, defs: &mut String) -> Sample {
    let data = vec![n; 33];
    let (name, expr, token, exit) = match ty {
        P::Address => ("address", literal(&[n; 20]), addr(n), vec![n; 20]),
        P::Uint(_) => ("uint", n.to_string(), num(n.into()), word(n.into())),
        P::Int(256) => {
            let mut bytes = vec![255; 32];
            bytes[31] = 0u8.wrapping_sub(n);
            ("sint", format!("-{n}"), T::Int(ethabi::Int::from_big_endian(&bytes)), bytes)
        }
        P::Bool => ("bool", (n % 2 == 1).to_string(), T::Bool(n % 2 == 1), vec![n % 2]),
        P::Bytes => ("bytes", literal(&data), T::Bytes(data.clone()), framed(&data)),
        P::String => {
            let text = format!("Mul λ {n}");
            ("bytes", literal(text.as_bytes()), T::String(text.clone()), framed(text.as_bytes()))
        }
        P::FixedBytes(width) => {
            let raw = vec![n; *width];
            ("bytes", literal(&raw), T::FixedBytes(raw.clone()), framed(&raw))
        }
        P::Array(inner) => {
            let a = sample(inner, n, defs);
            let b = sample(inner, n + 1, defs);
            return Sample {
                ty: format!("{}[]", a.ty),
                expr: format!("[{},{}]", a.expr, b.expr),
                token: T::Array(vec![a.token, b.token]),
                exit: [2u32.to_le_bytes().to_vec(), a.exit, b.exit].concat(),
            };
        }
        P::Tuple(parts) => {
            let fields = samples(parts, n, defs);
            let name = format!("Record{}", defs.len());
            let body = fields.iter().enumerate().map(|(i,f)| format!("{} f{i};", f.ty))
                .collect::<Vec<_>>().join("");
            defs.push_str(&format!("struct {name} {{{body}}}"));
            let raw = fields.iter().flat_map(|f| f.exit.iter().copied()).collect::<Vec<_>>();
            return Sample {
                expr: format!("{name}({})", arguments(&fields)),
                ty: name,
                token: T::Tuple(fields.into_iter().map(|f| f.token).collect()),
                exit: if ty.is_dynamic() { framed(&raw) } else { raw },
            };
        }
        _ => panic!("unhandled corpus sample {ty}"),
    };
    Sample { ty: name.to_string(), expr, token, exit }
}

fn samples(types: &[P], n: u8, defs: &mut String) -> Vec<Sample> {
    types.iter().enumerate().map(|(i,ty)| sample(ty, n + i as u8, defs)).collect()
}

fn arguments(values: &[Sample]) -> String {
    values.iter().map(|v| v.expr.as_str()).collect::<Vec<_>>().join(",")
}

fn tokens(values: &[Sample]) -> Vec<T> {
    values.iter().map(|s| s.token.clone()).collect()
}

fn check_encoding(key: &str, receiver: &str, name: &str, types: &[P], constructor: bool) {
    let mut defs = String::new();
    let values = samples(types, 17, &mut defs);
    let args = tokens(&values);
    let mut source = format!("import api from 'item.json';{defs}");
    if !constructor {
        source.push_str(&format!("if(callvalue()==1){{halt {receiver}.selector;}}"));
    }
    source.push_str(&format!("halt {receiver}.encode({});", arguments(&values)));
    let code = compile(&source, &[("item.json", abi(key))]);
    let actual = unframe(execute(&code, 0));
    if constructor {
        assert_eq!(actual, encode(&args), "{key} {receiver}");
        assert_eq!(decode(types, &actual).unwrap(), args);
    } else {
        assert_eq!(unframe(execute(&code, 1)), short_signature(name, types), "{key} {receiver}");
        check_input(&actual, name, types, &args);
    }
}

fn check_decoding(key: &str, receiver: &str, name: &str, types: &[P], error: bool) {
    let mut defs = String::new();
    let values = samples(types, 35, &mut defs);
    let args = tokens(&values);
    let raw = if error { calldata(name, types, &args) } else { encode(&args) };
    let decode = format!("{receiver}.decode({})", literal(&raw));
    let body = match values.as_slice() {
        [] => format!("{decode};halt;"),
        [single] => format!("{} result={decode};halt result;", single.ty),
        many => {
            assert!(types.iter().all(|t| *t == P::Uint(256)));
            let names = (0..many.len()).map(|i| format!("v{i}")).collect::<Vec<_>>();
            let bindings = names.iter().map(|x| format!("uint {x}")).collect::<Vec<_>>().join(",");
            format!("({bindings})={decode};uint[{}] results=[{}];halt results;", many.len(), names.join(","))
        }
    };
    let expected = values.into_iter().flat_map(|v| v.exit).collect();
    run(key, &format!("{defs}{body}"), 0, Returned(expected));
}

fn sweep(key: &str, counts: [usize; 3], encoding: bool) {
    let entries: Vec<Value> = serde_json::from_str(abi(key)).unwrap();
    let mut seen = [0; 3];
    for item in entries {
        let kind = item["type"].as_str().unwrap();
        match kind {
            "function" => seen[0] += 1,
            "error" => seen[1] += 1,
            "constructor" => seen[2] += 1,
            "event" | "fallback" | "receive" => continue,
            _ => panic!("unexpected ABI item {item}"),
        }
        let name = item["name"].as_str().unwrap_or("constructor");
        let inputs = params(&item["inputs"]);
        let signature = inputs.iter().map(ToString::to_string).collect::<Vec<_>>().join(",");
        let receiver = format!("api.{name}({signature})");
        if encoding {
            check_encoding(key, &receiver, name, &inputs, kind == "constructor");
        } else if kind == "function" {
            check_decoding(key, &receiver, name, &params(&item["outputs"]), false);
        } else if kind == "error" {
            check_decoding(key, &receiver, name, &inputs, true);
        }
    }
    assert_eq!(seen, counts, "{key} functions, errors and constructors");
}

macro_rules! corpus {
    ($($module:ident => $key:literal, $counts:expr;)+) => {$(
        mod $module {
            #[test]
            fn selectors_calldata_and_constructor_arguments() {
                super::sweep($key, $counts, true);
            }

            #[test]
            fn return_values_and_error_payloads() {
                super::sweep($key, $counts, false);
            }
        }
    )+};
}

corpus! {
    usdc => "USDC", [55, 0, 0];
    usdt => "USDT", [32, 0, 1];
    erc721 => "BAYC", [37, 0, 1];
    weth => "WETH", [11, 0, 0];
    v2 => "Router02", [24, 0, 1];
    v3 => "SwapRouter", [17, 0, 1];
    pool => "Pool", [69, 12, 1];
    ens => "ENS", [13, 0, 1];
}
