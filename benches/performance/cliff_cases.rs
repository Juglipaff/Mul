include!("generality.rs");
include!("cliff_metrics.rs");

use array_variants as arrays;
use layout_variants as layout;
use reply_variants as replies;
use scalar_variants as scalar;

const LARGE: &[usize] = &[1, 2, 4, 8, 16, 32, 64, 128];
const COUNTS: &[usize] = &[1, 2, 4, 8, 16, 32];
const SMALL: &[usize] = &[1, 2, 4, 8, 16];
const REMOVALS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
const ROW_EDGES: &[usize] = &[0, 1, 2, 4, 8, 15, 16, 17, 31, 32, 33, 63, 64, 65, 127, 128];
const WIDTH_EDGES: &[usize] = &[
    0, 1, 2, 4, 8, 16, 31, 32, 33, 63, 64, 65, 95, 96, 97, 127, 128, 129,
    159, 160, 161, 191, 192, 193, 223, 224, 225, 247, 248, 249, 254, 255,
];
const BYTES: &[usize] = &[0, 1, 2, 4, 8, 16, 31, 32, 33, 63, 64, 65, 128];
const DEFAULT_SEEDS: &[u16] = &[17, 94];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scale {
    Runtime,
    Generated,
}

struct Sweep {
    name: &'static str,
    scale: Scale,
    sizes: &'static [usize],
    output: Option<&'static str>,
    generate: fn(usize, usize) -> Variant,
}

impl Sweep {
    fn samples(&self, seed: u16) -> Vec<usize> {
        let mut sizes = self.sizes.to_vec();
        let last = *sizes.last().unwrap();
        let extra = sizes[0] + usize::from(seed) % (last - sizes[0] + 1);
        if let Err(index) = sizes.binary_search(&extra) {
            sizes.insert(index, extra);
        }
        sizes
    }

    fn family(&self) -> &str {
        self.name.split_once('/').unwrap().0
    }
}

fn batch(n: usize, seed: usize, shape: replies::Shape) -> replies::Batch {
    let widths: Vec<_> = (0..n).map(|i| [0, 1, 31, 32, 33, 63, 64, 65][(i + seed) % 8]).collect();
    replies::Batch::new(shape, &widths, seed as u8, seed % 2 == 1)
}

fn packing(seed: usize) -> layout::Packing {
    let tails = 2 + seed % 3;
    layout::Packing {
        tails, id: (seed / 3) % (tails + 1), nested: seed & 1 != 0,
        separate: seed & 2 != 0, external_width: false,
    }
}

fn four_tail(seed: usize) -> layout::Packing {
    layout::Packing {
        tails: 4, id: seed % 5, nested: true, separate: seed & 1 != 0, external_width: false,
    }
}

