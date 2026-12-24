const CLIFF_METRICS: [&str; 2] = ["execution_gas", "tx_gas"];
const GAS_FACTOR: u128 = 3;

#[derive(Default)]
struct Point {
    size: usize,
    revert: bool,
    costs: BTreeMap<&'static str, Value>,
}

impl Point {
    fn forms(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.costs.keys().copied().filter(|key| !matches!(*key, "hand" | "control_hand"))
    }

    fn reference(&self, form: &str) -> &'static str {
        if form == "control" && self.costs.contains_key("control_hand") {
            "control_hand"
        } else {
            "hand"
        }
    }

    fn gas(&self, form: &str, metric: &str) -> u64 {
        self.costs[form][metric].as_u64().unwrap()
    }

    fn compare_forms(&self, metric: &str, findings: &mut Vec<Value>) {
        let fastest = self.forms().filter(|&form| self.reference(form) == "hand")
            .min_by_key(|&form| self.gas(form, metric));
        for form in self.forms() {
            let reference = self.reference(form);
            let peer = fastest.filter(|_| reference == "hand");
            for (kind, against) in [("handwritten", Some(reference)), ("equivalent", peer)] {
                let Some(against) = against else { continue };
                let actual = self.gas(form, metric);
                let baseline = self.gas(against, metric);
                if exceeds(actual, baseline) {
                    findings.push(json!({
                        "kind": kind, "metric": metric, "size": self.size, "form": form,
                        "gas": actual, "against": against, "baseline": baseline,
                    }));
                }
            }
        }
    }
}

fn exceeds(cost: u64, baseline: u64) -> bool {
    u128::from(cost) > GAS_FACTOR * u128::from(baseline)
}

fn accelerates(gas: [u64; 4]) -> bool {
    let [a, b, c, d] = gas;
    a < b && b < c && c < d && exceeds(c - b, b - a) && exceeds(d - c, c - b)
}

fn assess(points: &[Point]) -> Vec<Value> {
    let mut findings = Vec::new();
    for metric in CLIFF_METRICS {
        for (i, point) in points.iter().enumerate() {
            point.compare_forms(metric, &mut findings);
            for form in point.forms() {
                let reference = point.reference(form);
                let compatible = |p: &Point| {
                    p.revert == point.revert && p.costs.contains_key(form)
                        && p.reference(form) == reference
                };
                if let Some(next) = points.get(i + 1).filter(|p| compatible(p)) {
                    let a = point.gas(form, metric);
                    let b = next.gas(form, metric);
                    let x = point.gas(reference, metric);
                    let y = next.gas(reference, metric);
                    let relative = b > a && u128::from(b) * u128::from(x)
                        > (u128::from(a) * u128::from(y)).saturating_mul(GAS_FACTOR);
                    let abrupt = next.size <= point.size.saturating_mul(2).max(1)
                        && exceeds(b, a) && !exceeds(y, x);
                    if abrupt || relative {
                        findings.push(json!({
                            "kind": "jump", "metric": metric, "form": form, "against": reference,
                            "sizes": [point.size, next.size], "gas": [a,b], "baseline": [x,y],
                        }));
                    }
                }
                if point.size == 0 { continue; }
                let Some(last) = point.size.checked_mul(8) else { continue };
                let Ok(end) = points.binary_search_by_key(&last, |p| p.size) else { continue };
                let window = &points[i..=end];
                if !window.iter().all(compatible) { continue; }
                let sizes = [point.size, point.size * 2, point.size * 4, last];
                let [Some(a), Some(b), Some(c), Some(d)] = sizes.map(|size|
                    window.iter().find(|p| p.size == size)) else { continue };
                let costs = |role: &str| [a,b,c,d].map(|p| p.gas(role, metric));
                let gas = costs(form);
                let baseline = costs(reference);
                if accelerates(gas) && !accelerates(baseline) {
                    findings.push(json!({
                        "kind": "acceleration", "metric": metric, "form": form,
                        "against": reference, "sizes": sizes, "gas": gas, "baseline": baseline,
                    }));
                }
            }
        }
    }
    findings
}

fn compact_cost(mut value: Value) -> Value {
    for metric in CLIFF_METRICS {
        assert!(value[metric].as_u64().is_some_and(|cost| cost > 0), "invalid {metric}");
    }
    value["program"].as_object_mut().unwrap().remove("static_opcodes");
    value
}

