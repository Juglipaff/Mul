#[allow(dead_code)]
#[path = "common/performance.rs"]
mod performance;

use performance::{Case, engine::Effects, fixture, metrics::Cost};
use revm::primitives::SpecId;

fn word(n: u128) -> Vec<u8> {
    ethabi::encode(&[performance::num(n)])
}

fn frame(data: &[u8]) -> Vec<u8> {
    [u32::try_from(data.len()).unwrap().to_le_bytes().as_slice(), data].concat()
}

fn compile(source: &str) -> Vec<u8> {
    mulc::compile(source).unwrap_or_else(|err| panic!("{err:#}\n{source}"))
}

fn case(label: &str, value: u128, expected: Vec<u8>, revert: bool, calls: usize) -> Case {
    Case {
        name: format!("{label} input={value}"), value, expected, revert, calls,
        source: String::new(), native: vec![], hand: vec![],
    }
}

fn behavior(input: &Case, code: &[u8], contracts: &[([u8; 20], Vec<u8>)]) -> Effects {
    fixture().env.measure_on(input, "behavior", Some(code), SpecId::PRAGUE, contracts).1
}

fn pure(input: &Case, code: &[u8]) {
    let effects = behavior(input, code, &[]);
    assert!(effects.calls.is_empty() && effects.logs.is_empty() && effects.storage.is_empty(),
        "{}: unexpected effects {effects:?}", input.name);
}

fn check(source: &str, value: u128, expected: Vec<u8>) {
    pure(&case(source, value, expected, false, 0), &compile(source));
}

fn reject(source: &str, value: u128, revert: Vec<u8>) {
    pure(&case(source, value, revert, true, 0), &compile(source));
}

fn compare(input: &Case, candidate: &[u8], reference: &[u8]) {
    let env = &fixture().env;
    let (actual, effects) = env.measure(input, "candidate", Some(candidate));
    let (baseline, expected) = env.measure(input, "reference", Some(reference));
    assert_eq!(effects, expected, "{}: different effects", input.name);
    let [tx, gas, bytes, ..] = Cost::read(&actual).0;
    let [base_tx, base_gas, base_bytes, ..] = Cost::read(&baseline).0;
    assert!(gas <= 3 * base_gas && tx <= 3 * base_tx,
        "{}: execution {gas} vs {base_gas}, transaction {tx} vs {base_tx}, limit 3×, bytes {bytes} vs {base_bytes}",
        input.name);
}

fn manual(label: &str, source: &str, reference: &[u8], value: u128, expected: Vec<u8>) {
    let input = case(label, value, expected, false, 0);
    let candidate = compile(source);
    pure(&input, &candidate);
    compare(&input, &candidate, reference);
}

fn budget(label: &str, source: &str, equivalent: &str, value: u128, expected: Vec<u8>) {
    assert_ne!(source.trim(), equivalent.trim(), "{label}: identical source");
    manual(label, source, &compile(equivalent), value, expected);
}

mod expressions {
    use super::*;
    use ethabi::{Token, Uint, encode};
    use performance::hand::Tape;
    use proptest::prelude::*;

    const RETURN: u8 = 2;
    const REVERT: u8 = 3;
    const DUP: u8 = 8;
    const CHAIN_ID: u8 = 15;
    const TIMESTAMP: u8 = 18;
    const CALLER: u8 = 21;
    const VALUE: u8 = 22;
    const ADD: u8 = 30;
    const SUB: u8 = 31;
    const MUL: u8 = 32;
    const DIV: u8 = 33;
    const EQ: u8 = 40;
    const AND: u8 = 46;
    const OR: u8 = 47;
    const XOR: u8 = 48;
    const SHL: u8 = 49;
    const SHR: u8 = 50;

    struct Expression {
        label: String,
        source: String,
        control: String,
        tape: Vec<u8>,
        input: u128,
        expected: Vec<u8>,
    }

    impl Expression {
        fn behavior(self) {
            check(&self.source, self.input, self.expected.clone());
            check(&self.control, self.input, self.expected);
        }

        fn handwritten(self) {
            manual(&self.label, &self.source, &self.tape, self.input, self.expected);
        }

        fn equivalent(self) {
            budget(&self.label, &self.source, &self.control, self.input, self.expected);
        }
    }

