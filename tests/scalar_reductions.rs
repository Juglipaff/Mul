#[path = "common/runtime.rs"]
mod runtime;

use proptest::prelude::*;
use runtime::{Outcome::{Returned, Reverted}, execute_measured};

const SUM: &str = "uint i=callvalue(); uint s=0;
    while{if(i==0){break;} s=s+i;i=i-1;} halt s;";
const RECURSIVE: &str = "fn sum(uint i)->uint{if(i==0){return 0;} return i+sum(i-1);}
    halt sum(callvalue());";
const ROTATE: &str = "uint a=0;uint b=1;uint n=callvalue();
    while{if(n==0){break;}uint next=a+b;a=b;b=next;n=n-1;} halt a;";
const MULTIPLE: &str = "uint a=0;uint n=callvalue();uint b=0;
    while{if(n==0){break;}a=a+n;b=b+n*n;n=n-1;}halt a*1000000+b;";

fn cost(code: &[u8], n: u128, expected: u128) -> u64 {
    let (output, gas) = execute_measured(code, n, 20_000_000);
    assert_eq!(output, Returned([[0u8;16], expected.to_be_bytes()].concat()));
    gas
}

fn fibonacci(n: u128) -> u128 {
    (0..n).fold((0,1), |(a,b),_| (b,a+b)).0
}

fn totals(n: u128) -> u128 {
    (1..=n).map(|x| x*1_000_000 + x*x).sum()
}

fn sum(n: u128) -> u128 {
    n*(n+1)/2
}

#[test]
fn iterative_and_recursive_reductions_share_marginal_cost_budget() {
    let slope = |source| {
        let code = mulc::compile(source).unwrap();
        cost(&code, 64, sum(64)) - cost(&code, 0, 0)
    };
    let reference = slope(RECURSIVE);
    let actual = slope(SUM);
    assert!(actual <= reference + 64*2_000, "{actual} vs {reference}");
}

mod parallel_accumulators {
    use super::*;

    const SEPARATE_ROTATION: &str = "uint a=0;uint b=1;uint n=callvalue();
        while{if(n==0){break;}uint next=a+b;{a=b;}{b=next;}{n=n-1;}}halt a;";
    const SEPARATE_TOTALS: &str = "uint a=0;uint n=callvalue();uint b=0;
        while{if(n==0){break;}{a=a+n;}{b=b+n*n;}{n=n-1;}}halt a*1000000+b;";

    fn marginal(source: &str, expected: fn(u128) -> u128) -> [i128; 3] {
        let code = mulc::compile(source).unwrap();
        let start = i128::from(cost(&code, 1, expected(1)));
        [8,32,64].map(|n| i128::from(cost(&code, n, expected(n))) - start)
    }

    fn compare(source: &str, independent: &str, expected: fn(u128) -> u128) {
        let grouped = marginal(source, expected);
        let separate = marginal(independent, expected);
        eprintln!("8/32/64 rounds minus one: grouped {grouped:?}, independent {separate:?}");
        assert!(grouped.iter().zip(&separate).all(|(a,b)| a <= b),
            "grouped {grouped:?} exceeds independent {separate:?}");
    }

    fn budget(source: &str, expected: fn(u128) -> u128) {
        let measured = marginal(source, expected);
        let limits = [8i128,32,64].map(|n| (n-1)*23_000);
        assert!(measured.iter().zip(&limits).all(|(gas, cap)| gas <= cap),
            "8/32/64 rounds minus one: measured {measured:?}, limits {limits:?}");
    }

    #[test]
    fn rotation_compared_with_independent_updates() {
        compare(ROTATE, SEPARATE_ROTATION, fibonacci);
    }

    #[test]
    fn totals_compared_with_independent_updates() {
        compare(MULTIPLE, SEPARATE_TOTALS, totals);
    }

    #[test]
    fn rotation_marginal_budget() {
        budget(ROTATE, fibonacci);
    }