fn sweeps() -> Vec<Sweep> {
    use Scale::*;
    use arrays::{Column, History, Product};
    use layout::{Output, Switch};
    use replies::{Action, Shape};
    macro_rules! series {
        ($name:literal, $scale:ident, $sizes:expr, $output:expr, $generate:expr) => {
            Sweep { name: $name, scale: $scale, sizes: $sizes, output: $output, generate: $generate }
        };
    }
    let uint = Some("uint");
    let bytes = Some("bytes");
    vec![
        series!("addition/terms", Generated, COUNTS, uint, |n,s|
            scalar::addition("mixed", n, (s % 97) as u128, 37 + s % 23)),
        series!("addition/reassigned", Generated, COUNTS, uint, |n,s|
            scalar::addition("reassigned", n, (s % 43) as u128, 101)),
        series!("addition/late_division_failure", Generated, SMALL, uint, |n,s|
            scalar::checked_additions(n, (4*s + 3) as u128)),
        series!("reduction/iterations", Runtime, &ROW_EDGES[1..], uint, |n,s|
            scalar::reduction("helper", n as u128, s as u16, 2 + s % 2)),
        series!("recursion/unwind", Runtime, COUNTS, uint, |n,s|
            scalar::recursion("unwind", n as u128, s as u16)),
        series!("recursion/mutual", Runtime, COUNTS, uint, |n,s|
            scalar::recursion("mutual", n as u128, s as u16)),
        series!("input_bits/field_width", Generated, SMALL, uint, |n,s|
            scalar::input_bits("mask_first", n as u8, (s % 7) as u8, 0x9132_4576_dead_babe ^ s as u64)),
        series!("input_bits/high_word", Generated, SMALL, uint, |n,s|
            scalar::input_bits("high_word", n as u8, (s % 5) as u8, 0x9255_3178_dead_babe ^ s as u64)),
        series!("digest/split_bytes", Runtime, BYTES, uint, |n,s|
            scalar::digest("split", s % 12, n, n / 2, s as u8)),
        series!("digest/bad_split", Runtime, BYTES, uint, |n,s|
            scalar::digest("three_parts", s % 12, n, n + 1, s as u8)),
        series!("digest/shared_bytes", Runtime, BYTES, bytes, |n,s|
            scalar::digest("reuse", s % 12, n, n / 3, s as u8)),
        series!("scalar_bytes/window", Runtime, &BYTES[..11], bytes, |n,s|
            scalar::scalar_bytes("segments", s % 8, n, s as u32)),
        series!("scalar_bytes/checked_width", Runtime, &BYTES[..11], uint, |n,s|
            scalar::scalar_bytes("checked_runtime", s % 8, n, s as u32)),
        series!("growth/saved_rows", Runtime, &ROW_EDGES[1..], Some("Report"), |n,s|
            arrays::growth(n, 1, 0, 31 + s % 3, Product::TwoSnapshots, None)),
        series!("growth/call_replies", Runtime, SMALL, Some("Report"), |n,s|
            arrays::growth(n, 1, 0, 32, Product::Stream, Some((31 + s % 3, true)))),
        series!("scratch/iterations", Generated, COUNTS, Some("Trace"), |n,s|
            arrays::scratch(3 + s % 3, n, n, 31 + s % 3, 0x32, History::WithCopy)),
        series!("scratch/retained_width", Runtime, &BYTES[..12], Some("Trace"), |n,s|
            arrays::scratch(4, 9, 7, n, (s % 63 + 1) as u8, History::Reordered)),
        series!("cyclic/writes", Generated, COUNTS, Some("View"), |n,s|
            arrays::cyclic(4, 4, n, s & 1 != 0, true)),
        series!("snapshot/last_row", Generated, SMALL, Some("History"), |n,s|
            arrays::snapshot(n, n - 1, s as u8, s & 1 != 0, false)),
        series!("snapshot/static_failure", Generated, SMALL, Some("History"), |n,s|
            arrays::snapshot(n, n, s as u8, s & 1 != 0, false)),
        series!("snapshot/runtime_index", Generated, SMALL, Some("History"), |n,s|
            arrays::snapshot(n, n / 2, s as u8, s & 1 != 0, true)),
        series!("array_reduction/removals", Runtime, REMOVALS, Some("Result"), |n,s|
            arrays::reduction(16, n, if s & 1 == 0 { Column::Both } else { Column::Width }, true, true)),
        series!("packing/nested_rows", Runtime, LARGE, bytes, |n,s|
            packing(s).case(n, 31 + s % 3, 13, Output::Return)),
        series!("packing/four_tail_rows", Runtime, ROW_EDGES, bytes, |n,s|
            four_tail(s).case(n, 31 + s % 3, 13, Output::Return)),
        series!("packing/four_tail_width", Runtime, WIDTH_EDGES, bytes, |n,s|
            four_tail(s).case(8, n, 13, Output::Return)),
        series!("packing/hash_width", Runtime, BYTES, uint, |n,s|
            packing(s).case(5, n, 17, Output::Hash)),
        series!("packing/call_after_encode", Runtime, SMALL, bytes, |n,s|
            packing(s).case(n, 33, 7, Output::Echo)),
        series!("consecutive/rows", Runtime, COUNTS, bytes, |n,s|
            layout::consecutive(n, 31 + s % 3, 3, 1 + s % 3, s & 1 != 0, s & 2 != 0)),
        series!("ragged/remote_rows", Runtime, LARGE, uint, |n,s|
            layout::ragged(7, n, s % 7, 3, s & 1 != 0, true, false, true)),
        series!("staged/dispatch_rows", Generated, SMALL, None, |n,s| {
            let switch = if s & 1 == 0 { Switch::Sparse } else { Switch::Helper };
            layout::measurements(switch, n, 31 + s % 3, 3, 7).remove(2)
        }),
        series!("opaque/decoded_rows", Runtime, LARGE, uint, |n,s|
            batch(n, s, Shape::List).variant("opaque", "list", Action::Iterate, 0, false)),
        series!("opaque/reencode_rows", Runtime, LARGE, bytes, |n,s|
            batch(n, s, Shape::List).variant("opaque", "list", Action::Encode, 0, false)),
        series!("projection/contract_rows", Runtime, LARGE, uint, |n,s|
            batch(n, s, Shape::Groups).variant("projection", "groups", Action::Both, n - 1, false)),
        series!("projection/identity_rows", Generated, SMALL, uint, |n,s|
            batch(n, s, Shape::FixedGroups).variant("projection", "groups", Action::Both, n - 1, true)),
        series!("projection/edit_rows", Runtime, LARGE, bytes, |n,s|
            batch(n, s, Shape::Groups).variant("projection", "groups", Action::Edit, n / 2, false)),
        series!("projection/invalid_tail", Runtime, LARGE, uint, |n,s|
            batch(n, s, Shape::Groups).invalid("last", Action::Both, s % 5)),
        series!("deferred/later_calls", Generated, &[1, 2, 3, 4], uint, |n,s|
            replies::delayed(n, word((s % 2) as u128), None, true)),
        series!("deferred/late_failure", Generated, &[1, 2, 3, 4], uint, |n,s|
            replies::delayed(n, word((s % 2) as u128), Some(n), true)),
        series!("dispatch/options", Generated, SMALL, bytes, |n,s| {
            let tags: Vec<_> = (1..=n).map(|i| (i % 11) as u8).collect();
            replies::dispatch(&tags, 31, (s % 11) as u8, 31, s & 1 != 0)
        }),
    ]
}