    fn additions(input: u128, shift: u16, spellings: &[u8], pivot: usize, change: u8) -> Expression {
        let mut source = format!("fn increase(uint n,uint v)->uint{{return n+3*(5+v);}}
            uint seed=callvalue()|(callvalue()<<{shift});
            uint operand=seed;uint total=seed-137;uint separate=9;");
        let count = spellings.len();
        let amount = shift & 255;
        let raw = Uint::from(input);
        let seed = raw | (raw << usize::from(amount));
        let mut operand = seed;
        let mut total = seed.overflowing_sub(Uint::from(137)).0;
        let mut separate = Uint::from(9);
        for (i, &spelling) in spellings.iter().enumerate() {
            if i == pivot {
                source.push_str(&format!("operand=operand+{change};"));
                operand = operand.overflowing_add(Uint::from(change)).0;
            }
            match spelling {
                0 => source.push_str("total=total+(operand+5)*3;"),
                1 => source.push_str("total=15+(3*operand+total);"),
                2 => source.push_str(&format!("uint term{i}=operand*3+15;total=term{i}+total;")),
                3 => source.push_str("total=increase(total,operand);"),
                _ => unreachable!(),
            }
            let delta = operand.overflowing_add(Uint::from(5)).0.overflowing_mul(Uint::from(3)).0;
            total = total.overflowing_add(delta).0;
            if i % 2 == 0 {
                source.push_str("separate=seed+separate;");
                separate = separate.overflowing_add(seed).0;
            }
        }
        source.push_str("halt total+separate;");
        let coefficient = 1 + 3*count + count.div_ceil(2);
        let offset = 9 + 15*count + 3*usize::from(change)*(count-pivot);
        let mut tape = Tape::default();
        tape.op(VALUE);
        let runtime = if amount == 0 {
            "callvalue()".to_string()
        } else {
            tape.op(VALUE);
            tape.number(amount.into());
            tape.op(SHL);
            tape.op(OR);
            format!("(callvalue()|(callvalue()<<{amount}))")
        };
        tape.number(coefficient as u128);
        tape.op(MUL);
        tape.number(offset as u128);
        tape.op(ADD);
        tape.number(137);
        tape.op(SUB);
        Expression {
            label: format!("interleaved additions shift={shift} forms={spellings:?} change={change} at={pivot}"),
            source, input, control: format!("halt {runtime}*{coefficient}+{offset}-137;"),
            expected: encode(&[Token::Uint(total.overflowing_add(separate).0)]),
            tape: tape.finish(0,32),
        }
    }

    #[test]
    fn reassociation_preserves_wrapping_and_the_exact_operand_change_point() {
        for (shift, value) in [(0,0), (127,17), (255,1), (256,31), (257,7), (511,255)] {
            for pivot in [0, 3, 6] {
                additions(value, shift, &[2,1,3,0,1,2], pivot, 11).behavior();
            }
        }
    }

    #[test]
    fn two_interleaved_sums_stay_close_to_a_runtime_affine_expression() {
        for n in [4, 11, 23] {
            let forms = (0..n).map(|i| (i%4) as u8).collect::<Vec<_>>();
            additions(103, 253, &forms, n/2, 7).handwritten();
        }
    }

    fn repeated(input: u128, checked: bool, uses: usize, rotate: usize) -> Expression {
        let mut tape = Tape::default();
        let raw = Uint::from(input);
        let (terms, common, failure) = if checked {
            tape.number(61403);
            tape.op(VALUE);
            tape.number(255);
            tape.op(AND);
            tape.range(DUP,32,32);
            tape.number(0);
            tape.op(EQ);
            let zero = tape.branch();
            tape.op(DIV);
            (["61403/(callvalue()&255)", "61403/(255&callvalue())", "term(callvalue())"],
                Uint::from(61403/(input&255)), Some(zero))
        } else {
            tape.op(VALUE);
            tape.number(97);
            tape.op(MUL);
            tape.number(53);
            tape.op(ADD);
            tape.op(VALUE);
            tape.number(3);
            tape.op(SHR);
            tape.op(XOR);
            tape.number(65535);
            tape.op(AND);
            let mixed = raw.overflowing_mul(Uint::from(97)).0.overflowing_add(Uint::from(53)).0;
            (["((callvalue()*97+53)^(callvalue()>>3))&65535",
                "65535&((callvalue()>>3)^(53+97*callvalue()))", "term(callvalue())"],
                (mixed ^ (raw >> 3usize)) & Uint::from(65535), None)
        };
        let mut source = "callvalue()".to_string();
        let mut control = source.clone();
        let mut expected = raw;
        tape.op(VALUE);
        for i in 0..uses {
            let constant = i*3+1;
            let term = terms[(i+rotate)%terms.len()];
            source = format!("(({source}+{constant})^({term}))");
            control = format!("(({control}+{constant})^shared)");
            expected = expected.overflowing_add(Uint::from(constant)).0 ^ common;
            tape.number(constant as u128);
            tape.op(ADD);
            tape.range(DUP,0,32);
            tape.op(XOR);
        }
        tape.range(RETURN,32,32);
        if let Some(zero) = failure {
            tape.mark(zero);
            tape.range(REVERT,0,0);
        }
        let helper = terms[0].replace("callvalue()", "x");
        Expression {
            label: format!("shared expression checked={checked} uses={uses} rotate={rotate}"),
            source: format!("fn term(uint x)->uint{{return {helper};}}halt {source};"),
            control: format!("uint shared={};halt {control};", terms[0]),
            input, expected: encode(&[Token::Uint(expected)]), tape: tape.0,
        }
    }

    #[test]
    fn repeated_work_in_distinct_xor_consumers_matches_a_single_runtime_evaluation() {
        for uses in [4, 9, 15] {
            repeated(0xfedc_ba98_7654_3210, false, uses, 1).handwritten();
        }
    }

    #[test]
    fn repeated_fallible_terms_preserve_the_first_check_and_reuse_the_result() {
        for uses in [4, 9, 15] {
            let case = repeated(257, true, uses, 2);
            reject(&case.source, 256, vec![]);
            reject(&case.control, 256, vec![]);
            case.handwritten();
        }
    }

    fn guarded_work(first: u8, second: u8, skip: bool, stop: bool, numerator: u16) {
        let value = u128::from(first) | (u128::from(second)<<8)
            | (u128::from(skip)<<16) | (u128::from(stop)<<17);
        let source = format!("uint d=callvalue()&255;uint total=0;
            if((callvalue()&65536)==0){{total={numerator}/d;total=total+{numerator}/d;}}
            if((callvalue()&131072)!=0){{revert 'boundary';}}
            d=(callvalue()>>8)&255;
            halt total+{numerator}/d+{numerator}/d;");
        if !skip && first == 0 {
            reject(&source, value, vec![]);
        } else if stop {
            reject(&source, value, frame(b"boundary"));
        } else if second == 0 {
            reject(&source, value, vec![]);
        } else {
            let n = u128::from(numerator);
            let before = if skip { 0 } else { n / u128::from(first) };
            check(&source, value, word(2*(before+n/u128::from(second))));
        }
    }

    #[test]
    fn changing_a_divisor_and_skipping_a_branch_preserve_the_first_failure() {
        for (first,second) in [(0,0),(0,7),(3,0),(3,7)] {
            for mode in 0..4 { guarded_work(first,second,mode&1!=0,mode&2!=0,97); }
        }
        for term in ["0*(17/d)", "(17/d)-(17/d)", "(17%d)^(17%d)"] {
            let source = format!("uint d=callvalue();halt {term};");
            reject(&source, 0, vec![]);
            check(&source, 5, word(0));
        }
    }

    fn changed_word(a: u8, b: u8, route: u8) {
        let input = u128::from(a) | (u128::from(b)<<8) | (u128::from(route)<<16);
        let source = "fn combine(uint a,uint b)->uint{return ((a*17+b)^(a<<4));}
            uint x=callvalue()&255;uint y=(callvalue()>>8)&255;
            uint old=combine(x,y);
            if((callvalue()&65536)!=0){x=x+127;}
            uint middle=(x<<4)^(y+17*x);
            if((callvalue()&131072)!=0){y=y+31;}
            uint last=combine(x,y);
            halt old|(middle<<16)|(last<<32);";
        let combine = |x:u128,y:u128| (x*17+y)^(x<<4);
        let (x,y) = (u128::from(a), u128::from(b));
        let left = x + if route&1!=0 { 127 } else { 0 };
        let right = y + if route&2!=0 { 31 } else { 0 };
        let expected = combine(x,y) | (combine(left,y)<<16) | (combine(left,right)<<32);
        check(source, input, word(expected));
    }

    #[test]
    fn common_values_expire_when_either_operand_changes_on_a_reaching_path() {
        for path in 0..4 { changed_word(255, 13, path); }
    }

    type Field = (u8, u16, u16);

    fn fields(input: u128, specs: &[Field;6], rotation: usize, reverse: bool) -> Expression {
        let mut source = String::from("fn extract(uint x,uint s,uint m)->uint{return (x>>s)&m;}
            uint raw=callvalue();uint high=raw<<192;uint actor=uint(caller());");
        let mut definitions = Vec::new();
        let mut result = Vec::new();
        let mut control = Vec::new();
        let mut tape = Tape::default();
        let mut expected = 0u128;
        for (i,&(width,offset,pattern)) in specs.iter().enumerate() {
            let (alias, operand, raw, pos) = match i {
                0 | 5 => {
                    tape.op(VALUE);
                    ("raw", "callvalue()", Uint::from(input), offset%128)
                }
                1 => {
                    tape.op(VALUE);
                    tape.number(192);
                    tape.op(SHL);
                    ("high", "(callvalue()<<192)", Uint::from(input)<<192usize, 192+offset%64)
                }
                2 => {
                    tape.address(CALLER);
                    ("actor", "uint(caller())", Uint::from_big_endian(&[0x22;20]), offset%160)
                }
                3 => {
                    tape.op(CHAIN_ID);
                    ("chainid()", "chainid()", Uint::from(31337), offset%15)
                }
                4 => {
                    tape.op(TIMESTAMP);
                    ("timestamp()", "timestamp()", Uint::from(1_700_000_000), offset%31)
                }
                _ => unreachable!(),
            };
            let shift = pos + (offset & 256);
            let mask = (u128::from(pattern) | 1 | (1u128 << (width-1))) & ((1u128<<width)-1);
            let expr = match (i+rotation)%4 {
                0 => format!("({alias}>>{shift})&{mask}"),
                1 => format!("{mask}&({alias}>>{shift})"),
                2 => format!("({alias}&({mask}<<{shift}))>>{shift}"),
                _ => format!("extract({alias},{shift},{mask})"),
            };
            definitions.push(format!("uint part{i}={expr};"));
            let destination = 16*i;
            result.push(format!("(part{i}<<{destination})"));
            control.push(format!("((({operand}>>{pos})&{mask})<<{destination})"));
            let field = ((raw >> usize::from(pos)) & Uint::from(mask)).low_u64();
            expected |= u128::from(field) << destination;
            if pos != 0 {
                tape.number(pos.into());
                tape.op(SHR);
            }
            tape.number(mask);
            tape.op(AND);
            if i != 0 {
                tape.number(destination as u128);
                tape.op(SHL);
                tape.op(OR);
            }
        }
        definitions.rotate_left(rotation%6);
        if reverse { definitions.reverse(); }
        definitions.insert(3, "uint flag=callvalue()&127;".into());
        source.push_str(&definitions.concat());
        source.push_str(&format!("halt {}|(flag<<96);", result.join("|")));
        tape.op(VALUE);
        tape.number(127);
        tape.op(AND);
        tape.number(96);
        tape.op(SHL);
        tape.op(OR);
        expected |= (input&127)<<96;
        Expression {
            label: format!("mixed fields {specs:?} rotation={rotation} reverse={reverse}"),
            source, input, expected: word(expected), tape: tape.finish(0,32),
            control: format!("halt {}|((callvalue()&127)<<96);", control.join("|")),
        }
    }

    const FIELDS: [Field;6] = [
        (3,4,7), (13,319,0x14ad), (9,157,0x1b9),
        (7,0,0x55), (16,7,0xaa55), (12,260,0xfff),
    ];

    #[test]
    fn overlapping_and_truncated_fields_keep_their_source_across_declaration_orders() {
        for rotation in 0..6 {
            for input in [0, 0xfedc_ba98_7654_3210] {
                fields(input, &FIELDS, rotation, rotation%2!=0).behavior();
            }
        }
    }

    #[test]
    fn reordered_mixed_width_fields_stay_close_to_direct_runtime_extraction() {
        for rotation in 0..6 {
            fields(0x0123_4567_89ab_cdef, &FIELDS, rotation, true).handwritten();
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20))]

        #[test]
        fn generated_operand_versions_match_wrapping_word_arithmetic(
            input in any::<u64>(), shift in any::<u16>(), forms in prop::collection::vec(0u8..4, 3..19),
            cut in any::<usize>(), change in any::<u8>(),
        ) {
            additions(input.into(), shift, &forms, cut%(forms.len()+1), change).behavior();
        }

        #[test]
        fn additive_cost_does_not_depend_on_helper_or_temporary_placement(
            input in any::<u64>(), shift in any::<u16>(), forms in prop::collection::vec(0u8..4, 5..19),
            cut in any::<usize>(), change in 1u8..=255,
        ) {
            additions(input.into(), shift, &forms, cut%(forms.len()+1), change).equivalent();
        }

        #[test]
        fn nonadjacent_arithmetic_uses_share_a_value_without_changing_the_fold(
            input in any::<u64>(), uses in 3usize..=13, rotate in 0usize..3,
        ) {
            repeated(input.into(), false, uses, rotate).equivalent();
        }

        #[test]
        fn successful_checked_divisions_can_be_shared_after_the_first_check(
            input in any::<u64>(), uses in 3usize..=13, rotate in 0usize..3,
        ) {
            repeated(u128::from(input)|1, true, uses, rotate).equivalent();
        }

        #[test]
        fn checked_reuse_never_crosses_a_skipped_or_reassigned_operand(
            first in prop_oneof![Just(0u8), any::<u8>()],
            second in prop_oneof![Just(0u8), any::<u8>()],
            skip in any::<bool>(), stop in any::<bool>(), numerator in any::<u16>(),
        ) {
            guarded_work(first, second, skip, stop, numerator);
        }

        #[test]
        fn changing_either_side_of_a_common_expression_keeps_earlier_results(
            a in any::<u8>(), b in any::<u8>(), path in 0u8..4,
        ) {
            changed_word(a, b, path);
        }

        #[test]
        fn generated_mixed_sources_match_independent_bit_selection(
            input in any::<u64>(), specs in prop::array::uniform6((1u8..=16, any::<u16>(), any::<u16>())),
            rotation in 0usize..12, reverse in any::<bool>(),
        ) {
            fields(input.into(), &specs, rotation, reverse).behavior();
        }

        #[test]
        fn mixed_field_costs_follow_width_and_source_instead_of_declaration_adjacency(
            input in any::<u64>(), specs in prop::array::uniform6((1u8..=16, any::<u16>(), any::<u16>())),
            rotation in 0usize..12, reverse in any::<bool>(),
        ) {
            fields(input.into(), &specs, rotation, reverse).equivalent();
        }
    }
}

mod recurrences {
    use super::*;
    use performance::hand::Tape;
    use proptest::prelude::*;
    use revm::primitives::U256;

    const REVERT: u8 = 3;
    const DUP: u8 = 8;
    const VALUE: u8 = 22;
    const ADD: u8 = 30;
    const SUB: u8 = 31;
    const MUL: u8 = 32;
    const DIV: u8 = 33;
    const EQ: u8 = 40;
    const AND: u8 = 46;
    const SHR: u8 = 50;

    #[derive(Debug, Clone, Copy)]
    enum Form {
        Cursor,
        Reverse,
        Rotated,
        CountDown,
        Formula,
    }

    fn progression(n: u128, start: u128, step: u128, seed: u128) -> u128 {
        n | (start << 6) | (step << 14) | (seed << 19)
    }

