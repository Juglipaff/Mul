use super::*;
use mulc::sema::ErrorKind::{self, AmbiguousOverload, NoMatchingOverload};

fn reject(source: &str, kind: ErrorKind, call: &str) {
    let err = resolve("main.mul", source, &[]).err().expect("expected rejection");
    assert_eq!(err.kind, kind, "{source}: {err}");
    assert_eq!(&source[err.span], call, "{source}");
}

fn orders(a: &str, b: &str, body: &str) -> [String; 2] {
    [format!("{a}{b}{body}"), format!("{b}{a}{body}")]
}

#[test]
fn nested_result_selects_outer_overload_in_either_order() {
    for inner in orders(
        "fn inner(uint n)->bool{return n>0;}",
        "fn inner(bool b)->uint{return uint(b);}",
        "",
    ) {
        for outer in orders(
            "fn outer(bool b)->uint{return 10+uint(b);}",
            "fn outer(uint n)->uint{return 20+n;}",
            "halt outer(inner(callvalue()))*100+outer(inner(true));",
        ) {
            expect(&format!("{inner}{outer}"), &[
                (0, Returned(word(1021))), (7, Returned(word(1121))),
            ]);
        }
    }
}

#[test]
fn contextual_hex_literal_keeps_selected_representation() {
    for source in orders(
        "fn pick(address a,bool b)->uint{return balance(a);}",
        "fn pick(bytes data,uint n)->uint{return len(data)+n;}",
        "halt pick($echo,true)*100+pick($echo,callvalue());",
    ) {
        expect(&source, &[(3, Returned(word(12323)))]);
    }
}

#[test]
fn same_array_literal_can_have_distinct_shapes_at_neighboring_calls() {
    for source in orders(
        "fn pick(uint[2] xs,bool b)->uint{return xs[0];}",
        "fn pick(uint[] xs,bytes tag)->uint{return xs[1];}",
        "halt pick([callvalue(),9],true)*10+pick([callvalue(),9],0x);",
    ) {
        expect(&source, &[(4, Returned(word(49)))]);
    }
}

#[test]
fn failed_candidate_does_not_poison_nested_decode() {
    for source in orders(
        "fn pick(bool b,uint x)->uint{return 99;}",
        "fn pick(uint n,bool b)->uint{return n+1;}",
        "halt pick((uint256).decode(bytes(callvalue())),true);",
    ) {
        expect(&source, &[(2, Returned(word(3)))]);
    }
}

#[test]
fn argument_effects_execute_once_in_source_order() {
    let source = "fn tick()->uint{
            (bool ok,bytes r)=call($counter,0,0x);
            if(!ok){revert;}return uint(r);
        }
        fn pair(uint a,uint b,bytes c)->uint{return 99;}
        fn pair(uint a,uint b,bool c)->uint{return a*10+b;}
        halt pair(pair(tick(),tick(),true),tick(),true)*10+tick();";
    expect(source, &[(0, Returned(word(1234)))]);
}

#[test]
fn identical_names_and_offsets_in_imports_keep_separate_bindings() {
    let a = "export fn pick(uint x)->uint{return x+1;}export fn pick(bool b)->uint{return 0;}
        export fn run(uint n)->uint{return pick(pick(n));}";
    let b = a.replace("x+1", "x+2");
    let source = "import a from 'a.mul';import b from 'b.mul';
        halt a.run(callvalue())*100+b.run(callvalue());";
    let analysis = support::checked(source, &[("a.mul", a), ("b.mul", &b)]);
    let code = mulc::codegen::generate_typed(&analysis).expect("emit imported overloads");
    assert_eq!(execute(&code, 3), Returned(word(507)));
}

#[test]
fn outer_parameter_does_not_disambiguate_inner_call() {
    for source in orders(
        "fn pick(uint n)->bool{return true;}",
        "fn pick(sint n)->uint{return 1;}",
        "fn take(bool b)->bool{return b;}halt take(pick(1));",
    ) {
        reject(&source, AmbiguousOverload, "pick(1)");
    }
}

#[test]
fn inner_no_match_points_to_inner_call() {
    let source = "fn pick(uint n)->uint{return n;}fn pick(bool b)->uint{return 0;}
        halt pick(pick('bad'));";
    reject(source, NoMatchingOverload, "pick('bad')");
}