fn bind_input(source: &str, helper: bool) -> String {
    assert!(source.contains("callvalue()"));
    if helper {
        format!("fn cliffInput()->uint{{return callvalue();}}\n{}", source.replace("callvalue()", "cliffInput()"))
    } else {
        format!("uint cliffInput=callvalue();\n{}", source.replace("callvalue()", "cliffInput"))
    }
}

fn rewrite_statements(source: &str, output: Option<&str>, guards: bool, invert: bool) -> String {
    use mulc::lexer::{lex, Token as T};
    let tokens = lex(source).expect("generated source");
    let mut replacements = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        if guards && token.value == T::If {
            let open = (i + 1..tokens.len()).find(|&j| tokens[j].value == T::LBrace).unwrap();
            assert_eq!(tokens[i + 1].value, T::LParen);
            assert_eq!(tokens[open - 1].value, T::RParen);
            let condition = &source[tokens[i + 1].span.end..tokens[open - 1].span.start];
            let name = format!("cliffGuard{i}");
            let guard = if invert {
                format!("if(!{name}){{}}else")
            } else {
                format!("if({name})")
            };
            replacements.push((token.span.start..tokens[open].span.start,
                format!("bool {name}={condition};{guard}")));
        }
        if token.value == T::Halt && let Some(ty) = output {
            let end = tokens[i+1..].iter().find(|t| t.value == T::Semi).unwrap().span.start;
            let expression = &source[token.span.end..end];
            replacements.push((token.span.start..end,
                format!("{ty} cliffResult{i}={expression};halt cliffResult{i}")));
        }
    }
    if guards {
        assert!(!tokens.iter().any(|t| t.value == T::Else), "expected one-sided guards");
    }
    let mut rewritten = source.to_owned();
    for (range, text) in replacements.into_iter().rev() {
        rewritten.replace_range(range, &text);
    }
    rewritten
}