    fn program(form: Form, lanes: usize, shift: usize, negative: bool) -> String {
        let names = &["mass", "energy", "hits", "cost", "weight"][..lanes];
        let mut updates = [
            "mass=mass+x;", "energy=energy+x*x;", "hits=hits+1;",
            "cost=cost+(3*x+1);", "weight=weight+(x*x+x);",
        ][..lanes].to_vec();
        if matches!(form, Form::Reverse | Form::Rotated) { updates.reverse(); }
        let updates = updates.concat();
        let body = match form {
            Form::Cursor => format!("uint x=start;uint k=0;
                while{{if(n<=k){{break;}}{updates}x=x+step;k=1+k;}}"),
            Form::Reverse => format!("uint left=n;
                while{{if(left==0){{break;}}left=left-1;uint x=start+left*step;{updates}}}"),
            Form::Rotated => format!("uint k=0;if(n>0){{
                while{{uint x=step*k+start;{updates}k=k+1;if(k>=n){{break;}}}}
            }}"),
            Form::CountDown => format!("uint left=n;uint cursor=start;
                while{{if(!(left>0)){{break;}}uint x=cursor;cursor=cursor+step;
                    {updates}left=left-1;}}"),
            Form::Formula => {
                let expressions = ["mass=mass+linear;", "energy=energy+squares;", "hits=hits+n;",
                    "cost=cost+(3*linear+n);", "weight=weight+(squares+linear);"];
                format!("uint triangle=n*(n-1)/2;
                    uint power=n*(n-1)*(2*n-1)/6;
                    uint linear=n*start+step*triangle;
                    uint squares=n*start*start+2*start*step*triangle+step*step*power;
                    {}", expressions[..lanes].concat())
            }
        };
        let sign = if negative { "0-" } else { "" };
        let (record, exit) = if lanes == 1 {
            (String::new(), "halt mass;".to_owned())
        } else {
            let fields = names.iter().map(|name| format!("uint {name};")).collect::<String>();
            (format!("struct Moments {{{fields}uint label;}}"),
                format!("halt Moments({},label);", names.join(",")))
        };
        format!("{record}uint n=callvalue()&63;uint start={sign}((callvalue()>>6)&255);
            uint step=((callvalue()>>14)&31)<<{shift};uint seed=callvalue()>>19;
            uint mass=seed;uint label=callvalue()^29;uint energy=0-seed;
            uint hits=seed*3;uint cost=seed+4;uint weight=seed+5;{body}{exit}")
    }

    fn moments(value: u128, lanes: usize, shift: usize, negative: bool) -> Vec<u8> {
        let seed = U256::from(value >> 19);
        let mut x = U256::from((value >> 6) & 255);
        if negative { x = U256::ZERO.wrapping_sub(x); }
        let step = U256::from((value >> 14) & 31).wrapping_shl(shift);
        let mut totals = [seed, U256::ZERO.wrapping_sub(seed), seed * U256::from(3),
            seed + U256::from(4), seed + U256::from(5)];
        for _ in 0..(value & 63) {
            let square = x.wrapping_mul(x);
            totals[0] = totals[0].wrapping_add(x);
            totals[1] = totals[1].wrapping_add(square);
            totals[2] = totals[2].wrapping_add(U256::from(1));
            totals[3] = totals[3].wrapping_add(x.wrapping_mul(U256::from(3))).wrapping_add(U256::from(1));
            totals[4] = totals[4].wrapping_add(square).wrapping_add(x);
            x = x.wrapping_add(step);
        }
        let mut out: Vec<_> = totals[..lanes].iter().flat_map(|x| x.to_be_bytes::<32>()).collect();
        if lanes > 1 { out.extend(word(value ^ 29)); }
        out
    }

    #[test]
    fn loop_rotation_and_reversal_preserve_all_seeded_moments() {
        for (n, start, step, shift, negative, lanes) in [
            (0, 7, 3, 0, false, 5), (1, 9, 4, 0, true, 1), (7, 17, 0, 0, false, 2),
            (8, 1, 3, 127, true, 3), (9, 19, 5, 128, false, 4), (17, 3, 7, 255, true, 5),
        ] {
            let input = progression(n, start, step, 13);
            let expected = moments(input, lanes, shift, negative);
            for form in [Form::Cursor, Form::Reverse, Form::Rotated, Form::CountDown, Form::Formula] {
                check(&program(form, lanes, shift, negative), input, expected.clone());
            }
        }
    }

    fn signed_interval(value: u128, descending: bool) {
        let (start, guard, advance) = if descending {
            ("hi", "x<=lo", "x-delta")
        } else {
            ("lo", "x>=hi", "x+delta")
        };
        let source = format!("struct Fold {{sint total;sint prefix;sint finalIndex;}}
            sint lo=sint(callvalue()&31)-sint(16);sint hi=sint((callvalue()>>5)&31)-sint(16);
            sint delta=sint((callvalue()>>10)&3)+sint(1);
            sint x={start};sint total=-sint(callvalue()>>12);sint prefix=0;
            while{{if({guard}){{break;}}total=total+x;prefix=prefix+total;x={advance};}}
            halt Fold(total,prefix,x);");
        let lo = (value & 31) as i128 - 16;
        let hi = ((value >> 5) & 31) as i128 - 16;
        let step = ((value >> 10) & 3) as i128 + 1;
        let mut x = if descending { hi } else { lo };
        let mut total = -((value >> 12) as i128);
        let mut prefix = 0;
        while (descending && x > lo) || (!descending && x < hi) {
            total += x;
            prefix += total;
            x += if descending { -step } else { step };
        }
        let expected = [total, prefix, x].into_iter().flat_map(|n| {
            [vec![if n < 0 { 255 } else { 0 }; 16], n.to_be_bytes().to_vec()].concat()
        }).collect();
        check(&source, value, expected);
    }

    #[test]
    fn signed_nonunit_steps_stop_at_the_first_crossed_endpoint() {
        for reverse in [false, true] {
            for (lo, hi, stride) in [(0, 31, 4), (12, 20, 3), (17, 17, 1), (30, 1, 2)] {
                signed_interval(lo | (hi << 5) | ((stride - 1) << 10) | (19 << 12), reverse);
            }
        }
    }

    fn dependent_scan(value: u128, reverse: bool, prior: bool) {
        let term = if reverse { "n-1-i" } else { "i" };
        let updates = if prior {
            "carry=carry+total;total=total+part;"
        } else {
            "total=total+part;carry=carry+total;"
        };
        let source = format!("struct Scan {{uint total;uint carry;uint trace;uint taken;}}
            uint n=callvalue()&31;uint stop=(callvalue()>>5)&31;
            uint skip=(callvalue()>>10)&7;uint fault=(callvalue()>>13)&31;
            uint total=(callvalue()>>18)&255;uint quota=callvalue()>>26;
            uint carry=0;uint trace=0;uint i=0;
            while{{
                if(i==n||total>=quota){{break;}}uint k={term};
                if(k==stop){{break;}}i=i+1;if(k%5==skip){{continue;}}
                uint part=(k*17+3)/(k^fault);
                {updates}trace=(trace^k)*((1<<128)+3)+carry;
            }}
            halt Scan(total,carry,trace,i);");
        let n = value & 31;
        let mut total = (value >> 18) & 255;
        let mut carry = 0;
        let mut trace = U256::ZERO;
        let mut taken = 0;
        for i in 0..n {
            let k = if reverse { n - i - 1 } else { i };
            if total >= value >> 26 || k == (value >> 5) & 31 { break; }
            taken += 1;
            if k % 5 == (value >> 10) & 7 { continue; }
            let denominator = k ^ ((value >> 13) & 31);
            if denominator == 0 { return reject(&source, value, vec![]); }
            let before = total;
            total += (k * 17 + 3) / denominator;
            carry += if prior { before } else { total };
            let factor = U256::from(1).wrapping_shl(128) + U256::from(3);
            trace = (trace ^ U256::from(k)).wrapping_mul(factor).wrapping_add(U256::from(carry));
        }
        check(&source, value, [word(total), word(carry), trace.to_be_bytes::<32>().to_vec(), word(taken)].concat());
    }

    #[test]
    fn dependent_prefixes_and_late_failure_follow_only_the_visited_terms() {
        for (stop, skip, fault, quota, reverse, prior) in [
            (31, 6, 31, 1000, false, true), (31, 6, 31, 1000, true, false),
            (3, 6, 3, 1000, false, false), (31, 3, 3, 1000, true, true),
            (31, 6, 3, 1000, true, false), (31, 6, 6, 1, false, false),
        ] {
            let input = 12 | (stop << 5) | (skip << 10) | (fault << 13) | (3 << 18) | (quota << 26);
            dependent_scan(input, reverse, prior);
        }
    }

    #[derive(Clone)]
    struct Offer {
        units: u128,
        memo: Vec<u8>,
        price: u128,
    }

    fn table(rows: &[Offer]) -> Vec<u8> {
        let mut out = (rows.len() as u32).to_le_bytes().to_vec();
        for row in rows {
            out.extend(frame(&[word(row.units), frame(&row.memo), word(row.price)].concat()));
        }
        out
    }

    fn consume(size: usize, value: u128, front: bool, helper: bool) {
        let rows = (1..=size).map(|i| format!("Offer(base+{i},0x{},{})",
            "cd".repeat(i % 4), 5 + 3*i)).collect::<Vec<_>>().join(",");
        let index = if front { "0" } else { "len(live)-1" };
        let edit = if front { "live=slice(live,1,len(live)-1);" } else { "pop(live);" };
        let (declaration, update) = if helper {
            (format!("fn remove(Offer[] live)->Offer[]{{{edit}return live;}}"), "live=remove(live);")
        } else {
            (String::new(), edit)
        };
        let source = format!("struct Offer {{uint units;bytes memo;uint price;}}
            struct Receipt {{uint total;uint trace;Offer[] first;Offer[] saved;Offer[] remaining;}}
            {declaration}
            uint n=callvalue()&15;uint pick=(callvalue()>>4)&15;
            uint refill=(callvalue()>>8)&15;uint base=callvalue()>>12;
            Offer[] live=[{rows}];Offer[] first=live;Offer[] saved=live;
            uint i=0;uint total=base;uint trace=0;
            while{{
                if(i==n){{break;}}if(i==pick){{saved=live;}}
                Offer q=live[{index}];{update}
                total=total+q.units*q.price+len(q.memo);trace=trace*31+q.units;
                i=i+1;if(i==refill){{push(live,Offer(total+1,bytes(total),i+7));}}
            }}
            halt Receipt(total,trace,first,saved,live);");
        let base = value >> 12;
        let mut rows: Vec<_> = (1..=size).map(|i| Offer {
            units: base + i as u128, memo: vec![0xcd; i % 4], price: 5 + 3*i as u128,
        }).collect();
        let first = table(&rows);
        let mut saved = first.clone();
        let mut total = base;
        let mut trace = 0;
        for i in 0..(value & 15) {
            if i == (value >> 4) & 15 { saved = table(&rows); }
            if rows.is_empty() { return reject(&source, value, vec![]); }
            let q = if front { rows.remove(0) } else { rows.pop().unwrap() };
            total += q.units * q.price + q.memo.len() as u128;
            trace = trace*31 + q.units;
            if i + 1 == (value >> 8) & 15 {
                rows.push(Offer { units: total + 1, memo: word(total), price: i + 8 });
            }
        }
        check(&source, value, frame(&[word(total), word(trace), first, saved, table(&rows)].concat()));
    }

    #[test]
    fn refills_can_change_the_next_term_without_changing_a_saved_prefix() {
        for (front, helper) in [(true, true), (false, true), (false, false), (true, false)] {
            for (n, pick, refill) in [(0, 0, 1), (4, 1, 1), (4, 2, 4), (5, 3, 2), (5, 4, 0), (6, 3, 1)] {
                consume(4, n | (pick << 4) | (refill << 8) | (17 << 12), front, helper);
            }
        }
    }

    fn affine_reference() -> Vec<u8> {
        let mut t = Tape::default();
        t.op(VALUE);
        t.number(63);
        t.op(AND);
        t.range(DUP, 0, 32);
        t.number(1);
        t.op(SUB);
        t.range(DUP, 0, 32);
        t.op(MUL);
        t.number(2);
        t.op(DIV);
        t.op(VALUE);
        t.number(14);
        t.op(SHR);
        t.number(31);
        t.op(AND);
        t.op(MUL);
        t.range(DUP, 0, 32);
        t.op(VALUE);
        t.number(6);
        t.op(SHR);
        t.number(255);
        t.op(AND);
        t.op(MUL);
        t.op(ADD);
        t.op(VALUE);
        t.number(19);
        t.op(SHR);
        t.op(ADD);
        t.finish(32, 32)
    }

    #[test]
    fn affine_sum_with_runtime_start_and_stride_tracks_handwritten_gas() {
        let reference = affine_reference();
        for value in [progression(0, 17, 2, 31), progression(1, 19, 0, 5), progression(63, 255, 31, 99)] {
            pure(&case("affine sum", value, moments(value, 1, 0, false), false, 0), &reference);
        }
        for (form, n) in [(Form::Cursor, 31), (Form::Rotated, 17), (Form::Reverse, 47)] {
            let value = progression(n, 197, 11, 57);
            manual(&format!("affine sum {form:?}"), &program(form, 1, 0, false),
                &reference, value, moments(value, 1, 0, false));
        }
    }

    fn moment_budget(form: Form, lanes: usize, shift: usize, negative: bool, input: u128) {
        let label = format!("progression {form:?} accumulators={lanes} shift={shift} negative={negative}");
        budget(&label, &program(form, lanes, shift, negative), &program(Form::Formula, lanes, shift, negative),
            input, moments(input, lanes, shift, negative));
    }

    #[test]
    fn nonadjacent_moments_track_the_bounded_progression_formula() {
        moment_budget(Form::CountDown, 2, 0, false, progression(37, 21, 5, 12));
        moment_budget(Form::Rotated, 5, 0, false, progression(31, 8, 17, 93));
    }

    #[test]
    fn modular_moments_divide_only_the_bounded_index_products() {
        moment_budget(Form::Reverse, 3, 127, true, progression(33, 7, 13, 47));
        moment_budget(Form::Cursor, 4, 255, true, progression(17, 13, 9, 51));
    }

    const RATES: [(u128, u128); 9] = [
        (3, 7), (14, 5), (2, 9), (19, 2), (11, 2), (7, 11), (6, 7), (31, 4), (17, 3),
    ];

    fn tail_reference() -> Vec<u8> {
        let mut t = Tape::default();
        t.op(VALUE);
        t.number(15);
        t.op(AND);
        t.op(VALUE);
        t.number(4);
        t.op(SHR);
        t.range(DUP, 32, 32);
        let mut done = Vec::new();
        for (removed, &(offset, weight)) in RATES.iter().rev().enumerate() {
            t.range(DUP, 0, 32);
            t.number(removed as u128);
            t.op(EQ);
            done.push(t.branch());
            t.range(DUP, 32, 32);
            t.number(offset);
            t.op(ADD);
            t.number(weight);
            t.op(MUL);
            t.op(ADD);
        }
        t.range(DUP, 0, 32);
        t.number(RATES.len() as u128);
        t.op(EQ);
        done.push(t.branch());
        t.range(REVERT, 0, 0);
        for label in done { t.mark(label); }
        t.number(RATES.len() as u128);
        t.range(DUP, 0, 32);
        t.op(SUB);
        t.op(ADD);
        t.finish(64, 32)
    }

    fn tail_program() -> String {
        let rates = RATES.iter().map(|(offset, weight)| format!("Rate({weight},base+{offset})"))
            .collect::<Vec<_>>().join(",");
        format!("struct Rate {{uint units;uint price;}}
            uint base=callvalue()>>4;Rate[] rows=[{rates}];
            uint n=callvalue()&15;uint total=base;
            while{{if(n==0){{break;}}Rate last=rows[len(rows)-1];pop(rows);
                total=total+last.units*last.price;n=n-1;}}
            halt total+len(rows);")
    }

    #[test]
    fn weighted_tail_reference_covers_empty_partial_complete_and_excess_removal() {
        let reference = tail_reference();
        let source = compile(&tail_program());
        for (removed, seed) in [(0, 19), (1, 12), (4, 253), (9, 33), (10, 5)] {
            let valid = removed <= RATES.len();
            let expected = if valid {
                let sum = RATES.iter().rev().take(removed)
                    .map(|&(offset, weight)| (seed + offset) * weight).sum::<u128>();
                word(seed + sum + (RATES.len() - removed) as u128)
            } else { vec![] };
            let input = case("weighted suffix", (seed << 4) | removed as u128, expected, !valid, 0);
            pure(&input, &source);
            pure(&input, &reference);
        }
    }

    #[test]
    fn weighted_tail_reduction_tracks_a_runtime_handwritten_fold() {
        let value = (41u128 << 4) | 7;
        let seed = value >> 4;
        let kept = RATES.len() - (value & 15) as usize;
        let sum = RATES[kept..].iter().map(|&(offset, weight)| (seed + offset) * weight).sum::<u128>();
        manual("weighted suffix", &tail_program(), &tail_reference(), value, word(seed + sum + kept as u128));
    }

    #[test]
    fn a_live_snapshot_and_refill_track_one_nonmutating_scan_and_trim() {
        let program = |scan| format!("struct Result {{uint[] initial;uint[] current;}}
            uint seed=callvalue()>>3;uint n=callvalue()&7;
            uint[] data=[seed,seed+4,seed+7,seed+11,seed+2,seed+19,seed+3];
            uint[] initial=data;uint i=0;uint sum=seed;
            {scan}
            push(data,sum);halt Result(initial,data);");
        let scan = program("while{if(i==n){break;}sum=sum+data[len(data)-1];pop(data);i=i+1;}");
        let trim = program("while{if(i==n){break;}sum=sum+data[6-i];i=i+1;}data=slice(data,0,7-n);");
        let array = |items: &[u128]| {
            let mut bytes = (items.len() as u32).to_le_bytes().to_vec();
            bytes.extend(items.iter().copied().flat_map(word));
            bytes
        };
        for value in [245u128, 319] {
            let seed = value >> 3;
            let original = [0, 4, 7, 11, 2, 19, 3].map(|x| seed + x);
            let split = original.len() - (value & 7) as usize;
            let mut live = original[..split].to_vec();
            live.push(seed + original[split..].iter().sum::<u128>());
            budget("retained tail with refill", &scan, &trim, value,
                frame(&[array(&original), array(&live)].concat()));
        }
    }

    fn loop_form() -> impl Strategy<Value = Form> {
        prop_oneof![Just(Form::Cursor), Just(Form::Reverse), Just(Form::Rotated), Just(Form::CountDown)]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(16))]

        #[test]
        fn seeded_progressions_match_wrapping_iteration(
            form in loop_form(), lanes in 1usize..=5, n in 0u128..25, start in 0u128..256,
            step in 0u128..32, seed in 0u128..65536, shift in 0usize..256, negative in any::<bool>(),
        ) {
            let value = progression(n, start, step, seed);
            check(&program(form, lanes, shift, negative), value, moments(value, lanes, shift, negative));
        }

        #[test]
        fn signed_strides_observe_the_updated_prefix(value in any::<u16>(), reverse in any::<bool>()) {
            signed_interval(value.into(), reverse);
        }

        #[test]
        fn early_guards_and_skips_determine_which_divisions_execute(
            n in 0u128..21, stop in 0u128..22, skip in 0u128..7, fault in 0u128..22,
            seed in 0u128..32, quota in 0u128..300, reverse in any::<bool>(), prior in any::<bool>(),
        ) {
            let value = n | (stop << 5) | (skip << 10) | (fault << 13) | (seed << 18) | (quota << 26);
            dependent_scan(value, reverse, prior);
        }

        #[test]
        fn record_folds_preserve_the_actual_removal_and_refill_schedule(
            size in 1usize..8, n in 0u128..10, pick in 0u128..10, refill in 0u128..10,
            seed in 0u128..256, front in any::<bool>(), helper in any::<bool>(),
        ) {
            consume(size, n | (pick << 4) | (refill << 8) | (seed << 12), front, helper);
        }

        #[test]
        fn progression_cost_does_not_depend_on_counter_placement(
            form in loop_form(), lanes in 2usize..=5, n in 16u128..39, start in 0u128..256,
            step in 1u128..32, seed in 0u128..256,
        ) {
            moment_budget(form, lanes, 0, false, progression(n, start, step, seed));
        }
    }
}

mod functions {
    use super::*;
    use performance::hand::Tape;
    use proptest::prelude::*;
    use revm::primitives::U256;

    fn paired(scale: u128, inline: bool) -> String {
        let input = "uint a=callvalue()&255;uint b=(callvalue()>>8)&255;
            bool reverse=(callvalue()>>16)!=0;";
        if inline {
            return format!("{input}
                uint u=b+a*{scale};uint v=a+5;
                uint w=a+b*{scale};uint z=b+5;
                uint p=0;uint q=0;
                if(reverse){{p=7*v+u;}}else{{p=7*u+v;}}
                if(!reverse){{q=7*z+w;}}else{{q=7*w+z;}}
                halt (p+a)*257+q+b;");
        }
        format!("fn split(uint a,uint b)->(uint first,uint second){{
                a=a+b*{scale};return (a,b+5);
            }}
            fn join(bool swap,uint x,uint y)->uint{{
                if(swap){{return 7*y+x;}}return 7*x+y;
            }}
            fn combine(uint x,uint y,bool swap)->uint{{
                (uint left,uint right)=split(y,x);
                return join(swap,left,right)+x;
            }}
            {input}uint p=combine(a,b,reverse);uint q=combine(b,a,!reverse);
            halt p*257+q;")
    }

    fn paired_result(value: u128, scale: u128) -> Vec<u8> {
        let a = value & 255;
        let b = (value >> 8) & 255;
        let reverse = value >> 16 != 0;
        let combine = |x: u128, y: u128, swap: bool| {
            let pair = [y + x * scale, x + 5];
            let k = usize::from(swap);
            7 * pair[k] + pair[1 - k] + x
        };
        word(combine(a, b, reverse) * 257 + combine(b, a, !reverse))
    }

    #[test]
    fn nested_tuple_helpers_at_two_call_sites_keep_arguments_and_results_distinct() {
        let source = paired(11, false);
        for value in [0, 0x0109, 0x10a02, 0x1ffff] {
            check(&source, value, paired_result(value, 11));
        }
    }

    #[test]
    fn shared_helpers_stay_close_to_explicit_tuple_and_branch_logic() {
        for value in [0xff07, 0x10a02] {
            budget("nested tuple helpers", &paired(11, false), &paired(11, true),
                value, paired_result(value, 11));
        }
    }

    const ORDERS: [[usize; 3]; 6] = [
        [0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0],
    ];

    fn direct(order: usize, form: u8, helper: bool) -> String {
        let arrange = |args: [&str; 3]| ORDERS[order].map(|i| args[i]).join(",");
        let params = arrange(["uint x", "uint y", "uint n"]);
        let start = arrange(["seed", "seed+11", "depth"]);
        let mix = if helper { "mix(n,y,x)" } else { "x+3*y+n" };
        let update = arrange(["y", mix, "n-1"]);
        let next = format!("orbit({update})");
        let body = match form {
            0 => format!("if(n<=1){{return 5*x+y+n;}}return {next};"),
            1 => format!("if(n>1){{return {next};}}return 5*x+y+n;"),
            2 => format!("if(n<=1){{return 5*x+y+n;}}else{{return {next};}}"),
            _ => format!("if(n<2){{return 5*x+y+n;}}uint result={next};return result;"),
        };
        let leaf = if helper { "fn mix(uint count,uint b,uint a)->uint{return 3*b+a+count;}" } else { "" };
        format!("{leaf}fn orbit({params})->uint{{{body}}}
            uint seed=callvalue()>>8;uint depth=callvalue()&255;halt orbit({start});")
    }

    const DIRECT_LOOP: &str = "uint n=callvalue()&255;uint x=callvalue()>>8;uint y=x+11;
        while{if(n<=1){break;}uint old=x;x=y;y=old+3*y+n;n=n-1;}halt 5*x+y+n;";

    const MUTUAL: &str = "fn mix(uint count,uint b,uint a)->uint{return 3*b+a+count;}
        fn front(uint x,uint y,uint n)->uint{
            if(n<=1){return 5*x+y+n;}
            return back(n-1,mix(n,y,x),y);
        }
        fn back(uint n,uint y,uint x)->uint{
            if(n>1){return front(y,x+2*y+n,n-1);}
            return 5*y+x+n;
        }
        uint x=callvalue()>>8;uint n=callvalue()&127;
        if((callvalue()&128)!=0){halt back(n,x+11,x);}halt front(x,x+11,n);";

    const MUTUAL_LOOP: &str = "uint x=callvalue()>>8;uint y=x+11;uint n=callvalue()&127;
        bool second=(callvalue()&128)!=0;
        while{if(n<=1){break;}uint old=x;x=y;
            if(second){y=old+2*y+n;}else{y=old+3*y+n;}
            second=!second;n=n-1;
        }
        if(second){halt 5*y+x+n;}halt 5*x+y+n;";

    fn orbit_result(depth: u128, seed: u128, mutual: bool, mut second: bool) -> Vec<u8> {
        let (mut x, mut y) = (seed, seed + 11);
        for n in (2..=depth).rev() {
            let factor = if second { 2 } else { 3 };
            (x, y) = (y, x + factor * y + n);
            second = mutual && !second;
        }
        let base = if second { 5 * y + x } else { 5 * x + y };
        word(base + depth.min(1))
    }

    #[test]
    fn all_parameter_orders_use_old_arguments_for_the_entire_tail_step() {
        for order in 0..ORDERS.len() {
            let source = direct(order, (order % 4) as u8, order % 2 == 0);
            for n in [0, 1, 2, 7] {
                check(&source, n | 13 << 8, orbit_result(n, 13, false, false));
            }
        }
    }

    #[test]
    fn mutual_tail_calls_select_the_right_base_case_from_either_entry() {
        for second in [false, true] {
            for n in [0, 1, 2, 3, 8, 9] {
                let input = n | u128::from(second) << 7 | 37 << 8;
                check(MUTUAL, input, orbit_result(n, 37, true, second));
            }
        }
    }

    #[test]
    fn helper_and_reordered_tail_calls_stay_close_to_simultaneous_loop_updates() {
        for (order, form, helper) in [(3, 1, true), (1, 2, false), (4, 3, true)] {
            let label = format!("tail call order {order}, branch {form}");
            budget(&label, &direct(order, form, helper), DIRECT_LOOP, 24 | 17 << 8,
                orbit_result(24, 17, false, false));
        }
    }

    #[test]
    fn alternating_tail_calls_stay_close_to_an_iterative_state_machine() {
        for (n, second) in [(24, false), (25, true)] {
            let value = n | u128::from(second) << 7 | 29 << 8;
            budget("alternating tail calls", MUTUAL, MUTUAL_LOOP, value, orbit_result(n, 29, true, second));
        }
    }

    const OPS: [(&str, u8); 5] = [("+", 30), ("*", 32), ("&", 46), ("|", 47), ("^", 48)];

    fn recursive_fold(op: usize, swap: bool, helper: bool, reverse_guard: bool) -> String {
        let symbol = OPS[op].0;
        let call = "fold(seed,n-1)";
        let term = "(2*n+1)";
        let (a, b) = if swap { (call, term) } else { (term, call) };
        let (leaf, step) = if helper {
            (format!("fn combine(uint a,uint b)->uint{{return a{symbol}b;}}"),
                format!("combine({a},{b})"))
        } else {
            (String::new(), format!("{a}{symbol}{b}"))
        };
        let body = if reverse_guard {
            format!("if(n!=0){{return {step};}}return ~seed;")
        } else {
            format!("if(n==0){{return ~seed;}}return {step};")
        };
        format!("{leaf}fn fold(uint seed,uint n)->uint{{{body}}}
            halt fold(callvalue()>>8,callvalue()&255);")
    }

    fn fold_result(op: usize, count: u128, seed: u128) -> Vec<u8> {
        let result = (1..=count).fold(!U256::from(seed), |acc, i| {
            let term = U256::from(2 * i + 1);
            match op {
                0 => acc.wrapping_add(term),
                1 => acc.wrapping_mul(term),
                2 => acc & term,
                3 => acc | term,
                4 => acc ^ term,
                _ => unreachable!(),
            }
        });
        result.to_be_bytes::<32>().to_vec()
    }

    fn fold_tape(op: usize) -> Vec<u8> {
        const DUP: u8 = 8;
        const SWAP: u8 = 9;
        const VALUE: u8 = 22;
        const ADD: u8 = 30;
        const SUB: u8 = 31;
        const MUL: u8 = 32;
        const AND: u8 = 46;
        const EQ: u8 = 40;
        const NOT: u8 = 45;
        const SHR: u8 = 50;
        let mut t = Tape::default();
        t.op(VALUE);
        t.number(255);
        t.op(AND);
        t.op(VALUE);
        t.number(8);
        t.op(SHR);
        t.op(NOT);
        let head = t.0.len() as u32;
        t.range(DUP, 0, 32);
        t.number(0);
        t.op(EQ);
        let exit = t.branch();
        t.range(DUP, 0, 32);
        t.number(2);
        t.op(MUL);
        t.number(1);
        t.op(ADD);
        t.op(OPS[op].1);
        t.range(SWAP, 0, 32);
        t.number(1);
        t.op(SUB);
        t.range(SWAP, 0, 32);
        t.jump(head);
        t.mark(exit);
        t.finish(32, 32)
    }

    #[test]
    fn associative_unwinding_keeps_the_runtime_seed_and_wraps_at_word_width() {
        for op in 0..OPS.len() {
            for (count, seed) in [(0, 0), (1, 2), (9, 41)] {
                let source = recursive_fold(op, count % 2 != 0, op % 2 != 0, count == 9);
                check(&source, count | seed << 8, fold_result(op, count, seed));
            }
        }
    }

    #[test]
    fn legal_accumulators_stay_near_a_runtime_word_fold() {
        for op in 0..OPS.len() {
            let label = format!("recursive {} fold", OPS[op].0);
            let reference = fold_tape(op);
            let source = recursive_fold(op, op % 2 == 0, op % 2 != 0, true);
            for (count, seed) in [(12, 5), (23, 33)] {
                manual(&label, &source, &reference, count | seed << 8, fold_result(op, count, seed));
            }
        }
    }

    fn tail_failure(depth: u128, at: u128, mask: u128) {
        let source = "fn supply(uint n,uint x,uint slot)->uint{
                if(n==((callvalue()>>8)&255) && ((callvalue()>>16)&slot)!=0){revert slot*256+n;}
                return x;
            }
            fn turn(uint n,uint x,uint y,uint unused)->uint{
                if(n==0){return 257*x+y;}
                return turn(n-1,supply(n,y,1),supply(n,x+2,2),supply(n,x+y,4));
            }halt turn(callvalue()&255,3,11,0);";
        let value = depth | at << 8 | mask << 16;
        if (1..=depth).contains(&at) && mask != 0 {
            let first = mask & mask.wrapping_neg();
            return reject(source, value, word(first * 256 + at));
        }
        let (x, y) = (0..depth).fold((3u128, 11u128), |(x, y), _| (y, x + 2));
        check(source, value, word(257 * x + y));
    }

    #[test]
    fn recursive_arguments_fail_from_left_to_right_even_when_a_parameter_is_unused() {
        for (n, at, mask) in [(0,0,7), (4,0,7), (4,4,7), (4,2,6), (4,1,4), (4,6,1)] {
            tail_failure(n, at, mask);
        }
    }

    fn unwind_failure(n: u128, down: u128, up: u128, stop: bool) {
        let source = "fn probe(uint i,uint at,uint tag)->uint{
                if(i==at){revert tag+i;}return i;
            }
            fn walk(uint n,uint down,uint up)->uint{
                if(n==0){if(callvalue()>>24!=0){revert 'base';}return 7;}
                return probe(n,down,1000)+walk(n-1,down,up)+probe(n,up,2000);
            }
            halt walk(callvalue()&255,(callvalue()>>8)&255,(callvalue()>>16)&255);";
        let value = n | down << 8 | up << 16 | u128::from(stop) << 24;
        if (1..=n).contains(&down) {
            reject(source, value, word(1000 + down));
        } else if stop {
            reject(source, value, frame(b"base"));
        } else if (1..=n).contains(&up) {
            reject(source, value, word(2000 + up));
        } else {
            check(source, value, word(7 + n * (n + 1)));
        }
    }

    #[test]
    fn pending_operands_run_after_the_child_and_only_on_normal_return() {
        for (down, up, stop) in [(3,4,true), (2,4,false), (0,3,true), (0,4,false), (6,0,false)] {
            unwind_failure(5, down, up, stop);
        }
    }

    fn non_associative(depth: u128, seed: u128) {
        let source = "fn unwind(uint n,uint x)->uint{
                if(n==0){return x+11;}
                uint saved=x+7*n;
                uint child=unwind(n-1,x*3+n);
                return saved-child/(n+1);
            }halt unwind(callvalue()&255,~(callvalue()>>8));";
        let mut x = !U256::from(seed);
        let mut pending = Vec::new();
        for n in (1..=depth).rev() {
            pending.push((x.wrapping_add(U256::from(7 * n)), U256::from(n + 1)));
            x = x.wrapping_mul(U256::from(3)).wrapping_add(U256::from(n));
        }
        let mut result = x.wrapping_add(U256::from(11));
        for (saved, divisor) in pending.into_iter().rev() {
            result = saved.wrapping_sub(result / divisor);
        }
        check(source, depth | seed << 8, result.to_be_bytes::<32>().to_vec());
    }

    #[test]
    fn non_associative_returns_keep_the_saved_parent_and_child_divisor() {
        for (n, seed) in [(0,0), (1,11), (2,0), (5,9), (11,65535)] {
            non_associative(n, seed);
        }
    }

    fn mixed_returns(depth: u128, seed: u128, mask: u128) {
        let source = "fn descend(uint n,uint x,uint mask)->uint{
                if(n==0){return x;}
                if((mask&1)!=0){return descend(n-1,x+n,mask>>1);}
                return n-descend(n-1,2*x,mask>>1);
            }
            halt descend(callvalue()&255,(callvalue()>>8)&65535,callvalue()>>24);";
        let mut current = seed;
        let mut pending = Vec::new();
        for i in 0..depth {
            let n = depth - i;
            if mask & (1 << i) == 0 {
                current *= 2;
                pending.push(n);
            } else {
                current += n;
            }
        }
        let result = pending.into_iter().rev().fold(U256::from(current), |child, n| {
            U256::from(n).wrapping_sub(child)
        });
        check(source, depth | seed << 8 | mask << 24, result.to_be_bytes::<32>().to_vec());
    }

    #[test]
    fn a_tail_branch_cannot_discard_pending_work_from_earlier_frames() {
        for mask in [0, 1, 0b1010, 0b0101, 0b1110, 0b1111] {
            mixed_returns(4, 23, mask);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20))]

        #[test]
        fn generated_tuple_helpers_use_each_callers_local_bindings(
            value in 0u128..131072, scale in 1u128..=37,
        ) {
            check(&paired(scale, false), value, paired_result(value, scale));
        }

        #[test]
        fn generated_tail_steps_preserve_parameter_permutations_and_branch_direction(
            order in 0usize..6, form in 0u8..4, helper in any::<bool>(),
            depth in 0u128..=16, seed in 0u128..=65535,
        ) {
            let source = direct(order, form, helper);
            check(&source, depth | seed << 8, orbit_result(depth, seed, false, false));
        }

        #[test]
        fn generated_mutual_calls_keep_phase_and_live_values(
            depth in 0u128..=16, seed in 0u128..=65535, second in any::<bool>(),
        ) {
            let value = depth | u128::from(second) << 7 | seed << 8;
            check(MUTUAL, value, orbit_result(depth, seed, true, second));
        }

        #[test]
        fn generated_word_folds_keep_dynamic_base_operands_and_wrapping(
            op in 0usize..5, n in 0u128..=16, seed in 0u128..=65535,
            swap in any::<bool>(), helper in any::<bool>(), reverse in any::<bool>(),
        ) {
            check(&recursive_fold(op, swap, helper, reverse), n | seed << 8, fold_result(op, n, seed));
        }

        #[test]
        fn generated_failures_in_unused_and_permuted_arguments_keep_source_order(
            n in 0u128..=10, at in 0u128..=11, mask in 0u128..8,
        ) {
            tail_failure(n, at, mask);
        }

        #[test]
        fn generated_first_trap_depends_on_descent_base_and_unwind(
            n in 0u128..=9, down in 0u128..=10, up in 0u128..=10, stop in any::<bool>(),
        ) {
            unwind_failure(n, down, up, stop);
        }

        #[test]
        fn generated_tail_and_non_tail_siblings_keep_pending_continuations(
            n in 0u128..=12, seed in 0u128..=65535, mask in 0u128..4096,
        ) {
            mixed_returns(n, seed, mask);
        }

        #[test]
        fn generated_non_associative_returns_keep_per_frame_values(
            n in 0u128..=12, seed in 0u128..=65535,
        ) {
            non_associative(n, seed);
        }
    }
}

mod arithmetic {
    use super::*;
    use proptest::prelude::*;

    fn signed(value: i128) -> Vec<u8> {
        let mut result = vec![if value < 0 { 0xff } else { 0 }; 16];
        result.extend(value.to_be_bytes());
        result
    }

    fn rounding(a: i16, b: i16, shift: u8, high_bit: bool) {
        let input = u128::from(a.unsigned_abs())
            | u128::from(b.unsigned_abs()) << 16
            | u128::from(a < 0) << 32
            | u128::from(b < 0) << 33
            | u128::from(shift) << 34
            | u128::from(high_bit) << 42;
        let source = "struct Results {sint parts;sint sum;sint shifted;sint remainder;}
            sint a=sint(callvalue()&65535);
            sint b=sint((callvalue()>>16)&65535);
            if((callvalue()&4294967296)!=0){a=-a;}
            if((callvalue()&8589934592)!=0){b=-b;}
            sint bits=sint(callvalue()>>34);
            sint d=sint(1)<<bits;
            halt Results(a/d+b/d,(a+b)/d,a>>bits,a%d);";
        let a = i128::from(a);
        let b = i128::from(b);
        let d = 1i128 << shift;
        let results = [a / d + b / d, (a + b) / d, a >> shift, a % d];
        check(source, input, results.map(signed).concat());
    }

    #[test]
    fn signed_division_rounds_each_quotient_toward_zero_and_shift_extends_sign() {
        for (a, b, bits) in [(-7, 3, 1), (-5, -5, 2), (7, 7, 3), (0, -1, 0), (i16::MIN, i16::MAX, 15)] {
            rounding(a, b, bits, false);
            rounding(a, b, bits, true);
        }
    }

    #[test]
    fn cancelling_factors_must_preserve_wraparound_and_zero_divisor_failures() {
        let source = "uint x=(callvalue()<<255)|callvalue();halt (x*2)/2;";
        for x in [0, 1, 3, 4, 255] {
            check(source, x, word(x));
        }
        let source = "sint low=sint(1<<255);sint d=-sint(callvalue());halt low/d;";
        let mut minimum = vec![0; 32];
        minimum[0] = 0x80;
        check(source, 1, minimum);
        reject(source, 0, vec![]);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(32))]

        #[test]
        fn generated_signed_results_preserve_rounding_remainders_and_masked_shift_counts(
            a in any::<i16>(), b in any::<i16>(), shift in 0u8..=16, high_bit in any::<bool>(),
        ) {
            rounding(a, b, shift, high_bit);
        }
    }
}

mod motion {
    use super::*;
    use proptest::prelude::*;
    use revm::primitives::{Address, U256, hex};

