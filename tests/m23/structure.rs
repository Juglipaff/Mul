use super::*;

const JUMPI: u8 = 0x01;
const RETURN: u8 = 0x02;
const REVERT: u8 = 0x03;
const CALL: u8 = 0x05;
const CREATE: u8 = 0x06;
const CREATE2: u8 = 0x07;
const DUP: u8 = 0x08;
const SWAP: u8 = 0x09;
const POP: u8 = 0x0a;
const CALLVALUE: u8 = 0x16;
const EXTCODECOPY: u8 = 0x1b;
const SHA3: u8 = 0x1d;
const ADD: u8 = 0x1e;
const EQ: u8 = 0x28;

#[derive(Default)]
struct Tape(Vec<u8>);

impl Tape {
    fn op(&mut self, opcode: u8) {
        self.0.push(opcode);
    }

    fn push(&mut self, bytes: &[u8]) {
        self.op(0);
        self.0.extend((bytes.len() as u32).to_be_bytes());
        self.0.extend(bytes);
    }

    fn pair(&mut self, op: u8, offset: u32, size: u32) {
        self.push(&[offset.to_be_bytes(), size.to_be_bytes()].concat());
        self.op(op);
    }

    fn address(&mut self) -> usize {
        self.push(&[0; 4]);
        self.0.len() - 4
    }

    fn branch(&mut self) -> usize {
        let slot = self.address();
        self.op(JUMPI);
        slot
    }

    fn jump(&mut self) -> usize {
        self.push(&[1]);
        self.branch()
    }

    fn bind(&mut self, slot: usize) {
        let target = (self.0.len() as u32).to_be_bytes();
        self.0[slot..slot+4].copy_from_slice(&target);
    }

    fn when_zero(&mut self) -> usize {
        self.op(CALLVALUE);
        self.push(&[0; 32]);
        self.op(EQ);
        self.branch()
    }

    fn response(&mut self, target: [u8; 20], payload: &[u8]) {
        self.push(payload);
        self.push(&target);
        self.push(&[0; 32]);
        self.push(&(payload.len() as u32).to_be_bytes());
        self.op(CALL);
    }

    fn valid(&self) {
        bytecode::validate(&self.0).unwrap_or_else(|e| panic!("valid tape rejected: {e:#}"));
    }

    fn reject(&self, reasons: &str) {
        let check = || {
            let e = bytecode::validate(&self.0).expect_err("invalid tape accepted");
            format!("{e:#}").to_lowercase()
        };
        let first = check();
        assert!(reasons.split('|').any(|s| first.contains(s)), "{first}");
        assert_eq!(first, check());
    }

    fn invalid_stack(&self) {
        self.reject("stack|operand|underflow|bounds|width|region|overlap|size|length");
    }
}

fn diamond(left: &[u8], right: &[u8]) -> Tape {
    let mut t = Tape::default();
    let alternate = t.when_zero();
    t.push(left);
    let end = t.jump();
    t.bind(alternate);
    t.push(right);
    t.bind(end);
    t
}

#[test]
fn one_short_predecessor_is_not_hidden_by_the_other_branch() {
    for (a,b) in [(64,63), (63,64), (63,63)] {
        let mut t = diamond(&vec![0;a], &vec![0;b]);
        t.op(ADD);
        t.pair(RETURN, 0, 32);
        t.invalid_stack();
    }
}

#[test]
fn both_paths_can_supply_a_common_prefix_with_different_heights() {
    let mut t = diamond(b"abc", b"xyzmore");
    t.pair(RETURN, 0, 3);
    t.valid();
    assert_eq!(execute(&t.0, 0), Returned(b"xyz".to_vec()));
    assert_eq!(execute(&t.0, 1), Returned(b"abc".to_vec()));
}

