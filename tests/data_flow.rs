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

fn example(name: &str, value: u128, expected: Vec<u8>, revert: bool, calls: usize) -> Case {
    Case {
        name: format!("{name} input={value}"), value, expected, revert, calls,
        source: String::new(), native: vec![], hand: vec![],
    }
}

fn run(
    case: &Case, role: &str, code: &[u8], spec: SpecId, contracts: &[([u8; 20], Vec<u8>)],
) -> (Cost, Effects) {
    let (metrics, effects) = fixture().env.measure_on(case, role, Some(code), spec, contracts);
    (Cost::read(&metrics), effects)
}

fn outcome(source: &str, value: u128, expected: Vec<u8>, revert: bool) {
    let case = example(source, value, expected, revert, 0);
    let (_, effects) = run(&case, "behavior", &compile(source), SpecId::PRAGUE, &[]);
    assert!(effects.calls.is_empty() && effects.storage.is_empty() && effects.logs.is_empty());
}

fn check(source: &str, value: u128, expected: Vec<u8>) {
    outcome(source, value, expected, false);
}

fn reject(source: &str, value: u128, revert_bytes: Vec<u8>) {
    outcome(source, value, revert_bytes, true);
}

fn compare(case: &Case, candidate: &[u8], reference: &[u8], contracts: &[([u8; 20], Vec<u8>)]) -> Effects {
    let (actual, effects) = run(case, "candidate", candidate, SpecId::CANCUN, contracts);
    let (base, expected) = run(case, "reference", reference, SpecId::CANCUN, contracts);
    assert_eq!(effects, expected, "{}: observable effects", case.name);
    let [tx, gas, ..] = actual.0;
    let [reference_tx, reference_gas, ..] = base.0;
    assert!(gas <= 3 * reference_gas && tx <= 3 * reference_tx,
        "{}: execution {gas} vs {reference_gas}, transaction {tx} vs {reference_tx}, limit 3×", case.name);
    effects
}

fn budget(label: &str, source: &str, equivalent: &str, value: u128, expected: Vec<u8>) {
    assert_ne!(source.trim(), equivalent.trim(), "{label}: identical control");
    let case = example(label, value, expected, false, 0);
    compare(&case, &compile(source), &compile(equivalent), &[]);
}

mod consumers {
    use super::*;
    use performance::hand::Tape;
    use proptest::prelude::*;

    fn quotient(mask: u128, numerator: u128) -> Vec<u8> {
        const VALUE: u8 = 22;
        const ADD: u8 = 30;
        const DIV: u8 = 33;
        const AND: u8 = 46;
        let mut tape = Tape::default();
        tape.number(numerator);
        tape.op(VALUE);
        tape.number(mask);
        tape.op(AND);
        tape.number(1);
        tape.op(ADD);
        tape.op(DIV);
        tape.finish(0, 32)
    }

    fn joined_cost(input: u128, bits: u8, numerator: u128, reverse: bool, helper: bool) {
        let limit = 1u128 << bits;
        let mask = limit - 1;
        let mut uses = ["slice(payload,index,1);", "(uint8).encode(width);", "89%width;"];
        if reverse { uses.reverse(); }
        let body = uses.concat();
        let (declaration, work) = if helper {
            (format!("fn inspect(bytes payload,uint index,uint width){{{body}}}"),
             "inspect(payload,index,width);".to_owned())
        } else {
            (String::new(), body)
        };
        let source = format!("{declaration}
            uint x=callvalue();uint index=0;
            if((x&256)==0){{index=x&{mask};}}else{{index=x%{limit};}}
            bytes payload=bytes(x);uint width=index+1;
            {work}
            halt {numerator}/width;");
        let case = example(&source, input, word(numerator/(input%limit+1)), false, 0);
        compare(&case, &compile(&source), &quotient(mask, numerator), &[]);
    }

    #[test]
    fn discarded_safe_consumers_share_the_bound_of_the_live_division() {
        for value in [0, 31, 256, 287] {
            for helper in [false, true] {
                joined_cost(value, 5, 8192, value & 1 == 1, helper);
            }
        }
    }

    fn recursive_check(levels: u8, cut: u8, replacement: u16, skip: bool) {
        let source = "fn descend(uint depth,uint position)->uint{
                if(depth==0){return position;}
                uint saved=position;
                uint result=resume(depth-1,position);
                if(saved!=position){revert 'changed';}
                return result+position;
            }
            fn resume(uint next,uint index)->uint{
                uint width=index+1;
                if(next==((callvalue()>>8)&255)){
                    if((callvalue()&65536)!=0){return width;}
                    index=callvalue()>>17;
                    width=index+1;
                }
                slice(bytes(callvalue()),index,1);
                (uint8).encode(width);
                return descend(next,index)+128/width;
            }
            uint seed=callvalue()&7;
            halt descend((callvalue()>>3)&31,seed);";
        static CODE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
        let code = CODE.get_or_init(|| compile(source));
        let input = 5 | (u128::from(levels)<<3) | (u128::from(cut)<<8)
            | (u128::from(skip)<<16) | (u128::from(replacement)<<17);
        let expect = |expected, revert| {
            let case = example("recursive check", input, expected, revert, 0);
            run(&case, "behavior", code, SpecId::PRAGUE, &[]);
        };
        let mut index = 5u128;
        let mut total = 0;
        for next in (0..levels).rev() {
            total += index;
            if next == cut {
                if skip {
                    expect(word(total + index + 1), false);
                    return;
                }
                index = replacement.into();
            }
            if index >= 32 {
                expect(vec![], true);
                return;
            }
            total += 128/(index+1);
        }
        expect(word(total+index), false);
    }

    #[test]
    fn mutually_recursive_frames_keep_caller_facts_and_check_replaced_arguments() {
        for levels in [0, 1, 4] {
            for cut in [0, 2, 3, 4] {
                for replacement in [0, 31, 32, 255] {
                    recursive_check(levels, cut, replacement, false);
                }
                recursive_check(levels, cut, 256, true);
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20))]

        #[test]
        fn branch_equivalence_cost_is_independent_of_consumer_order(
            input in any::<u64>(), bits in 1u8..=5, numerator in 32u32..=65535,
            reverse in any::<bool>(), helper in any::<bool>(),
        ) {
            joined_cost(input.into(), bits, numerator.into(), reverse, helper);
        }

        #[test]
        fn recursive_exits_skip_only_the_unreached_checks(
            levels in 0u8..=7, cut in 0u8..=8, replacement in 0u16..=300, skip in any::<bool>(),
        ) {
            recursive_check(levels, cut, replacement, skip);
        }
    }
}

mod definitions {
    use super::*;
    use ethabi::{Token, Uint, encode};
    use proptest::prelude::*;

    fn nested_selection(bits: u32, raw: u128, route: u8, reversed: bool) {
        let limit = 1u128 << bits;
        let mask = limit - 1;
        let value = (raw << 3) | u128::from(route);
        let low = format!("if((path&2)==0){{x=input&{mask};}}else{{x=input%{limit};}}");
        let high = format!("if((path&2)==0){{x=input>>1;}}else{{x=x+1;}}");
        let select = if reversed {
            format!("if((path&1)!=0){{{high}}}else{{{low}}}")
        } else {
            format!("if((path&1)==0){{{low}}}else{{{high}}}")
        };
        let source = format!("uint path=callvalue()&7;uint input=callvalue()>>3;
            uint x=input&{mask};uint original=x;{select}uint saved=x;
            if((path&4)!=0){{x=x&{mask};}}
            halt (uint{bits},uint256,uint256).encode(x,saved,original);");
        let original = raw & mask;
        let saved = match route & 3 {
            0 | 2 => original,
            1 => raw / 2,
            _ => original + 1,
        };
        let current = if route & 4 == 0 { saved } else { saved & mask };
        if current >= limit {
            reject(&source, value, vec![]);
        } else {
            check(&source, value, frame(&[word(current), word(saved), word(original)].concat()));
        }
    }

    #[test]
    fn narrowing_uses_the_last_join_without_rewriting_earlier_copies() {
        for route in 0..8 {
            for raw in [255, 512] {
                nested_selection(8, raw, route, raw == 512);
            }
        }
    }

    #[test]
    fn returning_halting_and_reverting_arms_do_not_reach_the_following_division() {
        let source = "fn select(uint mode,uint n)->uint{
            uint d=0;
            if(mode<2){
                if(mode==0){return n+17;}else{revert 'blocked';}
                d=1/(n-n);
            }else{
                if(mode==2){halt (uint8).encode(n);d=0;}
                d=(n&3)+1;
            }
            if(d==0){revert 'lost';}
            return 120/d;
        }
        uint input=callvalue()>>2;
        halt select(callvalue()&3,input)+input;";
        for n in [0, 3, 255, 256] {
            let base = n << 2;
            check(source, base, word(n * 2 + 17));
            reject(source, base + 1, frame(b"blocked"));
            if n < 256 {
                check(source, base + 2, frame(&word(n)));
            } else {
                reject(source, base + 2, vec![]);
            }
            check(source, base + 3, word(n + 120 / (n % 4 + 1)));
        }
    }

