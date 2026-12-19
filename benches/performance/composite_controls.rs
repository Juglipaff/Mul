use super::*;

fn frame(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(), data.to_vec()].concat()
}

fn row(id: u128, data: &[u8]) -> Vec<u8> {
    frame(&[word(id), frame(data)].concat())
}

fn table(rows: &[Vec<u8>]) -> Vec<u8> {
    [(rows.len() as u32).to_le_bytes().to_vec(), rows.concat()].concat()
}

fn reductions(out: &mut Vec<Comparison>) {
    for n in [0u128,1,16,64] {
        let mut pair = |name: &str, source: &str, control: &str, expected: u128| {
            out.push(Comparison {
                name: format!("reduction/{name}/{n}"), source: source.into(), control: control.into(),
                value: n, expected: word(expected), calls: 0, revert: false,
            });
        };
        pair("recursive",
            "fn sum(uint n)->uint{if(n==0){return 0;}return n+sum(n-1);}halt sum(callvalue());",
            "uint i=callvalue();uint s=0;while{if(i==0){break;}s=s+i;i=i-1;}halt s;",
            n*(n+1)/2);
        pair("squares",
            "uint a=0;uint b=0;uint i=callvalue();while{if(i<=0){break;}a=a+i;b=b+i*i;i=i-1;}halt a*1000000+b;",
            "uint a=0;uint b=0;uint i=callvalue();while{if(i==0){break;}a=a+i;b=b+i*i;i=i-1;}halt a*1000000+b;",
            (1..=n).map(|i| i*1_000_000+i*i).sum());
        pair("rotation",
            "fn fib(uint n,uint a,uint b)->uint{if(n==0){return a;}return fib(n-1,b,a+b);}halt fib(callvalue(),0,1);",
            "uint n=callvalue();uint a=0;uint b=1;while{if(n==0){break;}uint next=a+b;a=b;b=next;n=n-1;}halt a;",
            (0..n).fold((0u128,1u128), |(a,b),_| (b,a+b)).0);
    }
}

