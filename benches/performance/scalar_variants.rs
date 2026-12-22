use super::*;

const RETURN: u8 = 2;
const REVERT: u8 = 3;
const DUP: u8 = 8;
const SWAP: u8 = 9;
const VALUE: u8 = 22;
const HASH: u8 = 29;
const ADD: u8 = 30;
const SUB: u8 = 31;
const MUL: u8 = 32;
const DIV: u8 = 33;
const MOD: u8 = 35;
const EQ: u8 = 40;
const GT: u8 = 41;
const AND: u8 = 46;
const SHL: u8 = 49;
const SHR: u8 = 50;

fn signed_word(n: i128) -> Vec<u8> {
    [vec![if n < 0 { 255 } else { 0 }; 16], n.to_be_bytes().to_vec()].concat()
}

fn guarded(mut t: Tape, failures: &[usize]) -> Vec<u8> {
    for patch in failures {
        t.mark(*patch);
    }
    t.range(REVERT, 0, 0);
    t.0
}

fn outcome(case: Variant, fails: bool) -> Variant {
    if fails { case.reverting() } else { case }
}

pub(super) fn addition(shape: &str, steps: usize, value: u128, bias: usize) -> Variant {
    let mut source = String::new();
    if shape == "helper" {
        source.push_str("fn plus(uint old,uint by)->uint{return old+by;}");
    }
    source.push_str(&format!("uint x=callvalue()-{bias};uint delta=callvalue()+3;"));
    let mut expected = value as i128 - bias as i128;
    let mut delta = value as i128 + 3;
    let mut changed = 0;
    for i in 0..steps {
        if shape == "reassigned" && i == steps/2 {
            source.push_str("delta=delta+5;");
            delta += 5;
            changed = steps-i;
        }
        match shape {
            "commuted" => source.push_str("x=delta+x;"),
            "temporary" => source.push_str(&format!("uint part{i}=3+callvalue();x=x+part{i};")),
            "helper" => source.push_str("x=plus(x,delta);"),
            "mixed" if i%2 == 1 => source.push_str("x=(x+1)+(2+callvalue());"),
            "mixed" | "reassigned" => source.push_str("x=x+delta;"),
            _ => unreachable!(),
        }
        expected += delta;
    }
    source.push_str("halt x;");
    let factor = steps+1;
    let addend = 3*steps+5*changed;
    let control = format!("halt callvalue()*{factor}+{addend}-{bias};");
    let mut t = Tape::default();
    t.op(VALUE);
    t.number(factor as u128);
    t.op(MUL);
    t.number(addend as u128);
    t.op(ADD);
    t.number(bias as u128);
    t.op(SUB);
    Variant::new("addition", format!("{shape}/{steps}/{value}/{bias}"), source, control, value,
        signed_word(expected)).hand(t.finish(0,32))
}