#[test]
fn branch_that_terminates_does_not_participate_in_join() {
    for exit in [RETURN, REVERT] {
        let mut t = Tape::default();
        let other = t.when_zero();
        t.pair(exit, 0, 0);
        t.bind(other);
        t.push(b"ok");
        t.pair(RETURN, 0, 2);
        t.valid();
        assert_eq!(execute(&t.0, 0), Returned(b"ok".to_vec()));
        assert_eq!(execute(&t.0, 1), if exit == RETURN { Returned(vec![]) } else { Reverted(vec![]) });
    }
}

#[test]
fn impossible_edges_do_not_cause_stack_errors() {
    for condition in [0, 1, 255] {
        let mut t = Tape::default();
        t.push(&[condition]);
        let taken = t.branch();
        if condition != 0 { t.op(ADD); }
        t.pair(RETURN, 0, 0);
        t.bind(taken);
        if condition == 0 { t.op(ADD); }
        t.pair(RETURN, 0, 0);
        t.valid();
        assert_eq!(execute(&t.0, 0), Returned(vec![]));
    }
}

#[test]
fn unreachable_instructions_have_no_runtime_operand_requirements() {
    for exit in [RETURN, REVERT] {
        let mut t = Tape::default();
        t.pair(exit, 0, 0);
        t.op(ADD);
        t.pair(DUP, 30, 2);
        t.valid();
    }
}

#[test]
fn unreachable_bytes_still_require_valid_structure() {
    for (suffix, reasons) in [
        (vec![0xff], "opcode|instruction"),
        (vec![0,0,0,0], "push|truncat|header"),
        (vec![0,0,0,0,2,1], "push|truncat|payload"),
    ] {
        let mut t = Tape::default();
        t.pair(RETURN, 0, 0);
        t.0.extend(suffix);
        t.reject(reasons);
    }
    let mut t = Tape::default();
    t.pair(REVERT, 0, 0);
    t.push(&[1,0,0,0,2]);
    t.op(JUMPI);
    t.reject("jump|boundary|target");
}

#[test]
fn backedge_revisits_header_with_one_fewer_byte() {
    let mut t = Tape::default();
    t.push(&[1]);
    let header = t.0.len() as u32;
    t.push(&header.to_be_bytes());
    t.op(JUMPI);
    t.pair(RETURN, 0, 0);
    t.invalid_stack();
}

#[test]
fn backward_target_after_early_jump_receives_its_actual_height() {
    let mut t = Tape::default();
    let entry = t.jump();
    let header = t.0.len() as u32;
    t.op(ADD);
    t.pair(RETURN, 0, 32);
    t.bind(entry);
    t.push(&[0; 63]);
    t.push(&[1]);
    t.push(&header.to_be_bytes());
    t.op(JUMPI);
    t.invalid_stack();
}

#[test]
fn stable_and_growing_backedges_keep_a_valid_exit() {
    for growth in [0, 1, 32] {
        let mut t = Tape::default();
        t.push(b"head");
        let header = t.0.len() as u32;
        t.push(&vec![42;growth]);
        t.op(CALLVALUE);
        t.push(&[0;32]);
        t.op(EQ);
        t.push(&header.to_be_bytes());
        t.op(JUMPI);
        t.pair(RETURN, 0, 4);
        t.valid();
        assert_eq!(execute(&t.0, 1), Returned(b"head".to_vec()));
    }
}

fn continuation(data: &[u8], requested: u32) -> Tape {
    let mut t = Tape::default();
    t.push(data);
    t.push(&[1]);
    let resume = t.address();
    let callee = t.jump();
    t.bind(resume);
    t.pair(RETURN, 0, requested);
    t.bind(callee);
    t.op(JUMPI);
    t
}

#[test]
fn known_return_address_reaches_continuation_with_link_consumed() {
    let ok = continuation(b"link", 4);
    ok.valid();
    assert_eq!(execute(&ok.0, 0), Returned(b"link".to_vec()));
    continuation(b"link", 5).invalid_stack();
}