    #[test]
    fn totals_marginal_budget() {
        budget(MULTIPLE, totals);
    }
}

#[test]
fn sequential_dependencies_and_late_traps_preserve_program_order() {
    let src = "uint n=callvalue(); uint a=1; uint b=2;
        while{if(n==0){break;}a=a+b;b=b+a;n=n-1;}halt a*1000+b;";
    cost(&mulc::compile(src).unwrap(), 2, 8013);
    let src = "uint n=callvalue();uint a=0;uint b=0;
        while{if(n==0){break;}a=a+n;b=b+10/(n-1);n=n-1;}halt a+b;";
    let code = mulc::compile(src).unwrap();
    cost(&code, 0, 0);
    assert_eq!(runtime::execute(&code, 3), Reverted(vec![]));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]
    #[test]
    fn equivalent_reduction_forms_match_integer_model(n in 0u128..81) {
        for (source, expected) in [(SUM,sum(n)),(RECURSIVE,sum(n)),(ROTATE,fibonacci(n)),(MULTIPLE,totals(n))] {
            cost(&mulc::compile(source).unwrap(), n, expected);
        }
    }

    #[test]
    fn rotations_preserve_old_values_and_unrelated_locals(n in 0u128..32, seed in 0u128..4000) {
        let source = format!("uint a={seed};uint keep=callvalue()+9;uint b=7;uint c=2;uint n=callvalue();
            while{{if(n==0){{break;}}uint prior=a;a=b;b=c;c=prior;n=n-1;}}
            halt a*100000000+b*10000+c+keep;");
        let mut values = [seed,7,2];
        values.rotate_left((n%3) as usize);
        cost(&mulc::compile(&source).unwrap(), n, values[0]*100000000+values[1]*10000+values[2]+n+9);
    }
}

#[allow(dead_code)]
mod paired {
    include!("../benches/performance/main.rs");
    use super::{MULTIPLE, RECURSIVE, ROTATE, SUM, fibonacci, sum, totals};

    fn measure(source: &str, model: fn(u128) -> u128, env: &Env) -> [i64; 4] {
        let mut case = Case {
            name: "scalar loop".into(), source: source.into(), value: 0, expected: vec![],
            revert: false, calls: 0, hand: vec![], native: vec![],
        };
        let code = compile(&case, &BTreeMap::new());
        [0,1,16,64].map(|n| {
            case.value = n;
            case.expected = word(model(n));
            let (metrics, _) = env.measure(&case, "loop", Some(&code));
            eprintln!("{source} n={n} {metrics}");
            metrics["execution_gas"].as_i64().unwrap()
        })
    }