fn attempt<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|payload| {
        if let Some(msg) = payload.downcast_ref::<String>() {
            msg.clone()
        } else {
            payload.downcast_ref::<&str>().copied().unwrap_or("unknown panic").to_owned()
        }
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Status {
    Completed,
    OutOfGas,
    Invalid,
}

fn record_capacity(
    size: usize, fork: SpecId, outcomes: &BTreeMap<&str, Status>,
    capacity: &mut Vec<Value>, invalid: &mut Vec<Value>,
) {
    if !outcomes.values().any(|&s| s == Status::OutOfGas) { return; }
    let fork = match fork {
        SpecId::PRAGUE => "Prague",
        SpecId::CANCUN => "Cancun",
        _ => unreachable!(),
    };
    let mut labels = BTreeMap::new();
    for (&form, &status) in outcomes {
        let label = match status {
            Status::Completed => "completed",
            Status::Invalid => "invalid",
            Status::OutOfGas => {
                invalid.push(json!({
                    "size": size, "fork": fork, "form": form, "gas_limit": Fixture::BEHAVIOR_LIMIT,
                    "kind": "out_of_gas", "error": "transaction gas limit exhausted",
                }));
                "out_of_gas"
            }
        };
        labels.insert(form, label);
    }
    capacity.push(json!({
        "size": size, "fork": fork, "gas_limit": Fixture::BEHAVIOR_LIMIT, "outcomes": labels,
    }));
}

fn measure_sample(
    programs: &Programs, base: &Variant, forms: &Sources, size: usize,
    invalid: &mut Vec<Value>, capacity: &mut Vec<Value>,
) -> (Point, BTreeMap<&'static str, Value>) {
    let input = Input {
        name: base.key(), value: base.value, expected: base.expected.clone(),
        calls: base.calls, revert: base.revert, source: base.source.clone(),
        native: Vec::new(), hand: Vec::new(),
    };
    let env = fixture();
    let expected_calls = base.trace.as_ref().map(|trace| {
        trace.iter().map(|(target, amount, data)|
            (env.executor, Address::from(*target), U256::from(*amount), data.clone())
        ).collect::<Vec<_>>()
    });
    let mut cases: Vec<(&'static str, Result<Arc<[u8]>, String>)> = vec![
        ("hand", Ok(Arc::from(base.hand.as_deref().expect("missing handwritten program")))),
    ];
    if let Some(hand) = base.control_hand.as_deref() {
        cases.push(("control_hand", Ok(Arc::from(hand))));
    }
    let variants = [("original", &base.source), ("control", &base.control)].into_iter()
        .chain(forms.iter().filter_map(|(&form, source)|
            (!matches!(form, "original" | "control")).then_some((form, source))));
    for (form, source) in variants {
        cases.push((form, attempt(|| programs.get(source, &input.name))));
    }

    let mut validated = BTreeSet::new();
    let mut costs = BTreeMap::new();
    let mut errors = BTreeMap::new();
    for fork in [SpecId::PRAGUE, SpecId::CANCUN] {
        let mut outcomes = BTreeMap::new();
        let mut reference = None;
        for &(form, ref code) in &cases {
            let run = code.as_ref().map_err(Clone::clone).and_then(|code| attempt(|| {
                let Ok((cost, effects)) = env.measure_limited(
                    &input, form, Some(code), fork, &base.contracts, Fixture::BEHAVIOR_LIMIT,
                ) else { return None };
                if let Some(calls) = &expected_calls {
                    assert_eq!(&effects.calls, calls, "{}: ordered external calls", input.name);
                }
                if let Some(expected) = &reference {
                    assert_eq!(&effects, expected, "{}: {fork:?} effects", input.name);
                } else {
                    reference = Some(effects);
                }
                Some(compact_cost(cost))
            }));
            let status = match run {
                Ok(Some(cost)) => {
                    if fork == SpecId::PRAGUE {
                        validated.insert(form);
                    } else if validated.contains(form) {
                        costs.insert(form, cost);
                    }
                    Status::Completed
                }
                Ok(None) => Status::OutOfGas,
                Err(error) => {
                    errors.entry(form).or_insert(error);
                    Status::Invalid
                }
            };
            outcomes.insert(form, status);
        }
        record_capacity(size, fork, &outcomes, capacity, invalid);
    }
    for (form, error) in errors {
        invalid.push(json!({"size": size, "form": form, "error": error}));
    }
    let mut point = Point { size, revert: base.revert, ..Point::default() };
    let mut unpaired = BTreeMap::new();
    let hand = costs.contains_key("hand");
    let control = if base.control_hand.is_some() { costs.contains_key("control_hand") } else { hand };
    for (form, cost) in costs {
        let paired = match form {
            "hand" | "control_hand" => true,
            "control" => control,
            _ => hand,
        };
        if paired {
            point.costs.insert(form, cost);
        } else {
            unpaired.insert(form, cost);
        }
    }
    (point, unpaired)
}

#[cfg(test)]
fn measure_point(
    programs: &Programs, base: &Variant, forms: &Sources, size: usize, invalid: &mut Vec<Value>,
) -> Point {
    measure_sample(programs, base, forms, size, invalid, &mut Vec::new()).0
}

fn evaluate(sweep: &Sweep, seed: u16) -> Value {
    let programs = Programs::default();
    let mut points = Vec::new();
    let mut rows = Vec::new();
    let mut invalid = Vec::new();
    let mut capacity = Vec::new();
    let mut runtime = None;
    let mut inputs = BTreeSet::new();
    let sizes = sweep.samples(seed);
    for &size in &sizes {
        let result = attempt(|| {
            let base = (sweep.generate)(size, usize::from(seed));
            assert_eq!(base.family, sweep.family());
            assert!(base.hand.is_some(), "missing handwritten program");
            let forms = sources(sweep, size, seed, &base);
            if sweep.scale == Scale::Runtime {
                let shape = (forms.clone(), base.hand.clone(), base.control_hand.clone());
                if let Some(first) = &runtime {
                    assert!(first == &shape, "program changed during runtime sweep");
                } else {
                    runtime = Some(shape);
                }
                assert!(inputs.insert((base.value, base.contracts.clone())), "duplicate runtime input");
            }
            let (point, unpaired) = measure_sample(
                &programs, &base, &forms, size, &mut invalid, &mut capacity,
            );
            rows.push(json!({
                "size": size, "fixture": base.key(), "value": base.value.to_string(),
                "revert": base.revert, "output_bytes": base.expected.len(),
                "output_keccak": hex::encode(Keccak256::digest(&base.expected)),
                "costs": point.costs, "unpaired": unpaired,
            }));
            point
        });
        match result {
            Ok(point) => points.push(point),
            Err(error) => {
                invalid.push(json!({"size": size, "form": "fixture_or_baseline", "error": error}));
                points.push(Point { size, ..Point::default() });
            }
        }
    }
    json!({
        "name": sweep.name, "seed": seed, "scale": format!("{:?}", sweep.scale),
        "sizes": sizes, "rows": rows, "invalid": invalid, "findings": assess(&points),
        "gas_limit": Fixture::BEHAVIOR_LIMIT, "capacity": capacity,
    })
}

pub(super) fn run_cliffs() {
    let filter = std::env::var("MUL_BENCH_FILTER").unwrap_or_default();
    let seeds = match std::env::var("MUL_CLIFF_SEED") {
        Ok(value) => vec![value.parse::<u16>().expect("MUL_CLIFF_SEED must be 0..65535")],
        Err(std::env::VarError::NotPresent) => DEFAULT_SEEDS.to_vec(),
        Err(error) => panic!("MUL_CLIFF_SEED: {error}"),
    };
    let mut series = Vec::new();
    let mut invalid = 0;
    let mut exhausted = 0;
    let mut findings = 0;
    let mut measured = 0;
    for sweep in sweeps().iter().filter(|s| s.name.contains(&filter)) {
        for &seed in &seeds {
            let report = evaluate(sweep, seed);
            let errors = report["invalid"].as_array().unwrap().len();
            let flags = report["findings"].as_array().unwrap().len();
            let capped = report["capacity"].as_array().unwrap().len();
            for row in report["rows"].as_array().unwrap() {
                measured += row["costs"].as_object().unwrap().keys()
                    .filter(|key| !matches!(key.as_str(), "hand" | "control_hand")).count();
            }
            eprintln!("{} seed {seed}  {errors} invalid  {flags} findings  {capped} exhausted fork samples", sweep.name);
            exhausted += capped;
            invalid += errors;
            findings += flags;
            series.push(report);
        }
    }
    assert!(!series.is_empty(), "no sweeps matching {filter:?}");
    let report = json!({
        "behavior": "Prague", "gas": "Cancun", "factor": GAS_FACTOR,
        "gas_limit": Fixture::BEHAVIOR_LIMIT, "capacity": exhausted,
        "measured_forms": measured, "invalid": invalid, "findings": findings, "series": series,
    });
    println!("{report}");
    assert!(invalid == 0 && findings == 0, "{invalid} invalid comparisons, {findings} findings");
}
