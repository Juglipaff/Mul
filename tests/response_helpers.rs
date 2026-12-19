#[path = "common/runtime.rs"]
mod runtime;

use proptest::prelude::*;
use runtime::{Outcome, Outcome::{Returned, Reverted}, execute_measured};

fn literal(data: &[u8]) -> String {
    format!("0x{}", revm::primitives::hex::encode(data))
}

fn word(n: u128) -> Vec<u8> {
    [vec![0; 16], n.to_be_bytes().to_vec()].concat()
}

fn framed(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(), data.to_vec()].concat()
}

fn measure(source: &str, value: u128, expected: &Outcome) -> (usize, u64) {
    let code = mulc::compile(source).unwrap_or_else(|err| panic!("{source}: {err:#}"));
    let (result, gas) = execute_measured(&code, value, 20_000_000);
    assert_eq!(&result, expected, "{source}");
    (code.len(), gas)
}

fn comparable(source: &str, direct: &str, value: u128, expected: Outcome) {
    let actual = measure(source, value, &expected);
    let control = measure(direct, value, &expected);
    assert!(actual.0 <= control.0 + 64 && actual.1 <= control.1 + 4000,
        "bytes and gas {actual:?} vs {control:?} for {source}");
}

fn metadata(width: usize, success: bool) {
    let target = if success {runtime::ECHO} else {runtime::FAIL};
    let prefix = format!("bytes input=slice({},0,callvalue());
        (bool ok,bytes r)=call({},0,input);",literal(&[42; 1024]), literal(&target));
    let second = format!("(bool next,bytes ignored)=call({},0,'other');",literal(&runtime::COUNTER));
    comparable(
        &format!("fn size(bytes b)->uint{{return len(b);}}{prefix}bytes a=r;{second}
            bytes b=a;bytes c=r;halt size(a)+len(b)+len(c)+uint(ok)+uint(ignored);"),
        &format!("{prefix}{second}halt len(r)+len(r)+len(r)+uint(ok)+uint(ignored);"),
        width as u128, Returned(word(3*width as u128+u128::from(success)+1)));
}

#[test]
fn metadata_aliases_across_calls() {
    for width in [0, 31, 32, 33, 1024] {
        for success in [false, true] {
            metadata(width, success);
        }
    }
}

#[test]
fn delayed_word_and_length_keep_scalar_cost() {
    let prefix = format!("(bool ok,bytes r)=call({},0,bytes(callvalue()));", literal(&runtime::ECHO));
    comparable(&format!("{prefix}uint n=len(r);uint bias=callvalue()+2;uint x=uint(r);halt x+n+bias;"),
        &format!("{prefix}uint x=uint(r);uint bias=callvalue()+2;halt x+32+bias;"),
        19, Returned(word(72)));
}

#[test]
fn early_failure_wins_over_invalid_word() {
    let src = format!("(bool ok,bytes r)=call({},0,'bad');bytes a=r;bytes b=a;
        if(callvalue()==0){{revert 'first';}}halt uint(b);",literal(&runtime::FAIL));
    measure(&src, 0, &Reverted(framed(b"first")));
    measure(&src, 1, &Reverted(vec![]));
}

#[test]
fn repeated_lengths_before_word_are_constant_only_on_valid_path() {
    let prefix = format!("(bool ok,bytes r)=call({},0,bytes(callvalue()));",literal(&runtime::ECHO));
    comparable(&format!("{prefix}bytes a=r;halt len(a)+len(r)+uint(a)+len(r);"),
        &format!("{prefix}halt 32+32+uint(r)+32;"),7,Returned(word(103)));
    let invalid = format!("(bool ok,bytes r)=call({},0,'bad');
        if(len(r)!=32){{revert r;}}halt len(r)+uint(r);",literal(&runtime::FAIL));
    measure(&invalid,0,&Reverted(framed(b"bad")));
}

#[test]
fn canonical_boolean_also_supplies_the_word() {
    let prefix = format!("(bool ok,bytes r)=call({},0,bytes(callvalue()));",literal(&runtime::FAIL));
    for n in [0,1,2,255] {
        let expected = if n < 2 {Returned(word(64+2*n))} else {Reverted(vec![])};
        comparable(&format!("{prefix}bytes a=r;halt len(a)+uint((bool).decode(r))+uint(a)+len(r);"),
            &format!("{prefix}halt 32+uint((bool).decode(r))+uint((bool).decode(r))+32;"),
            n,expected);
    }
}

#[test]
fn raw_word_does_not_imply_canonical_boolean() {
    let source = format!("(bool ok,bytes r)=call({},0,bytes(callvalue()));
        uint x=uint(r);if(x==2){{halt len(r)+x;}}halt uint((bool).decode(r));",literal(&runtime::ECHO));
    measure(&source,2,&Returned(word(34)));
    measure(&source,3,&Reverted(vec![]));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn mixed_status_and_length(width in 0usize..=1024, success in any::<bool>()) {
        metadata(width, success);
    }

    #[test]
    fn forwarding_preserves_saved_reply(width in 0usize..=128, success in any::<bool>()) {
        let target = if success {runtime::ECHO} else {runtime::FAIL};
        let src = format!("(bool ok,bytes r)=call({},0,slice({},0,callvalue()));
            bytes a=r;bytes b=a;a='new';
            (bool next,bytes out)=call({},0,b);if(!ok){{revert out;}}halt out;",
            literal(&target),literal(&[51; 128]),literal(&runtime::ECHO));
        let data = framed(&vec![51; width]);
        measure(&src, width as u128, &if success {Returned(data)} else {Reverted(data)});
    }
}
