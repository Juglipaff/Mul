use super::*;
use ethabi::{Token, encode};
use revm::primitives::U256;
use sha3::{Digest, Keccak256};

fn expressions() -> impl Strategy<Value = (String, U256)> {
    let leaves = prop_oneof![
        Just(("callvalue()".to_string(), U256::from(13))),
        Just(("0".to_string(), U256::ZERO)),
        Just((U256::MAX.to_string(), U256::MAX)),
        any::<u32>().prop_map(|n| (n.to_string(), U256::from(n))),
    ];
    leaves.prop_recursive(4, 24, 2, |inner| {
        (inner.clone(), inner, 0..6u8).prop_map(|((a, x), (b, y), op)| {
            let (symbol, value) = match op {
                0 => ("+", x.wrapping_add(y)),
                1 => ("-", x.wrapping_sub(y)),
                2 => ("*", x.wrapping_mul(y)),
                3 => ("^", x ^ y),
                4 => ("|", x | y),
                _ => ("&", x & y),
            };
            (format!("({a} {symbol} {b})"), value)
        })
    })
}

#[test]
fn full_width_expression_trees() {
    campaign("arithmetic", expressions().prop_map(|(expr, expected)| {
        example(format!("halt {expr};"), 13, false, expected.to_be_bytes::<32>().to_vec())
    }));
}

#[test]
fn generated_branch_and_loop_histories() {
    campaign("loops", (0u64..10, 1u64..10, 0u64..5, 0u64..12).prop_map(|(n, k, skip, stop)| {
        let src = format!("uint acc=0;uint i=0;while{{
            if(i==callvalue()){{break;}}i=i+1;
            if(i=={stop}){{break;}}if(i%5=={skip}){{continue;}}
            if(i%2==0){{acc=acc+i*{k};}}else{{acc=acc+i;}}
        }}halt acc;");
        let sum: u64 = (1..=n).take_while(|i| *i != stop).filter(|i| i % 5 != skip)
            .map(|i| if i % 2 == 0 { i*k } else { i }).sum();
        example(src, n, false, word(sum.into()))
    }));
}

#[test]
fn dynamic_array_snapshots_and_updates() {
    campaign("updates", prop::collection::vec((0u8..4, any::<u8>()), 1..10)
        .prop_map(|edits| {
            let mut source = String::from("uint[] a=[callvalue(),2,3];uint[] old=a;");
            let mut model = vec![5u128, 2, 3];
            for (op, n) in edits {
                let index = n as usize % model.len();
                match op {
                    0 => {
                        source.push_str(&format!("push(a,{n});"));
                        model.push(n.into());
                    }
                    1 if model.len() > 1 => {
                        source.push_str("pop(a);");
                        model.pop();
                    }
                    2 => {
                        source.push_str(&format!("a[{index}]=a[{index}]+callvalue();"));
                        model[index] += 5;
                    }
                    _ => {
                        source.push_str(&format!("a[{index}]={n};"));
                        model[index] = n.into();
                    }
                }
            }
            source.push_str("halt concat(old,a);");
            let mut payload = ((model.len() + 3) as u32).to_le_bytes().to_vec();
            payload.extend([5,2,3].into_iter().chain(model).flat_map(word));
            example(source, 5, false, payload)
        }));
}