    const COUNTER: [u8; 20] = [0x77; 20];

    pub(super) fn instrument(body: &str) -> Vec<u8> {
        compile(&format!("fn record(uint tag)->uint{{
            (bool ok,bytes reply)=call(0x{},0,bytes(tag));
            if(!ok){{revert 'counter';}}
            return uint(reply);
        }}{body}", hex::encode(COUNTER)))
    }

    pub(super) fn trace(code: &[u8], value: u128, expected: Vec<u8>, revert: bool, tags: &[u128]) {
        let input = case("ordered observations", value, expected, revert, tags.len());
        let counter = hex::decode("5f54600101805f555f5260205ff3").unwrap();
        let effects = behavior(&input, code, &[(COUNTER, counter)]);
        let sender = fixture().env.executor;
        let target = Address::from(COUNTER);
        let visits: Vec<_> = tags.iter().map(|&t| (sender, target, U256::ZERO, word(t))).collect();
        assert_eq!(effects.calls, visits, "{}", input.name);
        let committed = !revert && !tags.is_empty();
        assert_eq!(effects.storage.len(), usize::from(committed));
        if committed {
            assert_eq!(effects.storage[&(target, U256::ZERO)], U256::from(tags.len()));
        }
        assert!(effects.logs.is_empty());
    }