#[test]
fn runtime_selected_destination_is_not_assumed_to_be_immediate() {
    let mut t = Tape::default();
    t.push(&[1]);
    t.op(CALLVALUE);
    t.pair(POP, 1, 28);
    t.op(JUMPI);
    let resume = t.0.len();
    t.push(b"ok");
    t.pair(RETURN, 0, 2);
    t.valid();
    assert_eq!(execute(&t.0, resume as u128), Returned(b"ok".to_vec()));
}

#[test]
fn all_known_ranges_checked_after_join() {
    for op in [RETURN, REVERT, SHA3, DUP, SWAP, POP] {
        let mut t = diamond(&[0;16], &[0;16]);
        t.pair(op, 15, 2);
        t.invalid_stack();
    }
}

#[test]
fn swap_must_be_disjoint_even_when_both_slices_fit() {
    let mut t = Tape::default();
    t.push(b"12345678");
    t.pair(SWAP, 1, 4);
    t.invalid_stack();
}

#[test]
fn pop_removes_payload_and_its_header_before_next_instruction() {
    let mut t = Tape::default();
    t.push(&[0; 64]);
    t.pair(POP, 0, 1);
    t.op(ADD);
    t.invalid_stack();
}

#[test]
fn split_pushes_preserve_size_and_target_information() {
    let mut t = Tape::default();
    t.push(b"abc");
    t.push(&2u32.to_be_bytes());
    t.push(&2u32.to_be_bytes());
    t.op(DUP);
    t.invalid_stack();
}

#[test]
fn dynamic_responses_do_not_mask_invalid_known_destinations() {
    let mut t = Tape::default();
    t.response(runtime::ECHO, b"x");
    t.push(&[1,0,0]);
    t.push(&[0,1]);
    t.op(JUMPI);
    t.reject("jump|boundary|target");
}

#[test]
fn variable_response_does_not_poison_independent_bad_branch() {
    let mut t = Tape::default();
    let other = t.when_zero();
    t.response(runtime::ECHO, b"reply");
    let join = t.jump();
    t.bind(other);
    t.push(&[0; 31]);
    t.bind(join);
    t.pair(RETURN, 0, 32);
    t.invalid_stack();
}

#[test]
fn unknown_response_size_does_not_imply_a_short_stack() {
    for (target, success) in [(runtime::ECHO, 1), (runtime::FAIL, 0)] {
        let mut t = Tape::default();
        t.response(target, b"reply");
        t.pair(RETURN, 0, 10);
        t.valid();
        assert_eq!(execute(&t.0, 0), Returned([b"reply".as_slice(), &[0,0,0,5,success]].concat()));
    }
}

#[test]
fn length_prefixed_operations_require_their_input_payload() {
    for (op, header) in [(CALL,56), (CREATE,36), (CREATE2,68)] {
        let mut t = Tape::default();
        t.push(&vec![0;header-4]);
        t.push(&1u32.to_be_bytes());
        t.op(op);
        t.invalid_stack();
    }
}

#[test]
fn creation_results_leave_exactly_address_and_status() {
    for (op, header) in [(CREATE,36), (CREATE2,68)] {
        for size in [21,22] {
            let mut t = Tape::default();
            t.push(&vec![0;header]);
            t.op(op);
            t.pair(RETURN, 0, size);
            if size == 21 { t.valid(); } else { t.invalid_stack(); }
        }
    }
}

#[test]
fn fixed_copy_length_survives_until_a_later_operation() {
    for length in [0u32, 31, 32, 33] {
        let mut t = Tape::default();
        t.push(&[0; 24]);
        t.push(&length.to_be_bytes());
        t.op(EXTCODECOPY);
        t.push(&[0;32]);
        t.op(ADD);
        t.pair(RETURN, 0, 32);
        if length < 32 { t.invalid_stack(); } else { t.valid(); }
    }
}