    fn rotation_programs() -> &'static [Vec<u8>;2] {
        static PROGRAMS: std::sync::OnceLock<[Vec<u8>;2]> = std::sync::OnceLock::new();
        PROGRAMS.get_or_init(|| {
            let (env, _, _) = Env::fixture();
            let pair = composite_controls::cases(&env).into_iter()
                .find(|case| case.name.starts_with("reduction/live_rotation/")).unwrap();
            [pair.source, pair.control].map(|source| mulc::compile(&source).unwrap())
        })
    }

    proptest::proptest! {
        #![proptest_config(proptest::test_runner::Config::with_cases(16))]
        #[test]
        fn runtime_guard_and_rotation_keep_all_live_bytes(
            start in 0u8..192, steps in 0u8..64, bytes in proptest::arbitrary::any::<[u8;4]>()
        ) {
            let value = u64::from_le_bytes([start,start+steps,bytes[0],bytes[1],bytes[2],bytes[3],0,0]);
            let mut expected = bytes;
            for _ in 0..steps {
                expected = [expected[1],expected[2],expected[0],expected[3]];
            }
            for code in rotation_programs() {
                super::cost(code, value.into(), u32::from_be_bytes(expected).into());
            }
        }
    }

    #[test]
    fn runtime_loop_guards_have_comparable_entry_and_marginal_cost() {
        let (env, _, _) = Env::fixture();
        let mut entries = BTreeMap::new();
        for pair in composite_controls::cases(&env) {
            if !pair.name.starts_with("reduction/live_rotation/") { continue; }
            let case = Case { name: pair.name, source: pair.source, value: pair.value, expected: pair.expected,
                revert: false, calls: 0, hand: vec![], native: vec![] };
            let rounds = ((case.value>>8)&255) as i64 - (case.value&255) as i64;
            let input = case.value>>16;
            let [guard, equality] = rotation_programs().each_ref().map(|code| {
                let (row, _) = env.measure(&case, "rotation", Some(code));
                eprintln!("{} {row}", case.name);
                [row["execution_gas"].as_i64().unwrap(), row["copied_bytes"].as_i64().unwrap(),
                    row["peak_frame_bytes"].as_i64().unwrap()]
            });
            if rounds == 0 {
                assert!(guard[0] <= equality[0]+20_000);
                entries.insert(input, [guard,equality]);
            } else {
                let [first, base] = entries[&input];
                assert!(guard[0]-first[0] <= equality[0]-base[0]+rounds*5_000);
                assert!(guard[1]-first[1] <= equality[1]-base[1]+rounds*128);
                assert!(guard[2] <= first[2]+1024);
            }
        }
        assert_eq!(entries.len(), 2);
    }

    #[test]
    fn entry_and_iteration_costs_are_separate_for_equivalent_loops() {
        let (env, _, _) = Env::fixture();
        let recursive = measure(RECURSIVE, sum, &env);
        let iterative = measure(SUM, sum, &env);
        assert!(iterative[0] <= recursive[0]+30_000);
        for i in 1..4 {
            let n = [0,1,16,64][i];
            assert!(iterative[i]-iterative[0] <= recursive[i]-recursive[0]+2_000*n+5_000);
        }
        for (source, model) in [(ROTATE, fibonacci as fn(u128)->u128), (MULTIPLE, totals)] {
            let equality = measure(source, model, &env);
            for guard in ["n<=0", "!(n>0)"] {
                let alternative = measure(&source.replace("n==0", guard), model, &env);
                assert!(alternative[0] <= equality[0]+20_000);
                let extra = alternative[3]-alternative[0] - (equality[3]-equality[0]);
                assert!(extra <= 64*5_000, "{guard}: {extra}");
            }
        }
    }
}

fn traversal(guard: &str) -> Vec<u8> {
    mulc::compile(&format!("uint[] xs=[1,3,5,7,9,11,13,15]; uint i=0; uint total=0;
        uint n=callvalue()&255; uint stop=callvalue()>>8;
        while{{if({guard}){{break;}}if(i==stop){{revert 'stop';}}
            total=total+xs[i];i=i+1;}}halt total;")).unwrap()
}

fn traversal_result(n: u128, stop: u128) -> runtime::Outcome {
    if stop < n && stop <= 8 {
        Reverted(vec![4,0,0,0,b's',b't',b'o',b'p'])
    } else if n > 8 {
        Reverted(vec![])
    } else {
        Returned([[0u8;16],(n*n).to_be_bytes()].concat())
    }
}

#[test]
fn traversal_guards_respect_stop_before_bounds_and_break_before_stop() {
    for guard in ["i==n", "i>=n", "!(i<n)"] {
        let code = traversal(guard);
        for (n, stop) in [(0,0),(8,8),(9,8),(10,9),(10,0),(7,6)] {
            assert_eq!(runtime::execute(&code, n | stop<<8), traversal_result(n,stop));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]
    #[test]
    fn equivalent_traversals_keep_first_failure(n in 0u128..13, stop in 0u128..13) {
        let expected = traversal_result(n, stop);
        for guard in ["i==n", "i>=n", "!(i<n)"] {
            let code = traversal(guard);
            prop_assert_eq!(&runtime::execute(&code, n | stop<<8), &expected);
        }
    }
}