    fn recursive_trace(depth: u8, cut: u8, unwind: bool) {
        let code = instrument("fn walk(uint level,uint stop,bool late)->uint{
            uint entry=record(16+level);
            if(!late&&level==stop){revert 100+level;}
            uint total=entry;
            if(level!=0){total=walk(level-1,stop,late)*3+entry;}
            uint leave=record(32+level);
            if(late&&level==stop){revert 200+level;}
            return total+leave;
        }
        halt walk(callvalue()&15,(callvalue()>>4)&15,(callvalue()&256)!=0);");
        let value = u128::from(depth) | u128::from(cut)<<4 | u128::from(unwind)<<8;
        let mut tags = Vec::new();
        for level in (0..=depth).rev() {
            tags.push(16 + u128::from(level));
            if !unwind && level == cut {
                return trace(&code, value, word(100+u128::from(level)), true, &tags);
            }
        }
        let mut result = 0;
        for level in 0..=depth {
            tags.push(32 + u128::from(level));
            if unwind && level == cut {
                return trace(&code, value, word(200+u128::from(level)), true, &tags);
            }
            let entry = u128::from(depth-level)+1;
            result = result*3 + entry + tags.len() as u128;
        }
        trace(&code, value, word(result), false, &tags);
    }

    #[test]
    fn exits_unwind_only_reached_frames_and_rollback_earlier_writes() {
        for late in [false, true] {
            for cut in [0, 2, 4, 5] { recursive_trace(4, cut, late); }
        }
    }

