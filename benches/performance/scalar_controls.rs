use super::*;

pub(super) fn bindings(rounds: usize, width: usize, input: u128) -> (String, String, u128) {
    let mut flat = String::from("uint total=0;");
    let mut scoped = flat.clone();
    let mut expected = 0;
    for group in 0..rounds {
        let mut body = String::new();
        for col in 0..width {
            let i = group*width + col;
            body.push_str(&format!("uint x{i}=callvalue()+{i};"));
            expected += (input + i as u128).pow(2);
        }
        for col in (0..width).rev() {
            let i = group*width + col;
            body.push_str(&format!("total=total+x{i}*x{i};"));
        }
        flat.push_str(&body);
        scoped.push_str(&format!("{{{body}}}"));
    }
    (format!("{flat}halt total;"), format!("{scoped}halt total;"), expected)
}

pub(super) fn joined(count: usize) -> (String, String) {
    let body = format!("uint total=0;{}halt total;", "total=total+300/d;".repeat(count));
    let start = "uint d=callvalue();";
    let guard = "if(d==0){revert 11;}";
    (format!("{start}if(d%2==0){{{guard}}}else{{if(d==0){{revert 12;}}}}{body}"),
     format!("{start}{guard}{body}"))
}

pub(super) fn frames() -> Vec<Comparison> {
    let pool = records::pool();
    let schema = "struct Entry {uint id;bytes body;}";
    let source = format!("{schema}bytes pool=0x{};uint n=callvalue()&255;
        uint width=(callvalue()>>8)&255;uint seed=callvalue()>>16;
        Entry[] rows=Entry[]();uint i=0;
        while{{if(i==n){{break;}}push(rows,Entry(seed+i,slice(pool,seed+i,width)));i=i+1;}}
        halt (Entry[]).encode(rows);", hex::encode(&pool));
    let mut cases = Vec::new();
    for (n, width, seed) in [(0usize,0usize,1usize),(1,0,1),(4,0,1),(8,0,1),(4,1,1),
        (4,31,1),(4,32,1),(4,33,1),(4,65,1),(4,65,9),(8,65,9),(8,129,9)] {
        let mut literals = Vec::new();
        let mut items = Vec::new();
        for id in seed..seed+n {
            let bytes = &pool[id..id+width];
            literals.push(format!("Entry({id},0x{})", hex::encode(bytes)));
            items.push(Token::Tuple(vec![num(id as u128),Token::Bytes(bytes.to_vec())]));
        }
        let array = if n==0 { "Entry[]()".to_string() } else { format!("[{}]", literals.join(",")) };
        let wire = encode(&[Token::Array(items)]);
        cases.push(Comparison {
            name: format!("runtime_frame/{n}/{width}/{seed}"),
            source: source.clone(),
            control: format!("{schema}Entry[] rows={array};halt (Entry[]).encode(rows);"),
            value: (n | width<<8 | seed<<16) as u128,
            expected: [(wire.len() as u32).to_le_bytes().to_vec(),wire].concat(),
            calls: 0, revert: false,
        });
    }
    cases
}

pub(super) fn checked_inputs(env: &Env) -> Vec<Comparison> {
    let payment = format!("import t from 'Asset.json';
        (bool ok,bytes reply)=call({:#x},0,t.transfer(address,uint256).encode(caller(),1));
        if(!ok || !t.transfer(address,uint256).decode(reply)){{revert 33;}}
        if(callvalue()==1){{revert 55;}}", env.asset);
    let mut pairs = Vec::new();
    for (kind, operation) in [
        ("staged", "uint x=uint(data);x=x*3;halt x+7;"),
        ("discarded", "uint unused=uint(data);halt callvalue()*3+7;"),
        ("revalidated", "uint beforeValue=uint(initial);initial=data;uint again=uint(initial);halt again*2+beforeValue+7;"),
    ] {
        let prepare = "bytes initial=bytes(callvalue());bytes data=slice(concat(initial,0xff),0,callvalue());";
        for n in [0u128, 1, 2, 20, 31, 32, 33, 34] {
            pairs.push(Comparison {
                name: format!("checked_input/{kind}/{n}"), value: n, calls: 1, revert: n != 32,
                source: format!("{payment}{prepare}{operation}"),
                control: format!("{payment}{prepare}if(len(data)!=32){{revert;}}halt uint(data)*3+7;"),
                expected: match n { 1 => word(55), 32 => word(3*n+7), _ => vec![] },
            });
        }
    }
    pairs
}

pub(super) fn cases() -> Vec<Comparison> {
    let mut out = frames();
    let mut push = |name: String, source: String, control: String, value: u128, result: u128| {
        out.push(Comparison { name, source, control, value, expected: word(result), calls: 0, revert: false });
    };
    for n in [0u128, 1, 17, 65535] {
        for (kind, source) in [
            ("reassign", "uint x=callvalue();x=x*3;x=x+7;halt x;"),
            ("cast", "bytes b=bytes(callvalue());uint x=uint(b);halt x*3+7;"),
            ("single_use", "uint x=callvalue()*3;uint y=x+7;halt y;"),
        ] {
            push(format!("scalar_path/{kind}/{n}"), source.into(), "halt callvalue()*3+7;".into(), n, n*3+7);
        }
        for count in [1usize, 4, 16] {
            let repeat = "if(callvalue()==0){x=x+7;}else{x=x+7;}".repeat(count);
            let flat = "x=x+7;".repeat(count);
            push(format!("transfer_cost/join/{count}/{n}"), format!("uint x=callvalue();{repeat}halt x;"),
                format!("uint x=callvalue();{flat}halt x;"), n, n+7*count as u128);
            let tests = "if(callvalue()==0){x=x+7;}else{x=x+8;}".repeat(count);
            push(format!("transfer_cost/constants/{count}/{n}"), format!("uint x=callvalue();{tests}halt x;"),
                format!("uint x=callvalue();if(x==0){{halt {};}}halt x+{};", count*7, count*8),
                n, n + count as u128 * if n==0 {7} else {8});
        }
    }
    for rounds in [1, 8, 32] {
        for width in [1, 3, 8] {
            let (source, control, expected) = bindings(rounds, width, 17);
            push(format!("lifetime/{rounds}/{width}"), source, control, 17, expected);
        }
    }
    for checks in [1usize, 4, 16] {
        for n in [1u128, 2, 17] {
            let (source, control) = joined(checks);
            push(format!("validation/join/{checks}/{n}"), source, control, n, 300/n*checks as u128);
        }
    }
    for n in [0u128, 1, 16, 42, 64] {
        let helper = "fn fold(uint n)->uint{uint i=0;uint s=0;while{if(i>=n){break;}s=s+i;i=i+1;}return s;}";
        push(format!("discard/counted/{n}"), format!("{helper}fold(callvalue());halt callvalue();"),
            "halt callvalue();".into(), n, n);
        push(format!("discard/branch/{n}"),
            format!("{helper}if(callvalue()%2==0){{fold(callvalue());}}else{{fold(callvalue()+1);}}halt callvalue();"),
            "halt callvalue();".into(), n, n);
    }
    out
}
