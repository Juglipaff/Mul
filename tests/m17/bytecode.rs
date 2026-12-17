use super::*;
use codegen::TestAssembler as Asm;
use std::collections::BTreeSet;

fn boundaries(code: &[u8]) {
    let mut starts = BTreeSet::new();
    let mut jumps = Vec::new();
    let mut pc = 0;
    let mut pushed = None;
    while pc < code.len() {
        starts.insert(pc);
        let op = code[pc];
        assert!(op <= 0x33, "invalid V1 opcode {op:#x} at {pc}");
        pc += 1;
        if op == 0 {
            let header = code.get(pc..pc+4).expect("truncated PUSH header");
            let len = u32::from_be_bytes(header.try_into().unwrap()) as usize;
            pc += 4;
            let data = code.get(pc..pc+len).expect("truncated PUSH data");
            pushed = Some(data);
            pc += len;
        } else {
            if op == 1 {
                if let Some(data) = pushed.filter(|data| data.len() >= 4) {
                    let target = u32::from_be_bytes(data[data.len()-4..].try_into().unwrap());
                    jumps.push((pc-1, target as usize));
                }
            }
            pushed = None;
        }
    }
    assert!(!starts.is_empty());
    for (origin, target) in jumps {
        assert!(starts.contains(&target), "jump at {origin} to non-instruction {target}");
    }
}

fn inspect(source: &str) {
    let analysis = typed(source);
    let optimized = codegen::generate_typed(&analysis).unwrap();
    let reference = codegen::before_passes(analysis).unwrap();
    boundaries(&optimized);
    boundaries(&reference);
}

fn rejected(a: Asm, reasons: &str) {
    let err = a.finish().expect_err("invalid V1 program accepted");
    let message = format!("{err:#}").to_lowercase();
    assert!(reasons.split('|').any(|s| message.contains(s)), "{message}");
}

fn tape(bytes: &[u8]) -> Asm {
    let a = Asm::default();
    for &b in bytes { a.op(b); }
    a
}

#[test]
fn compiler_handles_literal_prefixes_loops_calls_and_dynamic_returns() {
    for source in [
        "halt;",
        "revert 0x00000000ff010203;",
        "uint i=0;while{if(i==callvalue()){break;}i=i+1;if(i==2){continue;}}halt i;",
        "fn f(uint n)->uint{if(n==0){return 1;}return n*f(n-1);}halt f(callvalue());",
        "bytes raw=(uint256,bytes).encode(callvalue(),'xyz');halt raw;",
        "uint[] a=[1,2,3];halt a[callvalue()];",
    ] {
        inspect(source);
    }
}

#[test]
fn unresolved_label_is_diagnostic() {
    let a = Asm::default();
    a.jump(a.label());
    rejected(a, "label|jump|target");
}

#[test]
fn unknown_label_is_diagnostic() {
    let a = Asm::default();
    a.jump(93);
    rejected(a, "label|jump|target");
}

#[test]
fn invalid_opcode_after_exit_is_still_rejected() {
    let a = Asm::default();
    a.pair(0,0,2);
    a.op(0xff);
    rejected(a, "opcode|instruction");
}

#[test]
fn oversized_push_claim_is_rejected_without_allocating_payload() {
    rejected(tape(&[0,255,255,255,255]), "push|length|truncat|operand");
}

#[test]
fn unconditional_jump_beyond_program_is_rejected() {
    let a = Asm::default();
    a.push(&[1]);
    a.push(&u32::MAX.to_be_bytes());
    a.op(1);
    a.pair(0,0,2);
    rejected(a, "jump|target|boundary|destination");
}

#[test]
fn known_short_stack_operands_are_rejected() {
    for (op, needed) in [(1,5), (2,8), (3,8), (8,8), (0x1e,64)] {
        let a = Asm::default();
        a.push(&vec![0; needed-1]);
        a.op(op);
        rejected(a, "operand|stack|underflow|width|short|jump|return|revert|dup|add");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn unknown_v1_opcode(op in 0x34u8..=255) {
        rejected(tape(&[op]), "opcode|instruction");
    }

    #[test]
    fn incomplete_header(data in prop::collection::vec(any::<u8>(), 0..4)) {
        let mut raw = vec![0];
        raw.extend(data);
        rejected(tape(&raw), "push|header|operand|truncat");
    }

    #[test]
    fn incomplete_data(data in prop::collection::vec(any::<u8>(), 0..128), missing in 1u32..50) {
        let mut raw = vec![0];
        raw.extend((data.len() as u32 + missing).to_be_bytes());
        raw.extend(data);
        rejected(tape(&raw), "push|length|operand|truncat");
    }

    #[test]
    fn jump_into_push_header_or_payload(data in prop::collection::vec(any::<u8>(), 1..128),
        offset in 0usize..256) {
        let a = Asm::default();
        a.push(&data);
        a.push(&[1]);
        let target = (1 + offset % (data.len()+4)) as u32;
        a.push(&target.to_be_bytes());
        a.op(1);
        a.pair(0,0,2);
        rejected(a, "jump|target|boundary|destination");
    }

    #[test]
    fn arbitrary_data_is_opaque_and_relocated_forward_labels_are_valid(
        data in prop::collection::vec(any::<u8>(), 0..128), registers in 0u32..10
    ) {
        let a = Asm::default();
        a.reserve_prefix(registers*32);
        let end = a.label();
        a.jump(end);
        a.push(&data);
        a.mark(end);
        a.pair(0,0,2);
        let bytes = a.finish().unwrap();
        boundaries(&bytes);
        prop_assert_eq!(runtime::observe(&bytes,0).0,runtime::model(&example("",0,false,vec![])));
    }

    #[test]
    fn payload_bytes_never_confuse_control_flow_decoding(
        data in prop::collection::vec(any::<u8>(), 0..100), n in 1u8..8
    ) {
        inspect(&format!("bytes b={};uint i=0;while{{if(i=={n}){{break;}}
            i=i+1;if(i==callvalue()){{revert b;}}}}halt b;", literal(&data)));
    }
}