    #[test]
    fn repeated_effectful_arguments_are_evaluated_once_each_in_source_order() {
        let code = instrument("fn combine(uint unused,uint left,uint right)->uint{
            return 100*right+10*left+left;
        }
        fn read(uint tag)->uint{return record(tag);}
        uint x=combine(read(1),read(2),read(2));
        if((callvalue()&1)==0){halt x;}
        halt combine(read(3),x,read(2));");
        trace(&code, 0, word(322), false, &[1,2,2]);
        trace(&code, 1, word(500+322*11), false, &[1,2,2,3,2]);
    }

    #[test]
    fn gas_reads_stay_at_their_use_sites_through_calls_and_backedges() {
        let code = instrument("fn sample()->uint{return gas();}
            fn ordered(uint a,uint ignored,uint b)->bool{return a>b;}
            uint n=callvalue()&7;uint i=0;
            uint previous=sample();
            while{if(i==n){break;}
                uint start=sample();
                if(previous<=start){revert 'entry';}
                if(!ordered(sample(),record(i),sample())){revert 'arguments';}
                previous=sample();
                if(previous>=start){revert 'body';}
                i=i+1;
            }
            halt previous>sample();");
        for n in [0, 1, 5, 7] {
            trace(&code, n, vec![1], false, &(0..n).collect::<Vec<_>>());
        }
    }

    fn guarded_loop(lifted: bool, early_exit: bool, failure: u8) -> String {
        let term = match failure {
            0 => "uint k=120/divisor;",
            1 => "uint k=len(slice(bytes(seed),divisor,1));",
            2 => "uint k=uint((uint8).encode(divisor));",
            _ => unreachable!(),
        };
        let guard = if early_exit { "if(skip>=n){halt total;}" } else { "" };
        let (before, inside) = if lifted { (term, "") } else { ("", term) };
        format!("uint n=callvalue()&31;uint skip=(callvalue()>>5)&31;
            uint divisor=(callvalue()>>10)&511;uint seed=callvalue()>>19;
            uint total=seed;uint i=0;
            {guard}
            {before}
            while{{if(i==n){{break;}}i=i+1;
                if(i<=skip){{continue;}}
                {inside}total=total*3+k+i;
            }}halt total;")
    }

    fn loop_case(n: u128, skip: u128, divisor: u128, seed: u128, kind: u8) -> (u128, Option<u128>) {
        let input = n | skip<<5 | divisor<<10 | seed<<19;
        let mut total = seed;
        for i in skip+1..=n {
            let term = match kind {
                0 if divisor != 0 => 120 / divisor,
                1 if divisor < 32 => 1,
                2 if divisor < 256 => divisor,
                _ => return (input, None),
            };
            total = total*3 + term + i;
        }
        (input, Some(total))
    }

    fn lazy_check(n: u128, skip: u128, divisor: u128, kind: u8) {
        let (value, expected) = loop_case(n, skip, divisor, 19, kind);
        let source = guarded_loop(false, false, kind);
        match expected {
            Some(result) => check(&source, value, word(result)),
            None => reject(&source, value, vec![]),
        }
    }

    #[test]
    fn potentially_failing_invariants_wait_for_the_first_iteration_that_uses_them() {
        for (kind, invalid) in [(0,0), (1,32), (2,256)] {
            for (n, skip) in [(0,0), (3,3), (3,5), (4,3), (4,0)] {
                lazy_check(n, skip, invalid, kind);
            }
        }
    }

    #[test]
    fn moving_a_common_expression_preserves_the_first_failure_and_call_prefix() {
        let code = instrument("uint x=callvalue()&3;uint d=callvalue()>>2;
            record(10);
            if(x==0){revert 'before';}
            if(x==1){record(11);halt 99/d;}
            if(x==2){record(12);revert 99/d;}
            record(13);halt 7;");
        trace(&code, 0, frame(b"before"), true, &[10]);
        trace(&code, 1, vec![], true, &[10,11]);
        trace(&code, 2, vec![], true, &[10,12]);
        trace(&code, 3, word(7), false, &[10,13]);
        trace(&code, 13, word(33), false, &[10,11]);
        trace(&code, 14, word(33), true, &[10,12]);
    }

    fn invariant_cost(kind: u8, n: u128, skip: u128, divisor: u128, seed: u128) {
        let (input, result) = loop_case(n, skip, divisor, seed, kind);
        let label = format!("guarded loop operation {kind}, trips {n}, skipped {skip}");
        budget(&label, &guarded_loop(false, true, kind), &guarded_loop(true, true, kind), input, word(result.unwrap()));
    }

    #[test]
    fn guarded_division_cost_tracks_one_precomputation() {
        invariant_cost(0, 29, 3, 7, 42);
    }

    #[test]
    fn guarded_slice_cost_tracks_one_precomputation() {
        invariant_cost(1, 29, 3, 31, 42);
    }

    #[test]
    fn guarded_encoding_cost_tracks_one_precomputation() {
        invariant_cost(2, 29, 3, 255, 42);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20))]

        #[test]
        fn recursive_effects_are_ordered_on_descent_and_return(
            depth in 0u8..=8, cut in 0u8..=9, late in any::<bool>(),
        ) {
            recursive_trace(depth, cut, late);
        }

        #[test]
        fn skipped_checks_stay_lazy_for_runtime_bounds(
            n in 0u128..=12, skip in 0u128..=12,
            divisor in prop_oneof![0u128..=511, prop::sample::select(vec![0u128, 31, 32, 255, 256])],
            kind in 0u8..=2,
        ) {
            lazy_check(n, skip, divisor, kind);
        }

        #[test]
        fn invariant_work_tracks_the_guarded_control_across_trip_counts(
            n in 9u128..=31, skip in 0u128..=8, width in 1u128..=31,
            seed in any::<u16>(), kind in 0u8..=2,
        ) {
            invariant_cost(kind, n, skip, width, seed.into());
        }
    }
}

mod selection {
    use super::*;
    use performance::hand::Tape;
    use proptest::prelude::*;
    use revm::primitives::Address;