#[test]
fn valid_inner_call_does_not_hide_outer_mismatch() {
    let source = "fn pick(uint n)->bytes{return 0x;}fn pick(bool b)->bytes{return 0x;}
        halt pick(pick(true));";
    reject(source, NoMatchingOverload, "pick(pick(true))");
}

#[test]
fn only_in_range_candidate_can_win() {
    let max_uint = "115792089237316195423570985008687907853269984665640564039457584007913129639935";
    for source in orders(
        "fn pick(sint n)->uint{return 1;}",
        "fn pick(uint n)->uint{return 2;}",
        &format!("halt pick({max_uint});"),
    ) {
        expect(&source, &[(0, Returned(word(2)))]);
    }
}

fn nested(steps: &[bool]) -> (String, u128) {
    let mut expr = String::from("callvalue()");
    let mut delta = 0;
    for &flag in steps {
        let tag = if flag { "true" } else { "0x" };
        expr = format!("step({expr},{tag})");
        delta += if flag { 1 } else { 3 };
    }
    (expr, delta)
}

const BOOL_STEP: &str = "fn step(uint n,bool b)->uint{return n+1;}";
const BYTES_STEP: &str = "fn step(uint n,bytes b)->uint{return n+3;}";

proptest! {
    #![proptest_config(ProptestConfig { cases: 32, failure_persistence: None, ..Default::default() })]

    #[test]
    fn nested_dispatch_matches_model_across_orders(
        steps in prop::collection::vec(any::<bool>(), 1..=5),
        seed in any::<u32>(),
    ) {
        let (expr, delta) = nested(&steps);
        for source in orders(BOOL_STEP, BYTES_STEP, &format!("halt {expr};")) {
            expect(&source, &[(seed as u128, Returned(word(seed as u128 + delta)))]);
        }
    }

    #[test]
    fn neighboring_literal_contexts_are_independent(
        n in any::<u16>(), m in any::<u16>(), reverse in any::<bool>(),
    ) {
        let body = format!("halt pick({n},true)*100000+pick({m},0x);");
        let programs = orders(
            "fn pick(uint x,bool b)->uint{return x+1;}",
            "fn pick(sint x,bytes b)->uint{return uint(x)+2;}",
            &body,
        );
        let expected = (n as u128 + 1) * 100000 + m as u128 + 2;
        expect(&programs[usize::from(reverse)], &[(0, Returned(word(expected)))]);
    }

    #[test]
    fn invalid_outer_tag_always_reports_no_match(
        steps in prop::collection::vec(any::<bool>(), 1..=4), tag in any::<u16>(),
    ) {
        let (expr, _) = nested(&steps);
        let call = format!("step({expr},{tag})");
        for source in orders(BOOL_STEP, BYTES_STEP, &format!("halt {call};")) {
            reject(&source, NoMatchingOverload, &call);
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod performance {
    use super::*;
    use crate::resources::{compile, Expected};
    use tempfile::tempdir;

    #[test]
    fn increasing_depth_with_two_candidates_stays_within_budget() {
        let dir = tempdir().unwrap();
        for depth in [3, 10, 22] {
            let steps: Vec<_> = (0..depth).map(|i| i % 2 == 0).collect();
            let (expr, delta) = nested(&steps);
            let source = format!("{BOOL_STEP}{BYTES_STEP}halt {expr};");
            compile(dir.path(), &source, Expected::Value(7 + delta));
        }
    }

    #[test]
    fn more_candidates_with_shared_prefix_stay_within_budget() {
        let dir = tempdir().unwrap();
        let (expr, delta) = nested(&[true; 9]);
        for count in [2, 8, 24] {
            let mut source = String::new();
            for n in 1..count {
                source.push_str(&format!("fn step(uint x,uint[{n}] ys)->uint{{return 99;}}"));
            }
            source.push_str(&format!("{BOOL_STEP}halt {expr};"));
            compile(dir.path(), &source, Expected::Value(7 + delta));
        }
    }

    #[test]
    fn late_mismatch_reports_diagnostic_within_budget() {
        let dir = tempdir().unwrap();
        let (expr, _) = nested(&[false; 18]);
        let source = format!("{BOOL_STEP}{BYTES_STEP}halt step({expr},7);");
        compile(dir.path(), &source, Expected::Diagnostic("NoMatchingOverload"));
    }
}