    #[test]
    fn a_shared_guard_applies_to_all_consumers_until_the_guarded_value_changes() {
        let prefix = "uint x=callvalue()>>1;uint[] table=[4,9,16,25];bytes bank=0x11223344;
            if(x==0||x>=len(table)){revert 'outside';}
            uint total=420/x+table[x]+len(slice(bank,x,1))+uint((uint8).encode(x));";
        for (replacement, use_after, expected) in [
            (0, "420%x", 420 % 3),
            (4, "table[x]", 25),
            (4, "len(slice(bank,x,1))", 1),
            (256, "uint((uint8).encode(x))", 3),
        ] {
            let source = format!("{prefix}if((callvalue()&1)!=0){{x={replacement};}}
                halt total+{use_after};");
            check(&source, 6, word(140 + 25 + 1 + 3 + expected));
            reject(&source, 7, vec![]);
            for v in [0, 8] { reject(&source, v, frame(b"outside")); }
        }
    }

    fn conditional_divisor(raw: u128, path: u8, amount: u128, threshold: u128) {
        let value = (raw << 3) | u128::from(path);
        let source = format!("uint d=callvalue()>>3;bool skip=(callvalue()&1)!=0;
            bool allowed=skip||(d!=0&&{amount}/d>={threshold});
            if(!allowed){{revert 'denied';}}
            if((callvalue()&2)!=0){{d=d&1;}}
            if((callvalue()&4)!=0){{halt d;}}
            halt {amount}%d;");
        let allowed = path & 1 != 0 || (raw != 0 && amount / raw >= threshold);
        let d = if path & 2 == 0 { raw } else { raw & 1 };
        if !allowed {
            reject(&source, value, frame(b"denied"));
        } else if path & 4 != 0 {
            check(&source, value, word(d));
        } else if d == 0 {
            reject(&source, value, vec![]);
        } else {
            check(&source, value, word(amount % d));
        }
    }

    #[test]
    fn skipped_denominators_prove_nothing_on_the_other_side_of_a_join() {
        for path in 0..8 {
            for raw in [0, 2, 7] { conditional_divisor(raw, path, 101, 20); }
        }
    }

    fn wrapped_join(shift: u16, path: u8) {
        let source = "uint shift=callvalue()>>3;uint step=1<<shift;uint prior=0;
            if((callvalue()&1)==0){prior=0-step;}else{prior=~(step-1);}
            uint next=prior+step;
            if((callvalue()&2)!=0){next=prior*2+step*2+1;}
            if((callvalue()&4)!=0){next=0-(next+1);}
            halt (uint8,uint256,uint256).encode(next,prior,prior>>shift);";
        let value = (u128::from(shift) << 3) | u128::from(path);
        if path & 4 != 0 {
            reject(source, value, vec![]);
        } else {
            let bits = usize::from(shift & 255);
            let prior = Uint::zero().overflowing_sub(Uint::one() << bits).0;
            let encoded = encode(&[
                Token::Uint(Uint::from((path >> 1) & 1)),
                Token::Uint(prior),
                Token::Uint(prior >> bits),
            ]);
            check(source, value, frame(&encoded));
        }
    }

    #[test]
    fn large_shifts_and_wrapping_carries_change_which_narrowings_are_valid() {
        for shift in [0, 127, 128, 255, 256, 257, 511, 512] {
            for path in [0, 3, 6] { wrapped_join(shift, path); }
        }
    }

    fn signed_word(n: i128) -> Vec<u8> {
        let mut bytes = vec![if n < 0 { 0xff } else { 0 }; 16];
        bytes.extend(n.to_be_bytes());
        bytes
    }

    fn signed_join(magnitude: u16, path: u8, shift: u16) {
        let value = (u128::from(magnitude) << 2) | u128::from(path);
        let source = format!("sint x=sint(callvalue()>>2);
            if((callvalue()&2)!=0){{x=-x;}}sint saved=x;
            if((callvalue()&1)!=0){{x=x>>sint({shift});}}
            halt (int8,int256).encode(x,saved);");
        let n = i128::from(magnitude);
        let before = if path & 2 == 0 { n } else { -n };
        let after = if path & 1 == 0 { before } else { before >> (shift & 255).min(127) };
        if i8::try_from(after).is_err() {
            reject(&source, value, vec![]);
        } else {
            check(&source, value, frame(&[signed_word(after), signed_word(before)].concat()));
        }
    }

    #[test]
    fn signed_branches_keep_sign_extension_and_the_asymmetric_narrowing_limits() {
        for path in 0..4 {
            for n in [127, 128, 129, 255, 256, 257] { signed_join(n, path, 257); }
        }
    }

    #[test]
    fn equal_constants_on_all_reaching_arms_cost_like_one_runtime_expression() {
        let source = "uint input=callvalue();uint x=99;
            if((input&1)==0){x=13;}else{if((input&2)==0){x=26/2;}else{x=17-4;}}
            uint saved=x;x=x+2;
            if(saved!=13||x!=15){revert 'impossible';}
            halt input+saved*x;";
        for value in [0, 1, 3, 1027] {
            budget("equal constants", source, "halt callvalue()+195;", value, word(value + 195));
        }
    }

    #[test]
    fn exit_guards_bound_later_arithmetic_without_repeating_the_same_checks() {
        let prefix = "uint n=callvalue();if(n==0){revert 'empty';}
            if(n>255){revert 'wide';}";
        let source = format!("{prefix}uint d=n+1;
            if(d<2||d>256){{revert;}}
            if((n>>8)!=0||d==0){{revert;}}
            halt (uint8,uint16,uint256).encode(n,d,4096/d+4096%n);");
        let control = format!("{prefix}uint d=n+1;
            halt (uint256,uint256,uint256).encode(n,d,4096/d+4096%n);");
        reject(&source, 0, frame(b"empty"));
        reject(&source, 256, frame(b"wide"));
        for n in [1, 128, 255] {
            let expected = [word(n), word(n+1), word(4096/(n+1)+4096%n)].concat();
            budget("surviving range", &source, &control, n, frame(&expected));
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum FieldComparison {
        ScalarGuards,
        LocalEncoding,
        NarrowEncoding,
        EndToEnd,
    }

    fn masked_budget(case: FieldComparison, bits: u32, shift: u32, value: u128, modulo: bool) {
        let limit = 1u128 << bits;
        let mask = limit - 1;
        let operation = if modulo { format!("%{limit}") } else { format!("&{mask}") };
        let prefix = format!("uint lane=callvalue()>>{shift};uint field=lane{operation};uint tag=field|1;");
        let guards = format!("if(tag==0||tag>={limit}){{revert;}}
            if((tag&1)!=1||(tag>>{bits})!=0){{revert;}}");
        let expected = word(((value >> shift) & mask) | 1);
        let (source, control, result) = match case {
            FieldComparison::ScalarGuards => (
                format!("{prefix}{guards}halt tag;"),
                format!("{prefix}halt tag;"),
                expected,
            ),
            FieldComparison::LocalEncoding => (
                format!("{prefix}halt (uint256).encode(tag);"),
                format!("halt (uint256).encode(((callvalue()>>{shift}){operation})|1);"),
                frame(&expected),
            ),
            FieldComparison::NarrowEncoding => (
                format!("{prefix}halt (uint{bits}).encode(tag);"),
                format!("{prefix}halt (uint256).encode(tag);"),
                frame(&expected),
            ),
            FieldComparison::EndToEnd => (
                format!("{prefix}{guards}halt (uint{bits}).encode(tag);"),
                format!("halt (uint256).encode(((callvalue()>>{shift})&{mask})|1);"),
                frame(&expected),
            ),
        };
        let label = format!("odd field {case:?} bits={bits} shift={shift} value={value} modulo={modulo}");
        budget(&label, &source, &control, value, result);
    }

    fn field_examples(case: FieldComparison) {
        for (bits, shift) in [(8, 0), (16, 7), (24, 19), (32, 32), (64, 63)] {
            masked_budget(case, bits, shift, 0x0123_4567_89ab_cdef, shift % 2 == 1);
        }
    }

    #[test]
    fn byte_and_nonbyte_shifts_retain_known_low_and_high_bits() {
        field_examples(FieldComparison::ScalarGuards);
    }

    #[test]
    fn encoding_an_unguarded_local_stays_close_to_the_inline_field() {
        field_examples(FieldComparison::LocalEncoding);
    }

    #[test]
    fn narrow_and_full_width_encoding_of_the_same_local_have_comparable_cost() {
        field_examples(FieldComparison::NarrowEncoding);
    }

    #[test]
    fn guarded_field_encoding_meets_the_end_to_end_budget() {
        field_examples(FieldComparison::EndToEnd);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn alternate_branch_order_and_field_width_preserve_all_versions(
            bytes in 1u32..=8, raw in any::<u64>(), path in 0u8..8, reversed in any::<bool>(),
            edge in 0u8..4,
        ) {
            let limit = 1u128 << (8*bytes);
            let raw = match edge {
                0 => limit-1,
                1 => limit,
                2 => 2*limit,
                _ => u128::from(raw),
            };
            nested_selection(8*bytes, raw, path, reversed);
        }

        #[test]
        fn repeated_diamonds_preserve_parallel_copies_and_overwritten_sources(
            path in any::<u8>(), left in any::<u16>(), right in any::<u16>(),
            choices in prop::collection::vec((any::<bool>(), any::<u8>()), 2..=8),
        ) {
            let mut source = format!("uint a={left};uint b={right};uint first=a;");
            let (mut a,mut b) = (u128::from(left), u128::from(right));
            for (bit,(invert,k)) in choices.into_iter().enumerate() {
                let relation = if invert { "==" } else { "!=" };
                source.push_str(&format!("if((callvalue()&{}){relation}0){{
                    uint prior=a;a=b;b=prior+{k};
                }}else{{b=b+{k};a=a^b;}}", 1u8 << bit));
                if ((path & (1u8 << bit)) != 0) ^ invert {
                    (a,b) = (b,a+u128::from(k));
                } else {
                    b += u128::from(k);
                    a ^= b;
                }
            }
            source.push_str("halt (uint256,uint256,uint256).encode(first,a,b);");
            let expected = [word(left.into()),word(a),word(b)].concat();
            check(&source, path.into(), frame(&expected));
        }

        #[test]
        fn partial_conditions_cannot_prove_a_later_remainder_safe(
            raw in 0u128..16, path in 0u8..8, amount in 0u128..1024, threshold in 0u128..32,
        ) {
            conditional_divisor(raw, path, amount, threshold);
        }

        #[test]
        fn wrapped_unsigned_facts_follow_runtime_shift_counts(shift in any::<u16>(), path in 0u8..8) {
            wrapped_join(shift, path);
        }

        #[test]
        fn signed_joins_respect_the_selected_shift_and_sign(
            magnitude in any::<u16>(), path in 0u8..4,
            shift in prop_oneof![0u16..=9, 255u16..=265, any::<u16>()],
        ) {
            signed_join(magnitude, path, shift);
        }

        #[test]
        fn proven_fields_do_not_pay_for_impossible_branches(
            bytes in 1u32..=8, shift in 0u32..64, value in any::<u64>(), modulo in any::<bool>(),
        ) {
            masked_budget(FieldComparison::ScalarGuards, 8*bytes, shift, value.into(), modulo);
        }

        #[test]
        fn unguarded_local_and_inline_encoding_use_the_same_field_expression(
            bytes in 1u32..=8, shift in 0u32..64, value in any::<u64>(), modulo in any::<bool>(),
        ) {
            masked_budget(FieldComparison::LocalEncoding, 8*bytes, shift, value.into(), modulo);
        }

        #[test]
        fn bounded_locals_keep_narrow_encoding_close_to_full_width_encoding(
            bytes in 1u32..=8, shift in 0u32..64, value in any::<u64>(), modulo in any::<bool>(),
        ) {
            masked_budget(FieldComparison::NarrowEncoding, 8*bytes, shift, value.into(), modulo);
        }

        #[test]
        fn guarded_fields_meet_the_end_to_end_encoding_budget_across_widths(
            bytes in 1u32..=8, shift in 0u32..64, value in any::<u64>(), modulo in any::<bool>(),
        ) {
            masked_budget(FieldComparison::EndToEnd, 8*bytes, shift, value.into(), modulo);
        }
    }
}

mod iterations {
    use super::*;
    use proptest::prelude::*;
    use sha3::{Digest, Keccak256};

    #[test]
    fn fallible_invariants_wait_for_the_first_reaching_iteration() {
        for (expression, valid) in [
            ("16/(8-key)", 16),
            ("items[key]", 16),
            ("len(slice(data,key,1))", 1),
            ("len((uint8).encode(key+248))", 32),
        ] {
            let source = format!("uint n=callvalue()&7;uint key=callvalue()>>8;
                uint[] items=[2,4,6,8,10,12,14,16];bytes data='abcdefgh';
                uint i=0;uint total=0;
                while{{
                    if(i==n){{break;}}i=i+1;
                    if(i<3){{continue;}}
                    if(n==3){{break;}}
                    if(n==4){{revert 'earlier';}}
                    total=total+{expression};
                }}halt total;");
            for n in [0, 2, 3] { check(&source, 8 << 8 | n, word(0)); }
            reject(&source, 8 << 8 | 4, frame(b"earlier"));
            reject(&source, 8 << 8 | 5, vec![]);
            check(&source, 7 << 8 | 5, word(3 * valid));
        }
    }

    fn changing_bound(initial: u128, turn: u128, next: u128, skip: bool) {
        let update = if skip {
            "if(i==turn){limit=next;continue;}acc=acc*16+i;"
        } else {
            "if(i==turn){limit=next;}else{acc=acc*16+i;}"
        };
        let source = format!("uint limit=callvalue()&15;uint turn=(callvalue()>>4)&15;
            uint next=callvalue()>>8;uint i=0;uint acc=0;
            while{{if(i>=limit){{break;}}i=i+1;{update}}}
            halt (acc*16+limit)*16+i;");
        let changed = turn > 0 && turn <= initial;
        let limit = if changed { next } else { initial };
        let trips = if changed { turn.max(next) } else { initial };
        let sum = (1..=trips).filter(|&i| i != turn).fold(0, |acc, i| acc * 16 + i);
        check(&source, initial | turn << 4 | next << 8, word((sum * 16 + limit) * 16 + trips));
    }

    #[test]
    fn header_rechecks_a_bound_changed_on_either_backedge() {
        for skip in [false, true] {
            for (initial, turn, next) in [(0, 1, 7), (3, 3, 7), (7, 3, 1), (7, 3, 3), (3, 4, 1)] {
                changing_bound(initial, turn, next, skip);
            }
        }
    }

    fn changed_lookup(rounds: u128, index: usize, turn: u128, change: u8) {
        let update = ["pop(items);", "items=[13,17];", "key=key+1;", "items[key]=23;"][change as usize];
        let source = format!("uint[] items=[3,5,7,11];uint key=callvalue()&3;
            uint n=(callvalue()>>2)&15;uint turn=callvalue()>>6;
            uint acc=items[key];uint i=0;
            while{{if(i==n){{break;}}i=i+1;
                acc=acc*32+items[key];
                if(i==turn){{{update}continue;}}
            }}halt acc;");
        let value = index as u128 | rounds << 2 | turn << 6;
        let mut items = vec![3u128, 5, 7, 11];
        let mut key = index;
        let mut acc = items[key];
        for i in 1..=rounds {
            let Some(&item) = items.get(key) else { return reject(&source, value, vec![]) };
            acc = acc * 32 + item;
            if i == turn {
                match change {
                    0 => { items.pop(); }
                    1 => items = vec![13, 17],
                    2 => key += 1,
                    _ => items[key] = 23,
                }
            }
        }
        check(&source, value, word(acc));
    }

    #[test]
    fn an_index_proven_before_the_loop_can_expire_on_the_next_visit() {
        for change in 0..4 {
            changed_lookup(2, 3, 2, change);
            changed_lookup(3, 3, 2, change);
            changed_lookup(4, 0, 2, change);
        }
    }

    fn nested_exit(rows: u128, stop: u128, path: u128) {
        let source = "fn visit(uint n,uint stop,uint path)->uint{
            uint d=3;uint total=0;uint i=0;
            while{if(i==n){break;}i=i+1;uint j=0;
                while{if(j==i){break;}j=j+1;
                    if(j==stop){d=i-j;if(path==1){return 500+total;}break;}
                    if(j==1){d=i+1;continue;}
                    total=total+j;
                }
                if(i==stop && path==2){continue;}
                total=total+120/d;
            }return total+d;
        }halt visit(callvalue()&15,(callvalue()>>4)&15,callvalue()>>8);";
        let value = rows | stop << 4 | path << 8;
        let mut d = 3;
        let mut total = 0;
        for i in 1..=rows {
            let hit = stop > 0 && stop <= i;
            let end = if hit { stop - 1 } else { i };
            total += (2..=end).sum::<u128>();
            if hit && path == 1 { return check(source, value, word(500 + total)); }
            d = if hit { i - stop } else { i + 1 };
            if d == 0 {
                if path == 2 { continue; }
                return reject(source, value, vec![]);
            }
            total += 120 / d;
        }
        check(source, value, word(total + d));
    }

    #[test]
    fn inner_break_invalidates_the_outer_divisor_but_return_and_continue_skip_its_use() {
        for path in 0..3 {
            for (rows, stop) in [(0, 1), (3, 4), (3, 3), (4, 2), (4, 1)] {
                nested_exit(rows, stop, path);
            }
        }
    }

    #[test]
    fn unsigned_induction_can_wrap_back_into_a_valid_index_range() {
        let source = "uint[] digits=[3,5,7,9];uint key=0-callvalue();uint i=0;uint acc=0;
            while{if(i==9){break;}i=i+1;acc=acc*10;
                if(key<len(digits)){acc=acc+digits[key];}key=key+1;
            }halt acc;";
        for delay in [0, 1, 5, 7, 8, 9, 10] {
            let expected = (0..9u128).fold(0, |acc, i| {
                let digit = if (delay..delay + 4).contains(&i) { 3 + 2 * (i - delay) } else { 0 };
                acc * 10 + digit
            });
            check(source, delay, word(expected));
        }
    }

    fn window_program(mode: u8) -> String {
        let (initial, position) = match mode {
            0 => ("", "uint at=first+i*step;"),
            1 => ("uint cursor=first;", "uint at=cursor;cursor=cursor+step;"),
            2 => ("", "uint at=first+(count-i-1)*step;"),
            3 => ("uint cursor=first+count*step;", "cursor=cursor-step;uint at=cursor;"),
            _ => unreachable!(),
        };
        format!("uint[] primes=[2,3,5,7,11,13,17,19,23,29];
            bytes bank='abcdefghi';uint first=callvalue()&15;uint step=(callvalue()>>4)&15;
            uint count=(callvalue()>>8)&15;uint skip=callvalue()>>12;
            uint i=0;{initial}bytes out=0x;
            while{{if(i>=count){{break;}}{position}i=i+1;
                if(i%3==skip){{continue;}}
                uint code=primes[at];bytes piece=slice(bank,at,1);
                out=concat(out,(uint8,bytes).encode(code,piece));
            }}halt out;")
    }

    fn window_output(start: usize, step: usize, count: usize, skip: usize, mode: u8) -> Option<Vec<u8>> {
        let mut expected = Vec::new();
        for i in 0..count {
            if (i + 1) % 3 == skip { continue; }
            let at = start + step * if mode < 2 { i } else { count - i - 1 };
            let byte = *b"abcdefghi".get(at)?;
            let prime = [2, 3, 5, 7, 11, 13, 17, 19, 23, 29][at];
            expected.extend(ethabi::encode(&[performance::num(prime), ethabi::Token::Bytes(vec![byte])]));
        }
        Some(frame(&expected))
    }

    fn selected_windows(start: usize, step: usize, count: usize, skip: usize, mode: u8) {
        let value = (start | step << 4 | count << 8 | skip << 12) as u128;
        let source = window_program(mode);
        match window_output(start, step, count, skip, mode) {
            Some(bytes) => check(&source, value, bytes),
            None => reject(&source, value, vec![]),
        }
    }

    #[test]
    fn successful_array_reads_do_not_prove_bounds_for_a_shorter_byte_source() {
        for mode in 0..4 {
            for (start, count, skip) in [(7, 3, 0), (7, 3, 1), (8, 3, 2), (10, 1, 1), (10, 0, 0)] {
                selected_windows(start, 1, count, skip, mode);
            }
        }
    }

    #[test]
    fn separate_forward_and_reverse_cursors_stay_close_to_direct_affine_positions() {
        for mode in [1, 3] {
            let expected = window_output(0, 1, 9, 2, mode).unwrap();
            budget("independent slice cursor", &window_program(mode), &window_program(mode - 1),
                1 << 4 | 9 << 8 | 2 << 12, expected);
        }
    }

    const BANK: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789+-";

    fn digest_program(lift: bool, mutation: &str) -> String {
        let expression = "bytes piece=slice(bank,start,width);
            bytes encoded=(uint8,bytes).encode(tag,piece);
            uint code=(uint(keccak(encoded))&65535)+len(piece);";
        let (outside, inside) = if lift { (expression, "") } else { ("", expression) };
        format!("uint n=callvalue()&31;uint start=(callvalue()>>8)&255;
            uint width=(callvalue()>>16)&255;uint tag=(callvalue()>>24)&255;
            bytes bank='{}';uint total=0;uint i=0;
            if(n==0){{halt 0;}}{outside}
            while{{if(i==n){{break;}}i=i+1;{mutation}{inside}total=3*total+code+i;}}
            halt total;", std::str::from_utf8(BANK).unwrap())
    }

    fn digest_code(tag: u128, bytes: &[u8]) -> u128 {
        let raw = ethabi::encode(&[performance::num(tag), ethabi::Token::Bytes(bytes.to_vec())]);
        let hash = Keccak256::digest(raw);
        u16::from_be_bytes([hash[30], hash[31]]) as u128 + bytes.len() as u128
    }

    #[test]
    fn an_invariant_range_depends_on_the_current_source_and_all_its_inputs() {
        for (mutation, bank, offset, width, tag) in [
            ("bank='ABCDEFGH';", &b"ABCDEFGH"[..], 2, 4, 19),
            ("start=4;", BANK, 4, 4, 19),
            ("width=5;", BANK, 2, 5, 19),
            ("tag=21;", BANK, 2, 4, 21),
            ("bank='short';", &b"short"[..], 2, 4, 19),
        ] {
            let source = digest_program(false, &format!("if(i==2){{{mutation}continue;}}"));
            let input = 2u128 << 8 | 4 << 16 | 19 << 24;
            let before = digest_code(19, &BANK[2..6]) + 1;
            check(&source, input | 2, word(before));
            if let Some(bytes) = bank.get(offset..offset + width) {
                check(&source, input | 3, word(before * 3 + digest_code(tag, bytes) + 3));
            } else {
                reject(&source, input | 3, vec![]);
            }
        }
    }

    #[test]
    fn shared_slice_encoding_and_hash_cost_stays_near_a_guarded_precomputation() {
        let source = digest_program(false, "");
        let equivalent = digest_program(true, "");
        for (start, width) in [(64, 0), (8, 31), (3, 32), (31, 33)] {
            let code = digest_code(203, &BANK[start..start + width]);
            let expected = (1..=12).fold(0, |acc, i| acc * 3 + code + i);
            let value = 12 | (start as u128) << 8 | (width as u128) << 16 | 203 << 24;
            budget("loop-invariant byte range", &source, &equivalent, value, word(expected));
        }
    }

    #[test]
    fn transitive_scalar_dependencies_cost_no_more_than_three_times_precomputation() {
        let source = |lift| {
            let value = "uint x=seed+1;uint y=(x*x+3)%251;
                uint z=(y+9)*x;uint factor=(z+1)/x+(y^seed)+x*y;";
            let (outside, inside) = if lift { (value, "") } else { ("", value) };
            format!("uint n=callvalue()&31;uint seed=(callvalue()>>8)&255;
                uint i=0;uint acc=0;{outside}
                while{{if(i==n){{break;}}i=i+1;{inside}acc=acc*3+factor+i;}}
                halt acc;")
        };
        for (n, seed) in [(9u128, 0u128), (17, 71), (25, 255)] {
            let x = seed + 1;
            let y = (x * x + 3) % 251;
            let factor = ((y + 9) * x + 1) / x + (y ^ seed) + x * y;
            let expected = (1..=n).fold(0, |acc, i| acc * 3 + factor + i);
            budget("loop-invariant scalar chain", &source(false), &source(true), n | seed << 8, word(expected));
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20))]

        #[test]
        fn generated_bounds_change_the_trip_count_only_after_the_update(
            initial in 0u128..=12, turn in 0u128..=13, next in 0u128..=12, skip in any::<bool>(),
        ) {
            changing_bound(initial, turn, next, skip);
        }

        #[test]
        fn generated_backedges_invalidate_exactly_the_next_read(
            rounds in 0u128..=8, index in 0usize..4, turn in 0u128..=9, change in 0u8..4,
        ) {
            changed_lookup(rounds, index, turn, change);
        }

        #[test]
        fn generated_inner_exits_preserve_the_selected_outer_path(
            rows in 0u128..=6, stop in 0u128..=7, path in 0u128..3,
        ) {
            nested_exit(rows, stop, path);
        }

        #[test]
        fn generated_affine_reads_follow_the_selected_iteration_only(
            start in 0usize..=11, step in 0usize..=4, count in 0usize..=7,
            skip in 0usize..3, mode in 0u8..4,
        ) {
            selected_windows(start, step, count, skip, mode);
        }
    }
}

mod ownership {
    use super::*;
    use proptest::prelude::*;

    fn words(values: &[u128]) -> Vec<u8> {
        let mut data = (values.len() as u32).to_le_bytes().to_vec();
        data.extend(values.iter().copied().flat_map(word));
        data
    }

    #[derive(Clone, Copy, Debug)]
    enum Edit {
        Pop,
        Append,
        ReplaceField,
        ReplaceRow,
        RebindRoot,
    }

    fn nested_access(edit: Edit, read: usize, write: usize, at: usize, enabled: bool) {
        let action = match edit {
            Edit::Pop => "pop(rows[dst].items);",
            Edit::Append => "push(rows[dst].items,99);",
            Edit::ReplaceField => "rows[dst].items=slice(rows[dst].items,1,1);",
            Edit::ReplaceRow => "rows[dst]=Row([95,96],97);",
            Edit::RebindRoot => "rows=change(rows,dst);",
        };
        let source = format!("struct Row {{uint[] items; uint stamp;}}
            fn change(Row[] xs,uint slot)->Row[]{{xs[slot].items=uint[]();return xs;}}
            Row[] rows=[Row([11,12,13],14),Row([21,22,23],24)];
            uint src=callvalue()&1;uint dst=(callvalue()>>1)&1;uint k=callvalue()>>3;
            if(k>=len(rows[src].items)){{revert 'first';}}
            Row[] saved=rows;uint first=rows[src].items[k];
            if((callvalue()&4)!=0){{{action}}}
            uint[] observed=[first,saved[src].items[k],rows[src].items[k],
                len(rows[dst].items),rows[dst].stamp,saved[dst].stamp];
            halt observed;");
        let input = (read | (write << 1) | ((enabled as usize) << 2) | (at << 3)) as u128;
        let original = [(vec![11, 12, 13], 14), (vec![21, 22, 23], 24)];
        let Some(&first) = original[read].0.get(at) else {
            return reject(&source, input, frame(b"first"));
        };
        let mut current = original.clone();
        if enabled {
            let (items, stamp) = &mut current[write];
            match edit {
                Edit::Pop => { items.pop(); }
                Edit::Append => items.push(99),
                Edit::ReplaceField => *items = vec![items[1]],
                Edit::ReplaceRow => { *items = vec![95, 96]; *stamp = 97; }
                Edit::RebindRoot => items.clear(),
            }
        }
        let Some(&next) = current[read].0.get(at) else {
            return reject(&source, input, vec![]);
        };
        check(&source, input, words(&[first, first, next, current[write].0.len() as u128,
            current[write].1, original[write].1]));
    }

    #[test]
    fn guarded_index_tracks_replacement_at_each_depth_and_each_join_edge() {
        for edit in [Edit::Pop, Edit::Append, Edit::ReplaceField, Edit::ReplaceRow, Edit::RebindRoot] {
            nested_access(edit, 1, 1, 2, true);
            nested_access(edit, 0, 0, 0, true);
            nested_access(edit, 1, 0, 2, true);
            nested_access(edit, 0, 0, 2, false);
        }
        nested_access(Edit::Append, 1, 1, 3, true);
    }

    fn changed_field(read: usize, write: usize, width: usize, divisor: u128, change_bytes: bool) {
        let source = "struct Cell {bytes payload;uint divisor;}
            Cell[] cells=[Cell(bytes(callvalue()+19),3),Cell(bytes(callvalue()+37),7)];
            uint src=callvalue()&1;uint dst=(callvalue()>>1)&1;
            Cell[] old=cells;
            uint before=uint(cells[src].payload)+84/cells[src].divisor;
            if((callvalue()&4)!=0){
                cells[dst].payload=slice(concat(bytes(callvalue()+101),bytes(callvalue()+207)),
                    0,(callvalue()>>3)&127);
            }else{cells[dst].divisor=callvalue()>>10;}
            uint again=uint(cells[src].payload)+84/cells[src].divisor;
            uint[] result=[before,again,uint(old[src].payload),old[src].divisor,
                len(cells[dst].payload),cells[dst].divisor];halt result;";
        let input = (read | (write << 1) | ((change_bytes as usize) << 2) | (width << 3)) as u128
            | (divisor << 10);
        let same = read == write;
        if same && (if change_bytes { width != 32 } else { divisor == 0 }) {
            return reject(source, input, vec![]);
        }
        let divisors = [3, 7];
        let original = input + [19, 37][read];
        let before = original + 84 / divisors[read];
        let payload = if same && change_bytes { input + 101 } else { original };
        let factor = if same && !change_bytes { divisor } else { divisors[read] };
        let size = if change_bytes { width as u128 } else { 32 };
        let written = if change_bytes { divisors[write] } else { divisor };
        check(source, input, words(&[before, payload + 84 / factor, original, divisors[read], size, written]));
    }

    #[test]
    fn replacing_a_field_invalidates_only_its_current_width_or_divisor() {
        for width in [0, 31, 32, 33, 64] {
            changed_field(0, 0, width, 0, true);
            changed_field(0, 1, width, 0, true);
        }
        for divisor in [0, 1, 4, 84] {
            changed_field(1, 1, 0, divisor, false);
            changed_field(1, 0, 0, divisor, false);
        }
    }

    fn moving_window(rounds: usize, pick: usize, stop: usize, step: usize, same: bool, helper: bool) {
        let read = if helper {
            "part(data,windows[0])"
        } else {
            "slice(data,windows[0].start,windows[0].size)"
        };
        let source = format!("struct Window {{uint start;uint size;}}
            struct View {{bytes latest;bytes keep;uint start;uint size;}}
            fn part(bytes raw,Window w)->bytes{{
                bytes suffix=slice(raw,w.start,len(raw)-w.start);
                return slice(suffix,0,w.size);
            }}
            Window[] windows=[Window(28,4),Window(28,4)];
            uint dst=callvalue()&1;uint n=(callvalue()>>1)&15;uint delta=callvalue()>>5;
            bytes data=concat(bytes(callvalue()),bytes(callvalue()+1));
            bytes latest=0x;bytes keep=0xab;uint i=0;
            while{{
                if(i==n){{break;}}
                bytes piece={read};
                if(i=={pick}){{keep=piece;}}
                latest=concat(piece,bytes(i));i=i+1;
                if(i%2==1){{windows[dst].start=windows[dst].start+delta;continue;}}
                if(i=={stop}){{break;}}
                windows[dst].size=windows[dst].size+delta;
                data=concat(bytes(callvalue()+i),bytes(callvalue()+i+1));
            }}
            halt View(latest,keep,windows[dst].start,windows[dst].size);");
        let input = (usize::from(!same) | (rounds << 1) | (step << 5)) as u128;
        let pool = |offset| [word(input + offset), word(input + offset + 1)].concat();
        let mut data = pool(0);
        let mut latest = vec![];
        let mut keep = vec![0xab];
        let (mut start, mut size) = (28, 4);
        for i in 0..rounds {
            let (offset, len) = if same { (start, size) } else { (28, 4) };
            let Some(piece) = data.get(offset..offset + len) else {
                return reject(&source, input, vec![]);
            };
            if i == pick { keep = piece.to_vec(); }
            latest = [piece, &word(i as u128)].concat();
            if i % 2 == 0 {
                start += step;
            } else if i + 1 == stop {
                break;
            } else {
                size += step;
                data = pool((i + 1) as u128);
            }
        }
        check(&source, input, frame(&[frame(&latest), frame(&keep), word(start as u128), word(size as u128)].concat()));
    }

    #[test]
    fn slice_checks_run_on_the_next_read_including_after_continue() {
        for helper in [false, true] {
            for (rounds, pick, stop, step, same) in [
                (0, 0, 0, 65, true), (1, 0, 0, 65, true), (2, 0, 0, 65, true),
                (3, 0, 2, 17, true), (3, 0, 0, 17, true), (4, 1, 0, 65, false),
                (3, 1, 0, 16, true), (6, 0, 0, 2, true),
            ] {
                moving_window(rounds, pick, stop, step, same, helper);
            }
        }
    }

    #[derive(Clone)]
    struct Batch {
        items: Vec<u128>,
        serial: u128,
    }

    impl Batch {
        fn encode(&self) -> Vec<u8> {
            frame(&[words(&self.items), word(self.serial)].concat())
        }
    }

    fn generations(rounds: u128, mask: u128, pick: u128, use_prior: bool, fail: bool) {
        let source = "struct Batch {uint[] items;uint serial;}
            struct History {Batch prior;Batch live;}
            struct Archive {History old;History current;Batch seed;uint[] frozen;uint[] view;}
            fn revise(History h,uint step,bool retain)->History{
                Batch at=h.live;
                if(retain){h.prior=at;}
                if(step%2==0){
                    h.live.items[step%4]=at.items[step%4]+step;
                    h.live.serial=step;return h;
                }
                uint[] next=slice(at.items,1,3);push(next,at.items[0]+step);
                h.live=Batch(next,step);return h;
            }
            fn project(History state,bool earlier)->uint[]{
                if(earlier){return slice(state.prior.items,1,2);}
                return slice(state.live.items,0,2);
            }
            fn finish(Archive result,bool abort){if(abort){revert result;}halt result;}
            uint n=callvalue()&15;uint bits=(callvalue()>>4)&255;
            uint take=(callvalue()>>12)&15;bool older=(callvalue()&65536)!=0;
            Batch first=Batch([10,20,30,40],0);
            History chain=History(first,first);
            uint[] view=project(chain,older);uint i=0;
            while{
                if(i==n){break;}
                bool keep=((bits>>i)&1)==1;i=i+1;
                chain=revise(chain,i,keep);
                if(i==take){view=project(chain,older);}
            }
            History before=chain;uint[] frozen=view;
            chain.live.items[0]=777;chain.prior.items[1]=888;
            first.items[2]=999;view[0]=111;
            finish(Archive(before,chain,first,frozen,view),(callvalue()&131072)!=0);";
        let input = rounds | (mask << 4) | (pick << 12)
            | (u128::from(use_prior) << 16) | (u128::from(fail) << 17);
        let mut first = Batch { items: vec![10, 20, 30, 40], serial: 0 };
        let mut prior = first.clone();
        let mut live = first.clone();
        let project = |prior: &Batch, live: &Batch| {
            if use_prior { prior.items[1..3].to_vec() } else { live.items[..2].to_vec() }
        };
        let mut view = project(&prior, &live);
        for i in 1..=rounds {
            if mask & (1 << (i - 1)) != 0 { prior = live.clone(); }
            if i % 2 == 0 {
                live.items[(i % 4) as usize] += i;
            } else {
                live.items.rotate_left(1);
                live.items[3] += i;
            }
            live.serial = i;
            if i == pick { view = project(&prior, &live); }
        }
        let before = frame(&[prior.encode(), live.encode()].concat());
        let frozen = words(&view);
        live.items[0] = 777;
        prior.items[1] = 888;
        first.items[2] = 999;
        view[0] = 111;
        let current = frame(&[prior.encode(), live.encode()].concat());
        let payload = frame(&[before, current, first.encode(), frozen, words(&view)].concat());
        if fail { reject(source, input, payload); } else { check(source, input, payload); }
    }

    #[test]
    fn returned_aggregates_preserve_unselected_versions_after_rebinding() {
        for (n, mask, pick, old, fail) in [
            (0, 0, 0, true, false), (1, 1, 1, false, true), (4, 0, 2, true, false),
            (5, 31, 1, true, true), (6, 42, 6, false, false), (7, 85, 8, true, true),
        ] {
            generations(n, mask, pick, old, fail);
        }
    }

    fn partial_kill(width: usize, edit: bool, exit: bool) {
        let source = "struct Pending {bytes data;uint stamp;}
            Pending item=Pending('start',callvalue());
            Pending initial=item;
            if((callvalue()&1)==1){
                item.data=slice(bytes(callvalue()),0,callvalue()>>2);
                item.stamp=item.stamp+17;
            }else{
                item.data=concat(initial.data,0xab);
                item.stamp=item.stamp+9;
            }
            if((callvalue()&2)!=0){revert item;}
            item.data=initial.data;
            halt item;";
        let input = ((width << 2) | (edit as usize) | ((exit as usize) << 1)) as u128;
        if edit && width > 32 {
            return reject(source, input, vec![]);
        }
        let data = match (exit, edit) {
            (true, true) => word(input)[..width].to_vec(),
            (true, false) => b"start\xab".to_vec(),
            (false, _) => b"start".to_vec(),
        };
        let stamp = input + if edit { 17 } else { 9 };
        let payload = frame(&[frame(&data), word(stamp)].concat());
        if exit { reject(source, input, payload); } else { check(source, input, payload); }
    }

    #[test]
    fn overwriting_one_field_preserves_the_other_and_prior_failure_order() {
        for (edit, exit) in [(true, true), (true, false), (false, true), (false, false)] {
            partial_kill(32, edit, exit);
            partial_kill(33, edit, exit);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20))]

        #[test]
        fn dynamic_writes_change_only_the_addressed_generation(
            action in prop::sample::select(vec![Edit::Pop, Edit::Append, Edit::ReplaceField,
                Edit::ReplaceRow, Edit::RebindRoot]),
            src in 0usize..2, dst in 0usize..2, pos in 0usize..5, enabled in any::<bool>(),
        ) {
            nested_access(action, src, dst, pos, enabled);
        }

        #[test]
        fn changing_one_component_preserves_the_checks_for_other_components(
            src in 0usize..2, dst in 0usize..2, width in 0usize..=64,
            divisor in 0u128..6, change_bytes in any::<bool>(),
        ) {
            changed_field(src, dst, width, divisor, change_bytes);
        }

        #[test]
        fn captured_ranges_survive_new_sources_and_partial_index_changes(
            n in 0usize..9, pick in 0usize..9, stop in 0usize..9, step in 0usize..40,
            same in any::<bool>(), helper in any::<bool>(),
        ) {
            moving_window(n, pick, stop, step, same, helper);
        }

        #[test]
        fn independently_scheduled_versions_cross_helper_frames(
            rounds in 0u128..9, mask in 0u128..256, pick in 0u128..10,
            older in any::<bool>(), fail in any::<bool>(),
        ) {
            generations(rounds, mask, pick, older, fail);
        }

        #[test]
        fn conditional_early_exits_observe_the_preceding_field_write(
            width in 0usize..40, edit in any::<bool>(), exit in any::<bool>(),
        ) {
            partial_kill(width, edit, exit);
        }
    }

    #[test]
    fn fields_overwritten_on_both_edges_do_not_require_building_intermediate_payloads() {
        let program = |update| format!("struct Packet {{uint key;bytes body;}}
            Packet result=Packet(callvalue(),0x);uint sum=0;uint i=0;
            while{{if(i==(callvalue()&15)){{break;}}
                {update}sum=sum+i;i=i+1;
            }}
            if((callvalue()&16)==0){{result.body=bytes(sum);}}
            else{{result.body=bytes(sum+1);}}
            halt result;");
        let source = program("result.body=concat(result.body,bytes(i));");
        let control = program("");
        for input in [15u128, 28] {
            let total = (0..(input & 15)).sum::<u128>() + (input >> 4);
            let expected = frame(&[word(input), frame(&word(total))].concat());
            budget("overwritten payload", &source, &control, input, expected);
        }
    }

    #[test]
    fn old_views_retain_their_range_and_value_when_the_parent_is_rebound() {
        let program = |setup, term| format!("fn read(bytes blockData,uint offset)->uint{{
                return uint(slice(blockData,offset,32));
            }}
            bytes parent=concat(bytes(callvalue()+5),bytes(callvalue()+7));
            bytes pinned=parent;uint pos=((callvalue()>>4)&1)*32;
            uint n=(callvalue()&15)+1;uint i=0;uint total=0;
            {setup}
            while{{if(i==n){{break;}}
                parent=bytes(i);total=total+{term};i=i+1;
            }}
            halt concat(parent,bytes(total));");
        let source = program("", "read(pinned,pos)");
        let control = program("uint selected=read(pinned,pos);", "selected");
        for input in [15u128, 30] {
            let n = (input & 15) + 1;
            let selected = input + if input & 16 == 0 { 5 } else { 7 };
            let expected = frame(&[word(n - 1), word(n * selected)].concat());
            budget("stable derived view", &source, &control, input, expected);
        }
    }

    #[test]
    fn private_edits_to_an_unobserved_return_slot_do_not_force_caller_copies() {
        let program = |update| format!("fn fold(uint[] data,uint n)->(uint[] changed,uint score){{
                uint i=0;uint sum=0;
                while{{if(i==n){{break;}}
                    {update}sum=sum+i;i=i+1;
                }}
                return (data,sum);
            }}
            uint[] original=[callvalue(),9,11,13];
            (uint[] ignored,uint total)=fold(original,callvalue()&15);
            halt original[0]+total;");
        let source = program("data[i%4]=data[i%4]+i;");
        let control = program("");
        let input = 31;
        let total = (0..(input & 15)).sum::<u128>();
        budget("unused aggregate return", &source, &control, input, word(input + total));
    }
}

mod effects {
    use super::*;
    use proptest::prelude::*;
    use revm::primitives::{Address, U256, hex};

    const ACCEPT: [u8; 20] = [0x88; 20];
    const DECLINE: [u8; 20] = [0x99; 20];
    type Visit = ([u8; 20], u128, u128);

    fn counters() -> [([u8; 20], Vec<u8>); 2] {
        let code = |exit| {
            let mut body = hex::decode("5f54600101805f555f5260205fa060205f").unwrap();
            body.push(exit);
            body
        };
        [(ACCEPT, code(0xf3)), (DECLINE, code(0xfd))]
    }

    fn program(body: &str) -> String {
        format!("fn visit(bool commit,uint amount,uint tag)->uint{{
            address target=0x{};
            if(!commit){{target=0x{};}}
            (bool ok,bytes data)=call(target,amount,bytes(tag));
            if(ok!=commit){{revert 'status';}}
            return uint(data);
        }}{body}", hex::encode(ACCEPT), hex::encode(DECLINE))
    }

    fn assert_visits(case: &Case, effects: &Effects, visits: &[Visit]) {
        let sender = fixture().env.executor;
        let trace: Vec<_> = visits.iter().map(|&(to, amount, tag)| {
            (sender, Address::from(to), U256::from(amount), word(tag))
        }).collect();
        assert_eq!(effects.calls, trace, "{}: call order", case.name);
        let target = Address::from(ACCEPT);
        let committed: Vec<_> = visits.iter()
            .filter(|v| !case.revert && v.0 == ACCEPT).collect();
        let transferred = committed.iter().map(|v| v.1).sum::<u128>();
        let balance = |who| effects.balances.get(&who).copied().unwrap_or_default();
        assert_eq!(balance(target), U256::from(transferred));
        assert_eq!(balance(Address::from(DECLINE)), U256::ZERO);
        let remaining = if case.revert { 0 } else { case.value - transferred };
        assert_eq!(balance(sender), U256::from(remaining));
        assert_eq!(effects.storage.len(), usize::from(!committed.is_empty()));
        if !committed.is_empty() {
            assert_eq!(effects.storage[&(target, U256::ZERO)], U256::from(committed.len()));
        }
        assert_eq!(effects.logs.len(), committed.len());
        for (i, log) in effects.logs.iter().enumerate() {
            assert_eq!(log.address, target);
            assert!(log.data.topics().is_empty());
            assert_eq!(log.data.data.as_ref(), word(i as u128 + 1).as_slice());
        }
    }

    fn observe(code: &[u8], value: u128, expected: Vec<u8>, revert: bool, visits: &[Visit]) {
        let case = example("external effects", value, expected, revert, visits.len());
        let (_, effects) = run(&case, "behavior", code, SpecId::PRAGUE, &counters());
        assert_visits(&case, &effects, visits);
    }

    #[test]
    fn a_join_preserves_local_values_but_refreshes_balances_and_callee_state() {
        let code = compile(&program("struct Report {uint before;uint first;uint left;
            uint reply;uint after;uint last;uint paid;}
            uint before=balance(self());
            uint first=visit(true,1,11);
            uint left=balance(self());
            uint reply=0;
            if((callvalue()&1)==1){reply=visit(true,2,12);}
            else{reply=visit(false,2,13);}
            uint after=balance(self());
            uint last=visit(true,1,14);
            halt Report(before,first,left,reply,after,last,before-balance(self()));"));
        for value in [4u128,5,12,13] {
            let ok = value & 1 == 1;
            let paid = if ok { 2 } else { 0 };
            let result = [value, 1, value-1, if ok { 2 } else { 1 }, value-1-paid,
                if ok { 3 } else { 2 }, paid+2].map(word).concat();
            observe(&code, value, result, false, &[
                (ACCEPT,1,11), if ok { (ACCEPT,2,12) } else { (DECLINE,2,13) }, (ACCEPT,1,14)
            ]);
        }
    }

    #[test]
    fn the_first_reachable_exit_controls_which_effects_commit() {
        let code = compile(&program("fn divisor(uint n)->uint{
                visit(true,1,20);
                if(n==0){revert 'before';}
                return n-1;
            }
            fn evaluate(uint n)->uint{
                uint divisorValue=divisor(n);
                uint q=visit(true,1,30)/divisorValue;
                if(n==2){halt visit(true,1,40);}
                if(n==3){revert q;}
                return q;
            }
            uint mode=callvalue()&7;
            visit(true,1,10);
            if(mode<5){evaluate(mode);}
            halt visit(true,1,50);"));
        for (mode, tags, failed, expected) in [
            (0u128, vec![10,20], true, frame(b"before")),
            (1, vec![10,20,30], true, vec![]),
            (2, vec![10,20,30,40], false, word(4)),
            (3, vec![10,20,30], true, word(1)),
            (4, vec![10,20,30,50], false, word(4)),
            (5, vec![10,50], false, word(2)),
        ] {
            let calls: Vec<_> = tags.into_iter().map(|tag| (ACCEPT,1,tag)).collect();
            observe(&code, 8+mode, expected, failed, &calls);
        }
    }

    #[test]
    fn branches_that_skip_a_fallible_call_never_evaluate_its_argument() {
        let code = compile(&program("fn maybe(uint n)->bool{
                return visit(true,1,12/n)>0;
            }
            uint x=callvalue()&3;
            bool reached=(x==0 || maybe(x)) && (x!=1 || maybe(x-1));
            if(reached){halt visit(true,1,77);}
            revert 'skipped';"));
        observe(&code, 4, word(1), false, &[(ACCEPT,1,77)]);
        observe(&code, 5, vec![], true, &[(ACCEPT,1,12)]);
        observe(&code, 6, word(2), false, &[(ACCEPT,1,6),(ACCEPT,1,77)]);
        observe(&code, 7, word(2), false, &[(ACCEPT,1,4),(ACCEPT,1,77)]);
    }

    #[test]
    fn read_only_helpers_do_not_make_gas_observations_interchangeable() {
        let code = compile(&program("fn remaining()->uint{return gas();}
            uint previous=remaining();uint i=0;
            while{if(i==3){break;}
                uint start=remaining();
                if(start>=previous){revert 'stale';}
                if((callvalue()&1)==i){visit(true,0,i);}
                previous=remaining();
                if(previous>=start){revert 'order';}
                i=i+1;
            }
            halt previous>remaining();"));
        for input in [0u128,1] {
            observe(&code, input, vec![1], false, &[(ACCEPT,0,input)]);
        }
    }

    #[test]
    fn creating_code_invalidates_code_size_hash_and_balance_on_only_the_taken_path() {
        use sha3::{Digest, Keccak256};

        let salt = word(17);
        let init = [0x60, 1, 0x5f, 0xf3];
        let mut preimage = vec![0xff];
        preimage.extend_from_slice(fixture().env.executor.as_slice());
        preimage.extend_from_slice(&salt);
        preimage.extend(Keccak256::digest(init));
        let target = hex::encode(&Keccak256::digest(preimage)[12..]);
        let source = format!("address dst=0x{target};
            uint before=extcodesize(dst);
            bytes prev=extcodehash(dst);
            uint balanceBefore=balance(dst);
            if(callvalue()>0){{
                (bool ok,address deployed)=create2(bytes(17),1,0x60015ff3);
                if(!ok || deployed!=dst){{revert 'create';}}
            }}
            halt before==0 && balanceBefore==0 && extcodesize(dst)==callvalue()
                && balance(dst)==callvalue() && (prev!=extcodehash(dst))==(callvalue()>0);");
        for value in [0,1] { check(&source,value,vec![1]); }
    }

    fn loop_program() -> Vec<u8> {
        compile(&program("uint route=callvalue()>>4;
            uint n=callvalue()&15;
            uint i=0;uint seen=0;
            while{if(i==n){break;}
                uint step=route&3;route=route>>2;i=i+1;
                if(step==0){continue;}
                if(step==3){break;}
                uint before=balance(self());
                uint result=visit(step==1,1,i);
                seen=seen*32+2*result+(before-balance(self()));
            }
            if((callvalue()&16777216)!=0){revert seen;}
            halt seen;"))
    }

    fn visit_plan(code: &[u8], actions: &[u8], rollback: bool) {
        let mut value = (1u128 << 25) | (u128::from(rollback) << 24) | actions.len() as u128;
        let mut visits = Vec::new();
        let mut seen = 0;
        let mut accepted = 0;
        for (i, &step) in actions.iter().enumerate() {
            value |= u128::from(step) << (4 + 2*i);
        }
        for (i, &step) in actions.iter().enumerate() {
            match step {
                0 => continue,
                1 => accepted += 1,
                2 => (),
                3 => break,
                _ => unreachable!(),
            }
            visits.push((if step==1 { ACCEPT } else { DECLINE }, 1, (i+1) as u128));
            seen = seen*32 + if step==1 { 2*accepted+1 } else { 2 };
        }
        observe(code, value, word(seen), rollback, &visits);
    }

    #[test]
    fn effects_before_continue_break_and_revert_remain_ordered() {
        let code = loop_program();
        for steps in [&[][..], &[0,0,3], &[1,2,1,0,2,3,1], &[2,2,1,1,1,1,1,1]] {
            visit_plan(&code,steps,false);
            visit_plan(&code,steps,true);
        }
    }

    const ORACLE: [u8; 20] = [0xaa; 20];

    fn reply_program() -> Vec<u8> {
        compile(&program(&format!("fn select(bytes previous)->bytes{{
                (bool ok,bytes result)=call(0x{},0,'packet');
                if(!ok){{revert result;}}
                if((callvalue()&1)==0){{return previous;}}
                return result;
            }}
            bytes packet=(uint8,bytes).encode(callvalue()&255,'old');
            (uint8,bytes).decode(packet);
            visit(true,0,5);
            packet=select(packet);
            (uint8,bytes).decode(packet);
            visit(true,0,6);
            if((callvalue()&2)!=0){{halt 1;}}
            (uint id,bytes data)=(uint8,bytes).decode(packet);
            halt id*1000+len(data);",hex::encode(ORACLE))))
    }

    fn reply(code: &[u8], value: u128, id: u8, bytes: Vec<u8>, fault: u8) {
        use ethabi::{encode, Token};
        let size = bytes.len() as u128;
        let mut body = encode(&[performance::num(id.into()),Token::Bytes(bytes)]);
        match fault {
            0 | 1 => (),
            2 => body[30] = 1,
            3 => body[63] = 96,
            4 => body.extend(word(0)),
            5 => { body.pop(); }
            6 => body.clear(),
            7 => body[64..96].fill(0xff),
            _ => unreachable!(),
        }
        let [hi,lo] = u16::try_from(body.len()).unwrap().to_be_bytes();
        let mut runtime = vec![0x61,hi,lo,0x80,0x60,10,0x5f,0x39,0x5f,if fault==1 {0xfd} else {0xf3}];
        runtime.extend_from_slice(&body);
        let replace = value & 1 != 0;
        let failed = fault == 1 || (replace && fault != 0);
        let payload = if fault == 1 { frame(&body) }
            else if failed { vec![] }
            else if value & 2 != 0 { word(1) }
            else if replace { word(u128::from(id)*1000+size) }
            else { word((value&255)*1000+3) };
        let mut contracts = counters().to_vec();
        contracts.push((ORACLE,runtime));
        let case = example("validated replacement",value,payload,failed,if failed {2} else {3});
        let (_,effects) = run(&case,"behavior",code,SpecId::PRAGUE,&contracts);
        let sender = fixture().env.executor;
        let mut trace = vec![
            (sender,Address::from(ACCEPT),U256::ZERO,word(5)),
            (sender,Address::from(ORACLE),U256::ZERO,b"packet".to_vec()),
        ];
        if !failed { trace.push((sender,Address::from(ACCEPT),U256::ZERO,word(6))); }
        assert_eq!(effects.calls,trace);
        assert_eq!(effects.logs.len(),if failed {0} else {2});
        assert_eq!(effects.storage.get(&(Address::from(ACCEPT),U256::ZERO)).copied(),
            (!failed).then_some(U256::from(2)));
    }

    #[test]
    fn validation_does_not_follow_a_replacement_across_calls_or_joins() {
        let code = reply_program();
        for fault in 0..=7 {
            for mode in 0..=3 {
                reply(&code,mode,255,vec![0xee;33],fault);
            }
        }
    }

    fn around_payment(setup: &str, operation: &str) -> Vec<u8> {
        let repeated = operation.repeat(8);
        compile(&program(&format!("uint base=callvalue()&31;uint d=base+1;
            uint before=balance(self());{setup}
            {repeated}uint receipt=visit(true,1,d);{repeated}
            halt receipt+d+(before-balance(self()));")))
    }

    fn payment_budget(label: &str, candidate: &[u8], reference: &[u8]) {
        for value in [1u128,31,32,255] {
            let d = (value&31)+1;
            let visits = [(ACCEPT,1,d)];
            observe(candidate, value, word(d+2), false, &visits);
            let case = example(label, value, word(d+2), false, 1);
            let effects = compare(&case, candidate, reference, &counters());
            assert_visits(&case, &effects, &visits);
        }
    }

    #[test]
    fn local_range_proofs_survive_a_call_while_account_reads_are_refreshed() {
        let checked = around_payment("bytes input=bytes(callvalue());",
            "4096/d;4096%d;(uint8).encode(d);slice(input,base,1);");
        payment_budget("stable locals around calls", &checked, &around_payment("", ""));
    }

    #[test]
    fn repeated_call_value_slices_stay_close_to_a_single_named_byte_source() {
        let inline = around_payment("", "slice(bytes(callvalue()),base,1);");
        let named = around_payment("bytes input=bytes(callvalue());", "slice(input,base,1);");
        payment_budget("repeated call value slices", &inline, &named);
    }

    #[test]
    fn combined_arithmetic_encoding_and_inline_slicing_stay_within_the_payment_budget() {
        let combined = around_payment("",
            "4096/d;4096%d;(uint8).encode(d);slice(bytes(callvalue()),base,1);");
        payment_budget("combined checks around calls", &combined, &around_payment("", ""));
    }

    #[test]
    fn skipped_fallible_paths_do_not_charge_for_unreachable_effects() {
        let repeated = "if(k>255){visit(true,1,k);halt 0;}".repeat(12);
        let source = compile(&program(&format!("uint k=callvalue()&255;{repeated}halt visit(true,0,k);")));
        let reference = compile(&program("halt visit(true,0,callvalue()&255);"));
        for input in [0u128,1,255,256,65535] {
            let case = example("unreachable effect", input,word(1),false,1);
            let effects = compare(&case,&source,&reference,&counters());
            assert_visits(&case,&effects,&[(ACCEPT,0,input&255)]);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn stateful_paths_keep_exact_effects_and_first_exit(
            actions in prop::collection::vec(0u8..4,0..=9), rollback in any::<bool>()
        ) {
            visit_plan(&loop_program(),&actions,rollback);
        }

        #[test]
        fn a_new_reply_invalidates_only_the_selected_binding(
            input in any::<u16>(), id in any::<u8>(), bytes in prop::collection::vec(any::<u8>(),0..=97),
            fault in 0u8..=7
        ) {
            let code = reply_program();
            let value = u128::from(input);
            reply(&code,value,id,bytes.clone(),fault);
            reply(&code,value^1,id,bytes,fault);
        }
    }
}