fn rotations(out: &mut Vec<Comparison>) {
    let source = |guard: &str| format!("uint i=callvalue()&255; uint end=(callvalue()>>8)&255;
        uint a=(callvalue()>>16)&255; uint b=(callvalue()>>24)&255; uint c=(callvalue()>>32)&255;
        uint keep=(callvalue()>>40)&255;
        while{{if({guard}){{break;}}uint prior=a;a=b;b=c;c=prior;i=i+1;}}
        halt ((a*256+b)*256+c)*256+keep;");
    for rounds in [0u8,1,16,65] {
        for seed in [1u8,129] {
            let start = seed/2;
            let mut values = [seed,255-seed,3];
            let input = [start,start+rounds,values[0],values[1],values[2],seed^57,0,0];
            values.rotate_left(usize::from(rounds%3));
            let expected = u32::from_be_bytes([values[0],values[1],values[2],input[5]]);
            out.push(Comparison {
                name: format!("reduction/live_rotation/{rounds}/{seed}"),
                source: source("i>=end"), control: source("i==end"),
                value: u128::from(u64::from_le_bytes(input)), expected: word(expected.into()),
                calls: 0, revert: false,
            });
        }
    }
}

fn growth(out: &mut Vec<Comparison>) {
    let source = |helper: bool| {
        let make = if helper { "make(i,echoed)" } else { "Row(i,echoed)" };
        let declaration = if helper { "fn make(uint n,bytes b)->Row{return Row(n,b);}" } else { "" };
        format!("struct Row {{uint amount;bytes memo;}}
            struct State {{Row[] live;Row[] saved;bytes stream;}}
            {declaration}
            uint n=callvalue()&255;uint step=(callvalue()>>8)&255;uint width=callvalue()>>16;
            bytes pool=0x{};Row[] xs=Row[]();Row[] saved=Row[]();bytes stream=0x;uint i=0;
            while{{if(i==n){{break;}}if(i==n/2){{saved=xs;}}i=i+1;
              if(i%step!=0){{continue;}}
              bytes chunk=slice(pool,0,(i*17)%(width+1));
              (bool ok,bytes echoed)=call(0x0000000000000000000000000000000000000004,0,chunk);
              if(!ok){{revert;}}stream=concat(stream,echoed);push(xs,{make});
            }}halt State(xs,saved,stream);", "71".repeat(65))
    };
    for n in [0usize,8,16,32,64] {
        for step in [1usize,4] {
            let mut stream = Vec::new();
            let rows: Vec<_> = (1..=n).filter(|i| i%step==0).map(|i| {
                let chunk = vec![0x71; i*17%66];
                stream.extend_from_slice(&chunk);
                row(i as u128, &chunk)
            }).collect();
            out.push(Comparison {
                name: format!("growth_control/helper_echo/{n}/{step}"),
                source: source(true), control: source(false),
                value: n as u128 | (step as u128)<<8 | 65<<16,
                expected: frame(&[table(&rows), table(&rows[..n/2/step]), frame(&stream)].concat()),
                calls: rows.len(), revert: false,
            });
        }
    }
}

fn edits(out: &mut Vec<Comparison>) {
    for (name, init, edit, before, after) in [
        ("memo", "Row current=Row(1,0xaa);", "current.memo=next;",
            "Row saved=current;", "Row saved=Row(1,0xaa);"),
        ("element", "Row[] current=[Row(1,0xaa),Row(2,0xbb)];", "current[0]=Row(1,next);",
            "Row[] saved=current;", "Row[] saved=[Row(1,0xaa),Row(2,0xbb)];"),
    ] {
        let make = |shared: bool| {
            let ty = if name=="memo" { "Row" } else { "Row[]" };
            let (prefix, suffix) = if shared { (before,"") } else { ("",after) };
            format!("struct Row {{uint amount;bytes memo;}}
                struct State {{{ty} saved;{ty} current;}}
                bytes next=slice(0x{},0,callvalue());{init}{prefix}{edit}{suffix}
                halt State(saved,current);", "71".repeat(65))
        };
        for width in [0usize,31,32,33,65] {
            let part = |bytes: &[u8]| if name=="memo" { row(1,bytes) }
                else { table(&[row(1,bytes), row(2,&[0xbb])]) };
            out.push(Comparison {
                name: format!("growth_control/{name}/{width}"),
                source: make(true), control: make(false), value: width as u128,
                expected: frame(&[part(&[0xaa]), part(&vec![0x71;width])].concat()),
                calls: 0, revert: false,
            });
        }
    }
}

fn retention(out: &mut Vec<Comparison>, env: &Env) {
    let row = |id, bytes: &[u8]| frame(&[env.executor.as_slice().to_vec(), word(id), frame(bytes)].concat());
    let source = records::scratch_program(false);
    let control = source.replace("if(i%3==0){continue;}", "if(i%3!=0){")
        .replace("other.memo=concat(other.memo,0xff);", "other.memo=concat(other.memo,0xff);}");
    for (n, width, pick) in [(8usize,0usize,3usize),(40,0,3),(8,129,8),(40,129,8),
                              (8,256,7),(40,256,7),(104,256,7),(40,33,39),(40,33,41)] {
        let mut live = vec![row(0,&[]);2];
        let mut saved = live.clone();
        let mut other = live[0].clone();
        let mut digest = Vec::new();
        let pool = records::pool();
        for i in 1..=n {
            let bytes = pool[..i*17%(width+1)].to_vec();
            digest = Keccak256::digest([digest,word(i as u128),pool[..width].to_vec()].concat()).to_vec();
            live[i%2] = row(i as u128,&bytes);
            if i == pick { saved = live.clone(); }
            if i%3 != 0 { other = row(i as u128,&[bytes,vec![0xff]].concat()); }
        }
        out.push(Comparison {
            name: format!("retention/continue/{n}/{width}/{pick}"),
            source: source.clone(), control: control.clone(),
            value: n as u128 | (pick as u128)<<8 | (width as u128)<<16,
            expected: frame(&[table(&live),table(&saved),other,frame(&digest)].concat()),
            calls: 0, revert: false,
        });
    }
}

pub(super) fn cases(env: &Env) -> Vec<Comparison> {
    let mut out = Vec::new();
    reductions(&mut out);
    rotations(&mut out);
    growth(&mut out);
    edits(&mut out);
    retention(&mut out, env);
    out
}