#[test]
fn bounds_after_mutation() {
    campaign("bounds", (0u64..6, any::<bool>()).prop_map(|(i, grow)| {
        let change = if grow { "push(a,40);" } else { "pop(a);" };
        let source = format!("uint[] a=[10,20,30];uint i=callvalue();
            if(i>=len(a)){{revert 'first';}}uint x=a[i];{change}halt x+a[i];");
        match i {
            3.. => example(source, i, true, framed(b"first")),
            2 if !grow => example(source, i, true, vec![]),
            _ => example(source, i, false, word(20 * u128::from(i+1))),
        }
    }));
}

#[test]
fn guarded_division_and_short_circuit() {
    campaign("guards", (0u64..4, any::<bool>()).prop_map(|(n, skip)| {
        let source = format!("bool ok={skip} || 12/callvalue()>5;halt ok;");
        if !skip && n == 0 {
            example(source, n, true, vec![])
        } else {
            example(source, n, false, vec![u8::from(skip || 12/n > 5)])
        }
    }));
}

#[test]
fn recursion_and_imported_overloads() {
    campaign("imports", (0u64..9, 1u64..25, any::<bool>()).prop_map(|(n, bias, reverse)| {
        let numeric = format!("export fn plus(uint x)->uint{{return x+{bias};}}");
        let boolean = "export fn plus(bool x)->uint{return uint(x);}";
        let lib = if reverse { format!("{boolean}{numeric}") } else { format!("{numeric}{boolean}") };
        let mut case = example("import m from 'lib/sum.mul';halt m.sum(callvalue());",
            n, false, word((n*(n+1)/2+n*bias).into()));
        case["imports"] = json!({
            "lib/sum.mul":"import a from '../a.mul';export fn sum(uint n)->uint{
                if(n==0){return 0;}return a.plus(n)+sum(n-1);}",
            "a.mul":lib
        });
        case
    }));
}

#[test]
fn runtime_abi_with_dynamic_fields() {
    campaign("abi", (any::<u32>(), prop::collection::vec(any::<u8>(), 0..67))
        .prop_map(|(n, memo)| {
            let source = format!("bytes memo={};halt (uint256,bytes,bytes).encode(
                callvalue(),memo,concat(memo,bytes(callvalue())));", literal(&memo));
            let mut second = memo.clone();
            second.extend(word(n.into()));
            let expected = encode(&[Token::Uint(n.into()), Token::Bytes(memo), Token::Bytes(second)]);
            example(source, n.into(), false, framed(&expected))
        }));
}

#[test]
fn strict_abi_decoding_and_reencoding() {
    campaign("canonical", (prop::collection::vec(any::<u8>(), 0..66), 0u8..5)
        .prop_map(|(payload, kind)| {
            let mut encoded = encode(&[Token::Bytes(payload.clone())]);
            match kind {
                1 => encoded.push(0),
                2 => { encoded.pop(); }
                3 => encoded[31] = 33,
                4 => encoded[32] = 1,
                _ => (),
            }
            let src = format!("bytes raw={};bytes data=(bytes).decode(raw);
                halt (bytes).encode(data);", literal(&encoded));
            example(src, 0, kind != 0, if kind == 0 { framed(&encoded) } else { vec![] })
        }));
}

#[test]
fn dynamic_record_copy_and_hash() {
    campaign("records", (prop::collection::vec(any::<u8>(), 0..40), any::<u16>())
        .prop_map(|(data, n)| {
            let source = format!("struct R {{uint id;bytes data;}}
                R old=R(callvalue(),{});R copy=old;copy.data=concat(copy.data,bytes(copy.id));
                halt keccak(concat(old.data,copy.data));", literal(&data));
            let digest = Keccak256::digest([data.clone(), data, word(n.into())].concat());
            example(source, n.into(), false, framed(&digest))
        }));
}

#[test]
fn byte_slice_boundaries() {
    campaign("slices", (prop::collection::vec(any::<u8>(), 0..41), 0u64..42, 0usize..20)
        .prop_map(|(data, start, size)| {
            let source = format!("bytes b={};halt slice(b,callvalue(),{size});", literal(&data));
            let range = start as usize..start as usize + size;
            match data.get(range) {
                Some(part) => example(source, start, false, framed(part)),
                None => example(source, start, true, vec![]),
            }
        }));
}

#[test]
fn fixed_exit_and_trap_corpus() {
    for case in [
        example("", 0, false, vec![]),
        example("revert;", 0, true, vec![]),
        example("revert 'lost';", 9, true, framed(b"lost")),
        example("uint dead=11/callvalue();halt 8;", 0, true, vec![]),
        example("uint[] a=uint[]();halt true || a[0]==1;", 0, false, vec![1]),
        example("halt (callvalue()-1)>>255;", 0, false, word(1)),
        example("halt sint(callvalue())-sint(1);", 0, false, vec![255;32]),
        example("uint[0][] rows=(uint256[0][]).decode(concat(bytes(uint(32)),bytes(callvalue())));
            halt len(rows);", 3, false, word(3)),
    ] {
        check(&case);
    }
}