fn alternative(sweep: &Sweep, n: usize, s: usize, base: &Variant) -> Option<String> {
    let variant = match sweep.name {
        "addition/terms" => scalar::addition("temporary", n, (s % 97) as u128, 37 + s % 23),
        "input_bits/field_width" => scalar::input_bits("commute", n as u8, (s % 7) as u8,
            0x9132_4576_dead_babe ^ s as u64),
        "input_bits/high_word" => scalar::input_bits("mixed_words", n as u8, (s % 5) as u8,
            0x9255_3178_dead_babe ^ s as u64),
        "digest/split_bytes" => scalar::digest("three_parts", s % 12, n, n / 2, s as u8),
        "recursion/mutual" => scalar::recursion("accumulator", n as u128, s as u16),
        "snapshot/last_row" | "snapshot/static_failure" => {
            let index = if base.revert { n } else { n - 1 };
            let replacement = if base.revert { "len(live)" } else { "len(live)-1" };
            return Some(base.source.replace(&format!("uint pos={index};"), &format!("uint pos={replacement};")));
        }
        "scalar_bytes/window" => {
            let tail = hex::encode([0xfa; 7]);
            return Some(format!("bytes pair=concat(bytes(callvalue()),bytes(callvalue()+7));
                halt slice(concat(pair,0x{tail}),{},callvalue()&255);", s % 8));
        }
        "projection/contract_rows" => return Some(base.source.replace(
            "halt rows[1][index].id+len(rows[1][index].memo);",
            "Item selected=rows[1][index];halt len(selected.memo)+selected.id;")),
        "projection/edit_rows" => return Some(base.source.replace(
            "rows[1][index].id=rows[1][index].id+1;",
            "uint oldId=rows[1][index].id;rows[1][index].id=1+oldId;")),
        _ => return None,
    };
    assert_eq!(variant.value, base.value);
    assert_eq!(variant.expected, base.expected);
    assert_eq!(variant.revert, base.revert);
    assert_eq!(variant.hand, base.hand);
    Some(variant.source)
}

fn compose_bindings(source: &str, seed: u16) -> String {
    let mut prefix = String::new();
    let mut expr = "callvalue()".to_owned();
    for index in 0..=usize::from((seed >> 4) & 3) {
        let name = format!("cliffStep{index}");
        match seed >> (6 + index * 2) & 3 {
            0 => {
                prefix.push_str(&format!("uint {name}={expr};"));
                expr = name;
            }
            1 => {
                prefix.push_str(&format!("fn {name}(uint v)->uint{{return v;}}"));
                expr = format!("{name}({expr})");
            }
            2 => {
                prefix.push_str(&format!("uint {name}={expr};"));
                expr = format!("({name}+0)");
            }
            _ => {
                prefix.push_str(&format!("fn {name}(uint v)->uint{{uint savedValue=v;return savedValue;}}"));
                expr = format!("{name}({expr})");
            }
        }
    }
    prefix + &source.replace("callvalue()", &expr)
}

type Sources = BTreeMap<&'static str, String>;

fn sources(sweep: &Sweep, n: usize, seed: u16, base: &Variant) -> Sources {
    let source = &base.source;
    let mut forms = BTreeMap::from([
        ("original", source.clone()),
        ("control", base.control.clone()),
        ("input_helper", bind_input(source, true)),
        ("input_local", bind_input(source, false)),
    ]);
    let guarded = rewrite_statements(source, None, true, false);
    if guarded != *source {
        forms.insert("named_guards", guarded);
        forms.insert("swapped_arms", rewrite_statements(source, None, true, true));
    }
    if sweep.output.is_some() {
        forms.insert("result_local", rewrite_statements(source, sweep.output, false, false));
    }
    let other = alternative(sweep, n, usize::from(seed), base);
    let start = other.as_ref().unwrap_or(source);
    let mixed = rewrite_statements(start, sweep.output, true, seed & 4 != 0);
    forms.insert("combined", bind_input(&mixed, seed & 8 != 0));
    forms.insert("composed", compose_bindings(if seed & 0x4000 == 0 { source } else { &mixed }, seed));
    if let Some(alt) = other {
        forms.insert("restructured", alt);
    }
    assert_eq!(forms.values().collect::<BTreeSet<_>>().len(), forms.len(),
        "{} size {n}: duplicate or ineffective rewrite", sweep.name);
    forms
}
