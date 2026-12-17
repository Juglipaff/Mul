use super::*;
use super::properties::{Op,Tree,trees};
use proptest::prelude::*;
use std::process::Command;
use std::sync::OnceLock;

const FIELDS: [&str;6] = ["transaction gas","execution gas","program bytes","calldata gas","EVM steps","peak frame bytes"];
type Cost = [u64;6];

fn cost(m: &Value) -> Cost {
    [&m["tx_gas"],&m["execution_gas"],&m["program"]["bytes"],&m["calldata_gas"],&m["steps"],&m["peak_frame_bytes"]]
        .map(|v| v.as_u64().expect("M13 metric"))
}

struct Fixture {
    env: Env,
    imports: BTreeMap<String,String>,
    workloads: BTreeMap<String,Case>,
    baseline: BTreeMap<String,Cost>,
    samples: BTreeMap<String,OnceLock<Sample>>,
}

struct Sample {
    current: Cost,
    hand: Cost,
    baseline: Cost,
}

fn fixture() -> &'static Fixture {
    static ONCE: OnceLock<Fixture> = OnceLock::new();
    ONCE.get_or_init(|| {
        let compiled = Command::new("node")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"),"/benches/m13/compile.cjs"))
            .output().expect("M13 needs Node.js and the sibling multicall4 checkout");
        assert!(compiled.status.success(),"{}",String::from_utf8_lossy(&compiled.stderr));
        let artifacts: Value = serde_json::from_slice(&compiled.stdout).unwrap();
        let imports = ["Asset","Router","Book"].into_iter()
            .map(|name| (format!("{name}.json"),artifacts[name]["abi"].to_string())).collect();
        let env = Env::new(&artifacts);
        let workloads: BTreeMap<_,_> = workloads::all(&env).into_iter()
            .map(|case| (case.name.clone(),case)).collect();
        let mut baseline = BTreeMap::new();
        for line in include_str!("m13.txt").lines().skip(1) {
            let mut columns = line.split_ascii_whitespace();
            let name = columns.next().unwrap();
            let values: Cost = std::array::from_fn(|_| columns.next().unwrap().parse().unwrap());
            assert!(columns.next().is_none());
            assert!(baseline.insert(name.to_owned(),values).is_none(),"duplicate {name}");
        }
        assert_eq!(baseline.len(),88);
        assert!(baseline.keys().eq(workloads.keys()),"M13 workload manifest changed");
        let samples = workloads.keys().map(|name| (name.clone(),OnceLock::new())).collect();
        Fixture {env,imports,workloads,baseline,samples}
    })
}

fn sample(name: &str) -> &'static Sample {
    use mulc::{lexer::lex,parser::parse,sema::analyze,codegen::generate_typed};
    let f = fixture();
    f.samples[name].get_or_init(|| {
        let case = &f.workloads[name];
        let ast = parse(&lex(&case.source).unwrap(),case.source.len()).unwrap();
        let ir = analyze(&ast,"main.mul",&f.imports).unwrap_or_else(|e| panic!("{name}: {e}"));
        let code = generate_typed(&ir).unwrap_or_else(|e| panic!("{name}: {e:#}"));
        let (_,expected) = f.env.measure(case,"Solidity",None);
        let (manual,reference) = f.env.measure(case,"handwritten",Some(&case.hand));
        let (actual,effects) = f.env.measure(case,"Mul",Some(&code));
        assert_eq!(reference,expected,"{name}: handwritten effects");
        assert_eq!(effects,expected,"{name}: Mul effects");
        Sample {current:cost(&actual),hand:cost(&manual),baseline:f.baseline[name]}
    })
}

fn budgets(name: &str, current: Cost, ceilings: Cost) -> Vec<String> {
    FIELDS.iter().enumerate().filter_map(|(i,field)| {
        (current[i]>ceilings[i]).then(|| format!("{name}: {field} {} exceeds {}",current[i],ceilings[i]))
    }).collect()
}

fn close_gap(name: &str, percent: u64) {
    let s = sample(name);
    let mut limits = s.baseline;
    for (i,limit) in limits.iter_mut().enumerate() {
        if i==5 { continue; }
        *limit -= (s.baseline[i].saturating_sub(s.hand[i])*percent).div_ceil(100);
    }
    let misses = budgets(name,s.current,limits);
    assert!(misses.is_empty(),"close {percent}% of M13 gap to handwritten V1\n{}\nM13 {:?}\nhand {:?}",
        misses.join("\n"),s.baseline,s.hand);
}

macro_rules! targets {
    ($($test:ident: $case:literal, $percent:literal;)+) => {$(
        #[test]
        fn $test() {
            close_gap($case,$percent);
        }
    )+};
}

targets! {
    direct_input: "identity",50;
    affine_arithmetic: "affine",50;
    affine_with_constant_subtrees: "affine_folded",50;
    checked_division: "divide",50;
    checked_division_failure: "divide_zero",50;
    explicit_locals: "affine_locals",25;
    function_body: "affine_function",25;
    conversion_boundary: "affine_guarded",25;
    loop_body: "sum/32",25;
    loop_with_live_locals: "fibonacci/32",25;
    repeated_function_arguments: "sum_calls/32",25;
    recursive_return_expression: "recursive/32",25;
}

#[test]
fn all_m13_workloads_preserve_results_and_stay_within_regression_limits() {
    let mut issues = Vec::new();
    for name in fixture().baseline.keys() {
        let s = sample(name);
        let mut limits = s.baseline;
        for (i,v) in limits.iter_mut().enumerate() {
            let slack = (*v*3).div_ceil(100);
            *v += match i {
                2 => slack.max(8),
                3 => slack.max(128),
                5 => slack.max(64),
                _ => slack,
            };
        }
        issues.extend(budgets(name,s.current,limits));
    }
    assert!(issues.is_empty(),"M13 regressions:\n{}",issues.join("\n"));
}