pub(super) fn checked_additions(steps: usize, value: u128) -> Variant {
    let body = "x=x+96/d;".repeat(steps);
    let source = format!("uint x=5;uint d=callvalue()%4;{body}d=(d+1)%4;{body}halt x;");
    let control = format!("uint k=callvalue()%4;if(k==0||k==3){{revert;}}
        halt 5+{steps}*(96/k+96/(k+1));");
    let d = value%4;
    let invalid = d == 0 || d == 3;
    let expected = if invalid { vec![] } else { word(5+steps as u128*(96/d+96/(d+1))) };
    let mut t = Tape::default();
    t.op(VALUE);
    t.number(4);
    t.op(MOD);
    let failures = [0,3].map(|n| {
        t.range(DUP,0,32);
        t.number(n);
        t.op(EQ);
        t.branch()
    });
    for offset in 0..=1 {
        t.number(96);
        t.range(DUP,0,32);
        if offset != 0 {
            t.number(1);
            t.op(ADD);
        }
        t.op(DIV);
    }
    t.op(ADD);
    t.number(steps as u128);
    t.op(MUL);
    t.number(5);
    t.op(ADD);
    t.range(RETURN,32,32);
    outcome(Variant::new("addition", format!("checked/{steps}/{value}"), source, control, value,
        expected).hand(guarded(t,&failures)), invalid)
}

pub(super) fn reduction(shape: &str, count: u128, seed: u16, accumulators: usize) -> Variant {
    let ascending = matches!(shape, "ascending" | "helper");
    let update_sum = if shape == "helper" { "a=step(a,i);" } else { "a=a+i;" };
    let mut changes = vec![update_sum];
    if accumulators >= 2 {
        changes.push(match shape {
            "temporary" => "uint square=i*i;b=b+square;",
            "helper" => "b=b+square(i);",
            _ => "b=b+i*i;",
        });
    }
    if accumulators == 3 {
        changes.push("c=c+1;");
    }
    if matches!(shape, "reverse" | "helper") {
        changes.reverse();
    }
    let update = changes.concat();
    let mut source = String::new();
    if shape == "helper" {
        source.push_str("fn step(uint x,uint k)->uint{return x+k;}fn square(uint x)->uint{return x*x;}");
    }
    let init = format!("uint n=callvalue()&255;uint a=0-{seed};uint b=7;uint c=2;");
    let exit = "halt a*37+b*3+c;";
    source.push_str(&init);
    if ascending {
        source.push_str(&format!("uint i=0;while{{if(i==n){{break;}}i=i+1;{update}}}"));
    } else {
        source.push_str(&format!("uint i=n;while{{if(i<=0){{break;}}{update}i=i-1;}}"));
    }
    source.push_str(exit);
    let extra = if accumulators >= 2 { "b=b+j*j;" } else { "" };
    let plus = if accumulators == 3 { "c=c+1;" } else { "" };
    let control = format!("{init}uint j=n;while{{if(j==0){{break;}}a=a+j;{extra}{plus}j=j-1;}}{exit}");
    let n = (count&255) as i128;
    let (mut a,mut b,mut c) = (-i128::from(seed),7,2);
    for i in 1..=n {
        a += i;
        if accumulators >= 2 { b += i*i; }
        if accumulators == 3 { c += 1; }
    }
    let mut t = Tape::default();
    t.op(VALUE);
    t.number(255);
    t.op(AND);
    t.range(DUP,0,32);
    t.range(DUP,0,32);
    t.number(1);
    t.op(ADD);
    t.op(MUL);
    t.range(DUP,32,32);
    t.number(2);
    t.op(DIV);
    t.number(seed.into());
    t.op(SUB);
    t.number(37);
    t.op(MUL);
    if accumulators >= 2 {
        t.range(DUP,0,32);
        t.number(2);
        t.op(MUL);
        t.number(1);
        t.op(ADD);
        t.range(DUP,32,32);
        t.op(MUL);
        t.number(6);
        t.op(DIV);
        t.number(3);
        t.op(MUL);
        t.op(ADD);
    }
    if accumulators == 3 {
        t.range(DUP,0,32);
        t.op(ADD);
    }
    t.number(23);
    t.op(ADD);
    Variant::new("reduction", format!("{shape}/{accumulators}/{count}/{seed}"), source, control, count,
        signed_word(37*a+3*b+c)).hand(t.finish(64,32))
}

pub(super) fn recursion(shape: &str, n: u128, seed: u16) -> Variant {
    let source = match shape {
        "inverted" => format!("fn total(uint n)->uint{{if(n>0){{return total(n-1)+n;}}return {seed};}}
            halt total(callvalue());"),
        "accumulator" => format!("fn total(uint x,uint n)->uint{{if(n==0){{return x;}}
            return total(x+n,n-1);}}halt total({seed},callvalue());"),
        "helper" => format!("fn addStep(uint a,uint b)->uint{{return a+b;}}
            fn total(uint n)->uint{{if(n==0){{return {seed};}}return addStep(n,total(n-1));}}
            halt total(callvalue());"),
        "mutual" => format!("fn odd(uint n)->uint{{if(n==0){{return {seed};}}return even(n-1)+n;}}
            fn even(uint n)->uint{{if(n==0){{return {seed};}}return n+odd(n-1);}}
            halt even(callvalue());"),
        "unwind" => format!("fn total(uint n,uint initial)->uint{{if(n==0){{return initial;}}
            return total(n-1,initial)*3+n;}}halt total(callvalue(),{seed});"),
        _ => unreachable!(),
    };
    let factor = if shape == "unwind" { 3 } else { 1 };
    let control = format!("uint x={seed};uint i=0;while{{if(i==callvalue()){{break;}}
        i=i+1;x=x*{factor}+i;}}halt x;");
    let expected = (1..=n).fold(seed as u128, |x,i| x*factor+i);
    let mut t = Tape::default();
    t.number(0);
    t.number(seed.into());
    let repeat = t.0.len() as u32;
    t.range(DUP,0,32);
    t.op(VALUE);
    t.op(EQ);
    let end = t.branch();
    if factor != 1 {
        t.number(factor);
        t.op(MUL);
    }
    t.range(SWAP,0,32);
    t.number(1);
    t.op(ADD);
    t.range(SWAP,0,32);
    t.range(DUP,0,32);
    t.op(ADD);
    t.jump(repeat);
    t.mark(end);
    Variant::new("recursion", format!("{shape}/{n}/{seed}"), source, control, n,
        word(expected)).hand(t.finish(32,32))
}

pub(super) fn input_bits(shape: &str, width: u8, offset: u8, input: u64) -> Variant {
    let value = u128::from(input);
    let mixed = matches!(shape, "mixed_words" | "high_word");
    let high = shape == "high_word";
    let mask = (1u128<<width)-1;
    let mut source = match shape {
        "helper" => format!("fn extract(uint v,uint pos)->uint{{return (v>>pos)&{mask};}}"),
        "mixed_words" => "uint y=callvalue()*257+19;".to_owned(),
        "high_word" => "uint y=(callvalue()*257+19)<<128;".to_owned(),
        _ => String::new(),
    };
    let mut expected = 0;
    let mut terms = Vec::new();
    let mut definitions = Vec::new();
    let mut t = Tape::default();
    t.op(VALUE);
    if mixed {
        t.op(VALUE);
        t.number(257);
        t.op(MUL);
        t.number(19);
        t.op(ADD);
    }
    for i in 0..4u8 {
        let second = mixed && i%2 != 0;
        let raw = if second { value*257+19 } else { value };
        let start = offset+i*width;
        let scale = 1u128<<(16*i);
        expected += ((raw>>start)&mask)*scale;
        let operand = if second { "y" } else { "callvalue()" };
        let shift = if second && high { start+128 } else { start };
        let field = match shape {
            "helper" => format!("extract({operand},{shift})"),
            "mask_first" => format!("({operand}&({mask}<<{shift}))>>{shift}"),
            "commute" => format!("{mask}&({operand}>>{shift})"),
            "reverse" | "mixed_words" | "high_word" => format!("({operand}>>{shift})&{mask}"),
            _ => unreachable!(),
        };
        definitions.push(format!("uint part{i}={field};"));
        let control = if second { "(callvalue()*257+19)" } else { "callvalue()" };
        terms.push(format!("(({control}>>{start})&{mask})*{scale}"));
        t.range(DUP,if second {32} else {0},32);
        if start != 0 {
            t.number(start.into());
            t.op(SHR);
        }
        t.number(mask);
        t.op(AND);
        if i != 0 {
            t.number((16*i).into());
            t.op(SHL);
            t.op(ADD);
        }
    }
    if matches!(shape, "reverse" | "high_word") {
        definitions.reverse();
    }
    source.push_str(&definitions.concat());
    source.push_str("halt part0+(part1<<16)+(part2<<32)+(part3<<48);");
    let control = format!("halt {};", terms.join("+"));
    Variant::new("input_bits", format!("{shape}/{width}/{offset}/{input}"), source, control, value,
        word(expected)).hand(t.finish(if mixed {64} else {32},32))
}

fn low_byte(t: &mut Tape) {
    t.op(VALUE);
    t.number(255);
    t.op(AND);
}

pub(super) fn digest(shape: &str, start: usize, width: usize, split: usize, salt: u8) -> Variant {
    let data: Vec<u8> = (0..192).map(|i| (i as u8).wrapping_mul(73)^salt).collect();
    let prefix = format!("bytes data=0x{};uint n=callvalue()&255;uint k=(callvalue()>>8)&255;",
        hex::encode(&data));
    let joined = matches!(shape,"split"|"three_parts");
    let empty = shape == "inner_bounds";
    let direct = format!("slice(data,{start},n)");
    let body = match shape {
        "nested" => format!("bytes part=slice(slice(data,0,n+{start}),{start},n);"),
        "split" => format!("bytes head=slice(data,{start},k);
            bytes part=concat(head,slice(data,{start}+k,n-k));"),
        "three_parts" => format!("uint j=k/2;bytes alias=data;
            bytes part=concat(slice(alias,{start},j),concat(slice(alias,{start}+j,k-j),
            slice(data,{start}+k,n-k)));"),
        "inner_bounds" => format!("bytes inner={direct};bytes part=slice(inner,0,0);"),
        "reuse" => format!("bytes prior=data;bytes part=slice(prior,{start},n);"),
        "framed" => format!("bytes tmp=slice(data,{start},len(data)-{start});
            bytes part=slice(tmp,0,n);"),
        _ => unreachable!(),
    };
    let exit = match shape {
        "reuse" => "bytes h=keccak(part);halt concat(h,bytes(len(part)));",
        "framed" => "halt keccak(part);",
        _ => "halt uint(keccak(part));",
    };
    let source = format!("{prefix}{body}{exit}");
    let control = if empty {
        format!("{prefix}if(n>len(data)-{start}){{revert;}}halt uint(keccak(0x));")
    } else {
        let guard = if joined { "if(k>n){revert;}" } else { "" };
        format!("{prefix}{guard}bytes part={direct};{exit}")
    };
    let value = (width | (split<<8)) as u128;
    let invalid = width > data.len()-start || (joined && split > width);
    let expected = if invalid {
        vec![]
    } else {
        let take = if empty { 0 } else { width };
        let selected = &data[start..start+take];
        let hash = Keccak256::digest(selected).to_vec();
        match shape {
            "reuse" => frame(&[hash,word(width as u128)].concat()),
            "framed" => frame(&hash),
            _ => hash,
        }
    };
    let mut t = Tape::default();
    low_byte(&mut t);
    t.range(DUP,0,32);
    t.number((data.len()-start) as u128);
    t.op(GT);
    let mut failures = vec![t.branch()];
    if joined {
        t.op(VALUE);
        t.number(8);
        t.op(SHR);
        t.number(255);
        t.op(AND);
        t.range(DUP,0,32);
        t.op(GT);
        failures.push(t.branch());
    }
    t.push(&data);
    let base = data.len() as u32+32;
    let size = match shape {
        "reuse" => { t.push(&64u32.to_le_bytes()); 68 }
        "framed" => { t.push(&32u32.to_le_bytes()); 36 }
        _ => 32,
    };
    t.push(&(32+start as u32).to_be_bytes());
    if empty { t.push(&[0;4]); } else { t.range(DUP,28,4); }
    t.op(HASH);
    if shape == "reuse" { t.range(DUP,0,32); }
    t.range(RETURN,base,size);
    let variant = Variant::new("digest",format!("{shape}/{start}/{width}/{split}/{salt}"),
        source,control,value,expected).hand(guarded(t,&failures));
    outcome(variant, invalid)
}

pub(super) fn scalar_bytes(shape: &str, start: usize, width: usize, payload: u32) -> Variant {
    let value = (u128::from(payload)<<8) | width as u128;
    let checked = matches!(shape, "checked" | "checked_runtime");
    let runtime = matches!(shape, "runtime" | "checked_runtime" | "segments");
    let flag = shape == "flag";
    let fixed = match shape {
        "long" => vec![0x5e; 49],
        "segments" => vec![0xfa; 7],
        "runtime" | "checked_runtime" => vec![],
        "short" | "flag" | "checked" => vec![0xff; 5],
        _ => unreachable!(),
    };
    let scalar = if flag { "bytes(bool(callvalue()&1))" } else { "bytes(callvalue())" };
    let literal = format!("0x{}",hex::encode(&fixed));
    let tail = if runtime { "bytes(callvalue()+7)" } else { &literal };
    let join = if shape == "segments" {
        format!("concat({scalar},concat({tail},{literal}))")
    } else {
        format!("concat({scalar},{tail})")
    };
    let merge = if shape == "segments" {
        format!("bytes pair=concat(a,b);bytes all=concat(pair,{literal});")
    } else {
        "bytes all=concat(a,b);".to_string()
    };
    let exit = if checked { "halt uint(part);" } else { "halt part;" };
    let source = format!("bytes part=slice({join},{start},callvalue()&255);{exit}");
    let control = format!("bytes a={scalar};bytes b={tail};{merge}uint n=callvalue()&255;
        if(n>len(all)-{start}){{revert;}}bytes part=slice(all,{start},n);{exit}");
    let mut bytes = if flag { vec![(value&1) as u8] } else { word(value) };
    if runtime { bytes.extend(word(value+7)); }
    bytes.extend(&fixed);
    let invalid = start+width > bytes.len() || (checked && width != 32);
    let expected = if invalid {
        vec![]
    } else if checked {
        bytes[start..start+width].to_vec()
    } else {
        frame(&bytes[start..start+width])
    };
    let mut t = Tape::default();
    low_byte(&mut t);
    t.range(DUP,0,32);
    t.number((bytes.len()-start) as u128);
    t.op(GT);
    let overflow = t.branch();
    if checked {
        t.range(DUP,0,32);
        t.number(32);
        t.op(EQ);
        let fits = t.branch();
        t.range(REVERT,0,0);
        t.mark(fits);
    }
    t.op(VALUE);
    if flag {
        t.number(1);
        t.op(AND);
    }
    if runtime {
        t.op(VALUE);
        t.number(7);
        t.op(ADD);
    }
    if !fixed.is_empty() { t.push(&fixed); }
    let base = if flag { 63 } else { 32 };
    let first = base+start as u32;
    if checked {
        t.range(RETURN,first,32);
    } else {
        let output = base+bytes.len() as u32;
        t.range(DUP,31,1);
        t.push(&[0;3]);
        t.push(&first.to_be_bytes());
        t.range(DUP,28,4);
        t.op(DUP);
        t.range(DUP,0,32);
        t.number(4);
        t.op(ADD);
        t.range(SWAP,0,32);
        t.push(&output.to_be_bytes());
        t.range(DUP,28,4);
        t.op(RETURN);
    }
    let variant = Variant::new("scalar_bytes",format!("{shape}/{start}/{width}/{payload}"),
        source,control,value,expected).hand(guarded(t,&[overflow]));
    outcome(variant,invalid)
}

pub(super) fn cases() -> Vec<Variant> {
    let mut out = Vec::new();
    for steps in [3,11,24] {
        for shape in ["commuted","temporary","reassigned"] {
            out.push(addition(shape,steps,27,9));
        }
        for shape in ["helper","mixed"] {
            out.push(addition(shape,steps,1,53).held_out());
        }
    }
    for n in 0..4 {
        out.push(checked_additions(7,n));
    }
    for n in [0,1,17,64] {
        for shape in ["ascending","temporary","reverse"] {
            out.push(reduction(shape,n,11,2));
        }
        for count in [1,3] {
            out.push(reduction("helper",n,29,count).held_out());
        }
    }
    for n in [0,1,7,19] {
        for shape in ["inverted","accumulator","helper"] {
            out.push(recursion(shape,n,17));
        }
        for shape in ["mutual","unwind"] {
            out.push(recursion(shape,n,7).held_out());
        }
    }
    for (width,start) in [(3,1),(8,0),(12,3),(16,0)] {
        for shape in ["reverse","commute","mixed_words","mask_first"] {
            out.push(input_bits(shape,width,start,0xdead_cafe_0123_4567));
        }
        for shape in ["high_word","helper"] {
            out.push(input_bits(shape,width,start,0xfedc_ba98_7654_3210).held_out());
        }
    }
    for (width,split) in [(0,0),(31,1),(32,32),(33,34),(135,7),(136,68),(137,136),(185,86),(186,1)] {
        for shape in ["nested","split","reuse","inner_bounds"] {
            out.push(digest(shape,7,width,split,31));
        }
        for shape in ["framed","three_parts"] {
            out.push(digest(shape,7,width,split,0x99).held_out());
        }
    }
    for (start,width) in [(0,0),(0,32),(3,31),(5,32),(7,33),(17,47),(17,48)] {
        for shape in ["short","runtime","long","checked"] {
            out.push(scalar_bytes(shape,start,width,0x13ac));
        }
        for shape in ["segments","checked_runtime"] {
            out.push(scalar_bytes(shape,start,width,0x211a).held_out());
        }
    }
    for (start,width) in [(0,1),(0,6),(1,5),(2,5)] {
        out.push(scalar_bytes("flag",start,width,7));
    }
    out
}