#[test]
fn large_operand_ends_cannot_wrap_to_an_in_bounds_range() {
    for op in [RETURN, REVERT, SHA3, DUP, SWAP, POP] {
        let mut t = diamond(&[0; 32], &[0; 64]);
        t.pair(op, u32::MAX, 2);
        t.invalid_stack();
    }
}

#[test]
fn independently_safe_and_short_branch_operands_cannot_be_merged_by_height_alone() {
    let mut t = Tape::default();
    t.push(b"1234");
    let right = t.when_zero();
    t.push(&[0,0,0,0,0,0,0,4]);
    let join = t.jump();
    t.bind(right);
    t.push(&[0,0,0,1,0,0,0,4]);
    t.bind(join);
    t.op(RETURN);
    t.invalid_stack();
}

#[test]
fn correlated_operand_ranges_are_valid_on_their_own_paths() {
    let mut t = Tape::default();
    t.push(b"1234");
    let right = t.when_zero();
    t.push(&[0,0,0,0,0,0,0,4]);
    let join = t.jump();
    t.bind(right);
    t.push(&[0,0,0,3,0,0,0,1]);
    t.bind(join);
    t.op(RETURN);
    t.valid();
    assert_eq!(execute(&t.0, 0), Returned(b"4".to_vec()));
    assert_eq!(execute(&t.0, 1), Returned(b"1234".to_vec()));
}

#[test]
fn shared_callee_preserves_each_callers_own_return_address() {
    for short in [false, true] {
        let mut t = Tape::default();
        let alt = t.when_zero();
        t.push(b"x");
        t.push(&[1]);
        let first = t.address();
        let call_a = t.jump();
        t.bind(first);
        t.pair(RETURN, 0, if short { 2 } else { 1 });
        t.bind(alt);
        t.push(b"long");
        t.push(&[1]);
        let second = t.address();
        let call_b = t.jump();
        t.bind(second);
        t.pair(RETURN, 0, 4);
        t.bind(call_a);
        t.bind(call_b);
        t.op(JUMPI);
        if short {
            t.invalid_stack();
        } else {
            t.valid();
            assert_eq!(execute(&t.0, 1), Returned(b"x".to_vec()));
            assert_eq!(execute(&t.0, 0), Returned(b"long".to_vec()));
        }
    }
}