#[test]
fn folded_scalars_remain_as_cheap_as_their_literal_equivalents() {
    for (expr,literal,value) in [
        ("(2+3)*4","20",word(20)),
        ("(1<<255)>>255","1",word(1)),
        ("1+2<4","true",vec![1]),
        ("~uint(0)","-1",vec![255;32]),
    ] {
        let source = format!("halt {expr};");
        let reference = compile(&format!("halt {literal};"));
        let (actual,expected) = compare(&source,0,value,reference);
        let misses = budgets(&source,actual,expected);
        assert!(misses.is_empty(),"{}",misses.join("\n"));
    }
}

#[test]
fn loop_execution_cost_improves_after_removing_fixed_entry_cost() {
    for family in ["sum","fibonacci","sum_calls","recursive"] {
        let small = sample(&format!("{family}/0"));
        let large = sample(&format!("{family}/32"));
        let baseline = large.baseline[1]-small.baseline[1];
        let reference = large.hand[1]-small.hand[1];
        let current = large.current[1].saturating_sub(small.current[1]);
        let limit = baseline-(baseline-reference)/4;
        assert!(current<=limit,"{family}: 32-iteration execution delta {current}, ceiling {limit}, M13 {baseline}");
    }
}

fn compare(source: &str, input: u128, expected: Vec<u8>, hand: Vec<u8>) -> (Cost,Cost) {
    let env = &fixture().env;
    let case = Case {
        name:source.to_string(),source:source.to_string(),value:input,expected,hand,
        native:vec![],revert:false,calls:0,
    };
    let code = compile(source);
    let (reference,effects) = env.measure(&case,"reference",Some(&case.hand));
    let (actual,observed) = env.measure(&case,"Mul",Some(&code));
    assert_eq!(observed,effects,"{source}");
    (cost(&actual),cost(&reference))
}

fn tree_costs(tree: &Tree, input: u128) -> (Cost,Cost) {
    let source = format!("halt {};",tree.render("callvalue()"));
    compare(&source,input,tree.expected(input),tree.reference())
}

fn relative_budget(tree: &Tree, input: u128) {
    check_relative(&tree.render("callvalue()"),tree_costs(tree,input));
}

fn check_relative(source: &str, (actual,hand): (Cost,Cost)) {
    let limits = [
        21_000+3*(hand[0]-21_000)+10_000,
        3*hand[1]+8_000,
        3*hand[2]+128,
        3*hand[3]+2_000,
        3*hand[4]+2_500,
        hand[5]+512,
    ];
    let failures = budgets(source,actual,limits);
    assert!(failures.is_empty(),"{}\nhandwritten {hand:?}",failures.join("\n"));
}

fn direct(source: &str, operations: &[u8], payload: Vec<u8>) {
    let mut hand = operations.to_vec();
    hand.extend([0,0,0,0,8,0,0,0,0]);
    hand.extend((payload.len() as u32).to_be_bytes());
    hand.push(2);
    check_relative(source,compare(source,17,payload,hand));
}

#[test]
fn address_result_stays_near_direct_v1() {
    direct("halt caller();",&[21],vec![0x22;20]);
}

#[test]
fn comparison_result_stays_near_direct_v1() {
    direct("halt callvalue()<chainid();",&[22,15,0x2b],vec![1]);
}

#[test]
fn signed_difference_stays_near_direct_v1() {
    direct("halt sint(callvalue())-sint(chainid());",&[22,15,0x1f],signed(17-31337));
}

#[test]
fn distinct_environment_reads_stay_near_direct_v1() {
    direct("halt (timestamp()-chainid())*callvalue();",&[18,15,0x1f,22,0x20],word((1_700_000_000-31337)*17));
}

fn chain(n: usize, right: bool) -> Tree {
    (0..n).fold(Tree::Input,|node,i| {
        let other = Box::new(Tree::Constant((i+1) as u16));
        if right { Tree::Binary(Op::Sub,other,Box::new(node)) }
        else { Tree::Binary(Op::Sub,Box::new(node),other) }
    })
}

#[test]
fn marginal_expression_cost_scales_with_useful_work() {
    for right in [false,true] {
        let (short,small_ref) = tree_costs(&chain(2,right),123);
        let (long,large_ref) = tree_costs(&chain(18,right),123);
        for i in [1,2,4] {
            let extra = long[i].saturating_sub(short[i]);
            let reference = large_ref[i]-small_ref[i];
            assert!(extra<=3*reference,"right={right} marginal {} {extra}, hand {reference}",FIELDS[i]);
        }
        assert!(long[5]<=large_ref[5]+512,"right={right} peak {} vs hand {}",long[5],large_ref[5]);
    }
}

#[test]
fn balanced_trees_keep_both_operands_live_at_reasonable_cost() {
    let mut tree = Tree::Input;
    for op in [Op::Add,Op::Mul,Op::Sub,Op::Xor,Op::Or] {
        tree = Tree::Binary(op,Box::new(tree.clone()),Box::new(tree));
        relative_budget(&tree,17);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases:32, max_shrink_iters:32, failure_persistence:None, ..Default::default() })]

    #[test]
    fn generated_scalar_programs_stay_near_direct_v1(tree in trees(), input in any::<u64>()) {
        relative_budget(&tree,input.into());
    }

    #[test]
    fn generated_noncommutative_chains_have_bounded_cost(
        n in 3usize..19, right in any::<bool>(), input in any::<u64>()
    ) {
        relative_budget(&chain(n,right),input.into());
    }
}