    const RETURN: u8 = 2;
    const REVERT: u8 = 3;
    const DUP: u8 = 8;
    const VALUE: u8 = 22;
    const ADD: u8 = 30;
    const DIV: u8 = 33;
    const EQ: u8 = 40;
    const AND: u8 = 46;
    const SHR: u8 = 50;

    fn lane(t: &mut Tape, shift: u8) {
        t.op(VALUE);
        if shift != 0 {
            t.number(shift.into());
            t.op(SHR);
        }
        t.number(255);
        t.op(AND);
    }

    fn branch(t: &mut Tape, tag: u8) -> usize {
        t.range(DUP, 0, 32);
        t.number(tag.into());
        t.op(EQ);
        t.branch()
    }

    fn dispatch(tags: &[u8], shift: u8, last: bool) -> String {
        let mut body = String::new();
        for (i, tag) in tags.iter().enumerate() {
            let amount = 17 + i*i + 3*i;
            if last {
                body.push_str(&format!("if(key=={tag}){{delta={amount};}}"));
            } else {
                body.push_str(&format!("if(key=={tag}){{return {amount};}}"));
            }
        }
        if last {
            format!("uint key=(callvalue()>>{shift})&255;uint delta=9;
                {body}halt callvalue()+delta;")
        } else {
            format!("fn select(uint key)->uint{{{body}return 9;}}
                uint key=(callvalue()/{})%256;halt callvalue()+select(key);", 1u128 << shift)
        }
    }

    fn dispatch_reference(tags: &[u8], shift: u8, last: bool) -> Vec<u8> {
        let mut t = Tape::default();
        lane(&mut t, shift);
        let mut order: Vec<_> = tags.iter().copied().enumerate().collect();
        if last { order.reverse(); }
        let arms: Vec<_> = order.into_iter().map(|(i, tag)| (branch(&mut t, tag), i)).collect();
        let exit = |t: &mut Tape, delta| {
            t.op(VALUE);
            t.number(delta);
            t.op(ADD);
            t.range(RETURN, 32, 32);
        };
        exit(&mut t, 9);
        for (patch, i) in arms {
            t.mark(patch);
            exit(&mut t, (17 + i*(i+3)) as u128);
        }
        t.0
    }

    fn selected(tags: &[u8], shift: u8, key: u8, noise: u32, last: bool) -> (u128, Vec<u8>) {
        let value = (u128::from(noise) << (shift+8)) | (u128::from(key)<<shift)
            | (u128::from(noise) & ((1u128 << shift)-1));
        let at = if last { tags.iter().rposition(|&t| t==key) } else { tags.iter().position(|&t| t==key) };
        (value, word(value + at.map_or(9, |i| (17+i*(i+3)) as u128)))
    }

    #[test]
    fn dense_sparse_reordered_and_duplicate_tags_obey_first_exit_or_last_write() {
        for tags in [vec![4,3,6,1,2,0,5], vec![255,0,19,127], vec![4,4,9,4,9,0]] {
            for last in [false, true] {
                let code = compile(&dispatch(&tags, 11, last));
                for key in [0,1,2,3,4,5,6,7,9,19,127,128,255] {
                    let (value, result) = selected(&tags, 11, key, 0x73c2, last);
                    pure(&case("switch", value, result, false, 0), &code);
                }
            }
        }
    }

    fn dispatch_cost(tags: &[u8], shift: u8, key: u8, last: bool) {
        let (value, expected) = selected(tags, shift, key, 235, last);
        let label = format!("dispatch tags={tags:?} shift={shift} last={last}");
        manual(&label, &dispatch(tags, shift, last), &dispatch_reference(tags, shift, last), value, expected);
    }

    #[test]
    fn dense_reordered_writes_stay_close_to_runtime_selection() {
        for key in [4, 7, 1, 0, 255] {
            dispatch_cost(&[4,9,5,7,3,6,8,1,2,0], 7, key, true);
        }
    }

    #[test]
    fn sparse_helper_exits_stay_close_to_runtime_selection() {
        for key in [201, 45, 13, 19, 255] {
            dispatch_cost(&[201,0,45,2,99,253,13], 13, key, false);
        }
    }

    fn overlapping(key: u128, stop: bool) {
        let code = motion::instrument("uint k=callvalue()&15;uint value=0;
            if(k<5){value=record(k);k=k+1;}
            if((k&1)==0){value=record(k+16);}
            if(k==4){value=record(40);if((callvalue()&16)!=0){revert value;}}
            if(k>=3&&k<8){value=record(k+32);}
            halt 100*k+value;");
        let mut tags = vec![];
        let mut k = key;
        if k < 5 { tags.push(k); k += 1; }
        if k % 2 == 0 { tags.push(k+16); }
        if k == 4 { tags.push(40); }
        let abort = k == 4 && stop;
        if !abort && (3..8).contains(&k) { tags.push(k+32); }
        let expected = tags.len() as u128 + if abort { 0 } else { 100*k };
        motion::trace(&code, key | (u128::from(stop)<<4), word(expected), abort, &tags);
    }

    #[test]
    fn overlapping_conditions_observe_reassigned_keys_and_all_reached_effects() {
        for key in 0..16 {
            overlapping(key, false);
            overlapping(key, true);
        }
    }

    const COLD: u8 = 2;
    const NATIVE: u8 = 31;
    const ENCODED: u8 = 207;
    const DISCARD: u8 = 85;

    fn terminal(tag: u8) -> &'static str {
        match tag {
            COLD => "halt 91;",
            NATIVE => "halt Pair(seed,score);",
            ENCODED => "halt (uint256,uint256).encode(seed,score);",
            _ => "halt 37;",
        }
    }

    fn staged(standalone: Option<u8>, reverse: bool) -> String {
        let build = "uint seed=callvalue()&255;uint d=(callvalue()>>8)&255;uint score=256/d;";
        let schema = "struct Pair {uint x;uint y;}";
        if let Some(tag) = standalone {
            let prefix = if tag == COLD { "" } else { build };
            return format!("{schema}{prefix}{}", terminal(tag));
        }
        let (selector, first, second) = if reverse {
            ("(callvalue()/65536)%256", ENCODED, NATIVE)
        } else {
            ("(callvalue()>>16)&255", NATIVE, ENCODED)
        };
        format!("{schema}uint route={selector};
            if(route=={COLD}){{{}}}{build}
            if(route=={first}){{{}}}
            if(route=={second}){{{}}}
            {}", terminal(COLD), terminal(first), terminal(second), terminal(DISCARD))
    }

    fn emit_terminal(t: &mut Tape, tag: u8, top: u32) {
        if !matches!(tag, NATIVE | ENCODED) {
            t.number(if tag == COLD { 91 } else { 37 });
            t.range(RETURN, top, 32);
            return;
        }
        let framed = tag == ENCODED;
        if framed { t.push(&64u32.to_le_bytes()); }
        lane(t, 0);
        t.number(256);
        t.range(DUP, top-32, 32);
        t.op(DIV);
        t.range(RETURN, top, if framed { 68 } else { 64 });
    }

    fn packing_reference(standalone: Option<u8>, reverse: bool) -> Vec<u8> {
        let mut t = Tape::default();
        if standalone == Some(COLD) {
            emit_terminal(&mut t, COLD, 0);
            return t.0;
        }
        let cold = if standalone.is_none() {
            lane(&mut t, 16);
            Some(branch(&mut t, COLD))
        } else { None };
        let base = if cold.is_some() { 32 } else { 0 };
        lane(&mut t, 8);
        t.range(DUP, base, 32);
        t.number(0);
        t.op(EQ);
        let fail = t.branch();
        if let Some(cold) = cold {
            let order = if reverse { [ENCODED, NATIVE] } else { [NATIVE, ENCODED] };
            let arms = order.map(|tag| (branch(&mut t, tag), tag));
            emit_terminal(&mut t, DISCARD, 64);
            for (jump, tag) in arms {
                t.mark(jump);
                emit_terminal(&mut t, tag, 64);
            }
            t.mark(cold);
            emit_terminal(&mut t, COLD, 32);
        } else {
            emit_terminal(&mut t, standalone.unwrap(), 32);
        }
        t.mark(fail);
        t.range(REVERT, 0, 0);
        t.0
    }

    fn route_input(tag: u8, seed: u8, divisor: u8) -> Case {
        let value = (0x5au128<<24) | (u128::from(tag)<<16) | (u128::from(divisor)<<8) | u128::from(seed);
        let fail = tag != COLD && divisor == 0;
        let expected = if fail { vec![] } else {
            match tag {
                COLD => word(91),
                NATIVE | ENCODED => {
                    let pair = [word(seed.into()),word(256/u128::from(divisor))].concat();
                    if tag == ENCODED { frame(&pair) } else { pair }
                }
                _ => word(37),
            }
        };
        case(&format!("route {tag}"), value, expected, fail, 0)
    }

    #[test]
    fn staged_and_standalone_results_agree_even_when_discarding_a_fallible_value() {
        for reverse in [false,true] {
            let combined = compile(&staged(None, reverse));
            for tag in [COLD, DISCARD, NATIVE, ENCODED, 0, 255] {
                let single = compile(&staged(Some(tag), reverse));
                for d in [0, 1, 17, 255] {
                    let input = route_input(tag, 99, d);
                    pure(&input, &combined);
                    pure(&input, &single);
                }
            }
        }
    }

    fn packing_cost(tag: u8, reverse: bool, direct: bool, seed: u8, divisor: u8) {
        let standalone = direct.then_some(tag);
        let mut input = route_input(tag, seed, divisor);
        input.name.push_str(&format!(" standalone={direct} reverse={reverse}"));
        let candidate = compile(&staged(standalone, reverse));
        pure(&input, &candidate);
        compare(&input, &candidate, &packing_reference(standalone, reverse));
    }

    #[test]
    fn standalone_terminal_costs_use_selector_free_references() {
        for tag in [COLD, DISCARD, NATIVE, ENCODED] {
            packing_cost(tag, false, true, 83, 7);
        }
    }

    #[test]
    fn staged_literal_and_discard_paths_include_the_selector_in_both_programs() {
        for tag in [COLD, DISCARD] {
            for reverse in [true,false] { packing_cost(tag, reverse, false, 83, 7); }
        }
    }

    #[test]
    fn staged_native_and_encoded_paths_include_the_selector_in_both_programs() {
        for tag in [NATIVE, ENCODED] {
            for reverse in [true,false] { packing_cost(tag, reverse, false, 83, 7); }
        }
    }

    const CHOOSER: [u8; 20] = [0x88; 20];

    fn remote_program() -> Vec<u8> {
        compile(&format!("struct Row {{uint id;bytes memo;}}
            fn finish(Row[] items)->bytes{{return (Row[]).encode(items);}}
            (bool ok,bytes response)=call(0x{},0,'select');
            if(!ok){{revert response;}}
            uint route=uint(response);
            if(route=={COLD}){{halt 'cold';}}
            uint n=callvalue()&15;uint size=(callvalue()>>4)&127;
            uint start=(callvalue()>>11)&127;uint seed=callvalue()>>18;
            bytes bank=concat(bytes(callvalue()),bytes(callvalue()+1));
            Row[] rows=Row[]();uint i=0;
            while{{if(i==n){{break;}}
                push(rows,Row(seed+i,slice(bank,start+i,size)));
                i=i+1;
            }}
            if(route=={ENCODED}){{halt finish(rows);}}
            if(route=={NATIVE}){{halt rows;}}
            halt 'discard';", revm::primitives::hex::encode(CHOOSER)))
    }

    fn remote_case(code: &[u8], n: usize, start: usize, size: usize, seed: u16, tag: u8, fail: bool) {
        let value = (n | size<<4 | start<<11) as u128 | u128::from(seed)<<18;
        let bank = [word(value),word(value+1)].concat();
        let exit = if fail { 0xfd } else { 0xf3 };
        let runtime = vec![0x60,tag,0x5f,0x52,0x60,32,0x5f,exit];
        let mut native = (n as u32).to_le_bytes().to_vec();
        let mut tuples = Vec::new();
        let mut invalid = false;
        for i in 0..n {
            let Some(data) = bank.get(start+i..start+i+size) else {
                invalid = true;
                break;
            };
            let id = u128::from(seed)+i as u128;
            native.extend(frame(&[word(id),frame(data)].concat()));
            tuples.push(ethabi::Token::Tuple(vec![performance::num(id),ethabi::Token::Bytes(data.to_vec())]));
        }
        let (result, revert) = match tag {
            _ if fail => (frame(&word(tag.into())), true),
            COLD => (frame(b"cold"), false),
            _ if invalid => (vec![], true),
            NATIVE => (native, false),
            ENCODED => (frame(&ethabi::encode(&[ethabi::Token::Array(tuples)])), false),
            _ => (frame(b"discard"), false),
        };
        let input = case(&format!("external selector {tag}, failure={fail}"),value,result,revert,1);
        let effects = behavior(&input,code,&[(CHOOSER,runtime)]);
        performance::engine::trace(&effects,fixture().env.executor,&[(Address::from(CHOOSER),b"select".to_vec())]);
        assert!(effects.storage.is_empty() && effects.logs.is_empty());
    }

    #[test]
    fn identical_requests_route_different_replies_before_building_or_serializing_rows() {
        let code = remote_program();
        for (n, start, size) in [(0,127,127),(1,64,0),(2,64,0),(3,29,33),(4,29,33),(5,0,32)] {
            for tag in [COLD, NATIVE, ENCODED, DISCARD, 255] {
                remote_case(&code,n,start,size,193,tag,false);
            }
            remote_case(&code,n,start,size,193,ENCODED,true);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(18))]

        #[test]
        fn repeated_and_missing_tags_follow_source_priority(
            tags in prop::collection::vec(0u8..=15, 2..=12), key in 0u8..=19,
            shift in 0u8..=48, noise in any::<u32>(),
        ) {
            for last in [false,true] {
                let (value, expected) = selected(&tags, shift, key, noise, last);
                check(&dispatch(&tags,shift,last), value,expected);
            }
        }

        #[test]
        fn mutated_selectors_reach_only_the_expected_predicates(key in 0u128..16, stop in any::<bool>()) {
            overlapping(key, stop);
        }

        #[test]
        fn dispatch_cost_follows_runtime_tag_positions(
            tags in prop::collection::vec(0u8..=31, 3..=12), pos in 0usize..=12,
            shift in 0u8..=47, last in any::<bool>(),
        ) {
            let key = tags.get(pos).copied().unwrap_or(255);
            dispatch_cost(&tags,shift,key,last);
        }

        #[test]
        fn changed_replies_preserve_row_boundaries_and_first_failure(
            n in 0usize..=6, start in 0usize..=65, size in 0usize..=65,
            seed in any::<u16>(), fail in any::<bool>(),
        ) {
            let code = remote_program();
            for tag in [COLD, DISCARD, NATIVE, ENCODED] {
                remote_case(&code,n,start,size,seed,tag,fail);
            }
        }

        #[test]
        fn selection_does_not_bypass_a_required_divisor_check(
            tag in prop::sample::select(vec![COLD, DISCARD, NATIVE, ENCODED, 0, 255]),
            seed in any::<u8>(), divisor in prop_oneof![Just(0u8), any::<u8>()], reversed in any::<bool>(),
        ) {
            let input = route_input(tag,seed,divisor);
            for direct in [Some(tag), None] {
                pure(&input,&compile(&staged(direct, reversed)));
            }
        }

        #[test]
        fn staged_terminal_cost_tracks_its_runtime_dispatch_reference(
            tag in prop::sample::select(vec![COLD, DISCARD, NATIVE, ENCODED]),
            seed in any::<u8>(), divisor in 1u8..=255, reversed in any::<bool>(),
        ) {
            packing_cost(tag,reversed,false,seed,divisor);
        }
    }
}