#[test]
fn repeated_diamonds_do_not_require_enumerating_all_paths() {
    let mut t = Tape::default();
    for _ in 0..48 {
        let right = t.when_zero();
        t.push(&[0]);
        let join = t.jump();
        t.bind(right);
        t.push(&[1]);
        t.bind(join);
    }
    t.pair(RETURN, 0, 48);
    t.valid();
    for value in [0, 1] {
        assert_eq!(execute(&t.0, value), Returned(vec![u8::from(value == 0); 48]));
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 40, failure_persistence: None, ..Default::default() })]

    #[test]
    fn branch_join_checks_both_concrete_heights(
        a in 0usize..97, b in 0usize..97, offset in 0u32..49, size in 0u32..49,
    ) {
        let mut t = diamond(&vec![11;a], &vec![22;b]);
        t.pair(RETURN, offset, size);
        if (offset + size) as usize <= a.min(b) {
            t.valid();
            prop_assert_eq!(execute(&t.0, 0), Returned(vec![22;size as usize]));
            prop_assert_eq!(execute(&t.0, 1), Returned(vec![11;size as usize]));
        } else {
            t.invalid_stack();
        }
    }

    #[test]
    fn post_join_fixed_width_operators_obey_v1_operand_widths(
        (op, width) in prop::sample::select(vec![
            (0x0bu8,32usize), (0x19,20), (0x1a,20), (0x1c,20), (ADD,64),
            (0x26,96), (0x27,96), (EQ,64), (0x2d,32), (0x33,64)
        ]), missing in 0usize..=4, extra in 0usize..16,
    ) {
        let mut t = diamond(&vec![0;width+extra], &vec![0;width-missing]);
        t.op(op);
        t.pair(RETURN, 0, 0);
        if missing == 0 { t.valid(); } else { t.invalid_stack(); }
    }

    #[test]
    fn removed_middle_region_changes_later_slice_bounds(
        data in prop::collection::vec(any::<u8>(), 1..96),
        start in 0usize..96, width in 0usize..96, extra in any::<bool>(),
    ) {
        let i = start % data.len();
        let n = width % (data.len() - i + 1);
        let mut expected = data.clone();
        expected.drain(i..i+n);
        let mut t = Tape::default();
        t.push(&data);
        t.pair(POP, i as u32, n as u32);
        t.pair(RETURN, 0, expected.len() as u32 + u32::from(extra));
        if extra {
            t.invalid_stack();
        } else {
            t.valid();
            prop_assert_eq!(execute(&t.0, 0), Returned(expected));
        }
    }

    #[test]
    fn swap_regions_are_disjoint_or_rejected(n in 1usize..33, gap in 0usize..33, overlap in any::<bool>()) {
        let mut t = Tape::default();
        let mut data = vec![1;gap+n];
        data.extend(vec![2;n]);
        t.push(&data);
        t.pair(SWAP, gap as u32 + u32::from(overlap), n as u32);
        t.pair(RETURN, gap as u32, n as u32);
        if overlap {
            t.invalid_stack();
        } else {
            t.valid();
            prop_assert_eq!(execute(&t.0, 0), Returned(vec![2;n]));
        }
    }

    #[test]
    fn finite_backedges_consume_one_condition_per_visit(n in 1usize..17, extra in any::<bool>()) {
        let mut t = Tape::default();
        t.push(b"x");
        t.push(&[0]);
        t.push(&vec![1;n]);
        let header = t.0.len() as u32;
        t.push(&header.to_be_bytes());
        t.op(JUMPI);
        t.pair(RETURN, 0, if extra { 2 } else { 1 });
        if extra {
            t.invalid_stack();
        } else {
            t.valid();
            prop_assert_eq!(execute(&t.0, 0), Returned(b"x".to_vec()));
        }
    }

    #[test]
    fn dynamic_response_length_is_neither_zero_nor_an_exact_static_bound(
        data in prop::collection::vec(any::<u8>(), 0..129), success in any::<bool>(),
    ) {
        let mut t = Tape::default();
        t.response(if success {runtime::ECHO} else {runtime::FAIL}, &data);
        let yes = t.branch();
        t.pair(REVERT, 0, data.len() as u32);
        t.bind(yes);
        t.pair(RETURN, 0, data.len() as u32);
        t.valid();
        prop_assert_eq!(execute(&t.0, 0), if success { Returned(data) } else { Reverted(data) });
    }

    #[test]
    fn emitted_recursive_continuations_loops_and_dynamic_values(
        n in 0u128..7, bump in 1u128..8, data in prop::collection::vec(any::<u8>(), 0..48),
    ) {
        let source = format!("fn sum(uint n)->uint{{
            if(n==0){{return 0;}}uint sub=sum(n-1);return sub+n+{bump};}}
            uint i=0;uint total=sum(callvalue());
            while{{if(i==callvalue()){{break;}}i=i+1;if(i%2==0){{continue;}}total=total+i;}}
            bytes input={};(bool ok,bytes raw)=call({},0,input);
            if(!ok || raw!=input){{revert;}}halt total+len(raw);", literal(&data), literal(&runtime::ECHO));
        let expected = n*(n+1)/2 + n*bump + (1..=n).filter(|i| i%2==1).sum::<u128>() + data.len() as u128;
        let code = mulc::compile(&source).unwrap_or_else(|e| panic!("{source}: {e:#}"));
        bytecode::validate(&code).unwrap();
        prop_assert_eq!(execute(&code, n), Returned(word(expected)));
    }
}
