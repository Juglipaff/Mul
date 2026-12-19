use super::*;

const ROW: &str = "struct Row { bytes first; uint id; bytes last; }";
const ENC: &str = "((bytes,uint8,bytes)[]).encode(rows)";
const ECHO: &str = "0x0000000000000000000000000000000000000004";

fn frame(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(),data.to_vec()].concat()
}

fn rows(n: usize, left: usize, right: usize) -> Vec<Token> {
    let data = records::pool();
    (1..=n).map(|i| Token::Tuple(vec![
        Token::Bytes(data[i..i+left].to_vec()), num(i as u128),
        Token::Bytes(data[7..7+right+i].to_vec()),
    ])).collect()
}

fn builder(filtered: bool) -> String {
    let limit = if filtered { "n*2" } else { "n" };
    let index = if filtered { "if((i & 1)!=0){continue;} uint k=i/2;" } else { "uint k=i;" };
    format!("{ROW} bytes data=0x{}; uint n=callvalue() & 255;
        uint a=(callvalue() >> 8) & 255; uint b=(callvalue() >> 16) & 255;
        uint limit={limit}; Row[] rows=Row[](); uint i=0;
        while {{if(i==limit){{break;}} i=i+1; {index}
            push(rows,Row(slice(data,k,a),k & 255,slice(data,7,b+k)));
        }}", hex::encode(records::pool()))
}

fn packing(out: &mut Vec<Comparison>) {
    let direct = builder(false);
    let filtered = builder(true);
    for (n,a,b) in [(0,0,0),(1,31,32),(8,0,0),(8,33,0),(8,0,33),(8,33,33),(24,65,129)] {
        let value = (n + (a << 8) + (b << 16)) as u128;
        let raw = encode(&[Token::Array(rows(n,a,b))]);
        let prepared = format!("bytes payload=0x{};",hex::encode(&raw));
        let call = |input: &str| format!("(bool ok,bytes reply)=call({ECHO},0,{input});
            if(!ok){{revert;}}halt reply;");
        let mut add = |mode: &str, source: String, control: String, expected: Vec<u8>| {
            out.push(Comparison {
                name: format!("layout/pack/{mode}/{n}/{a}/{b}"), source, control,
                value, expected, calls: usize::from(mode=="call"), revert: mode=="revert",
            });
        };
        let returned = format!("{direct}halt {ENC};");
        add("return",returned.clone(),format!("{prepared}halt payload;"),frame(&raw));
        add("revert",format!("{direct}revert {ENC};"),format!("{prepared}revert payload;"),frame(&raw));
        add("call",format!("{direct}{}",call(ENC)),format!("{prepared}{}",call("payload")),frame(&raw));
        add("hash",format!("{direct}halt uint(keccak({ENC}));"),
            format!("{prepared}if((callvalue() >> 24)!=0){{payload=bytes(callvalue());}}halt uint(keccak(payload));"),Keccak256::digest(&raw).to_vec());
        add("filtered",format!("{filtered}halt {ENC};"),returned.clone(),frame(&raw));
        let helper = direct.replacen(ROW,&format!("{ROW}fn pack(Row[] xs)->bytes{{return ((bytes,uint8,bytes)[]).encode(xs);}}"),1);
        add("helper",format!("{helper}halt pack(rows);"),returned,frame(&raw));
        let stored = format!("{direct}bytes payload={ENC};");
        add("reuse",format!("{stored}if(len(payload)>0){{halt {ENC};}}revert;"),
            format!("{stored}if(len(payload)>0){{halt payload;}}revert;"),frame(&raw));
        if n > 0 {
            let mut changed = rows(n,a,b);
            let Token::Tuple(first) = &mut changed[0] else { unreachable!() };
            first[1] = num(250);
            let changed = encode(&[Token::Array(changed)]);
            let finish = format!("rows[0].id=250; halt concat(payload,{ENC});");
            let before = format!("{prepared}{direct}{finish}");
            add("snapshot",format!("{stored}{finish}"),before,frame(&[raw,changed].concat()));
        }
    }
}

pub(super) fn frames(shape: &str) -> Vec<(usize,usize,Vec<u8>)> {
    let mut variants = vec![(5,0),(5,31),(5,32),(5,33),(5,129)];
    if shape != "fixed" { variants.extend([(1,1),(8,65)]); }
    variants.into_iter().map(|(n,width)| {
        let items = rows(n,width,2);
        let token = match shape {
            "fixed" => Token::FixedArray(items),
            "nested" => Token::Array(vec![Token::Array(vec![]),Token::Array(items)]),
            _ => Token::Array(items),
        };
        (n,width,encode(&[token]))
    }).collect()
}

fn decoding(out: &mut Vec<Comparison>, shape: &str, suffix: &str, access: &str) {
    let frames = frames(shape);
    let mut init = format!("{ROW}bytes input=0x{};",hex::encode(&frames[0].2));
    for (variant,(_,_,data)) in frames.iter().enumerate().skip(1) {
        init.push_str(&format!("if((callvalue() & 255)=={variant}){{input=0x{};}}",hex::encode(data)));
    }
    init.push_str(&format!("(bool ok,bytes reply)=call({ECHO},0,input);if(!ok){{revert;}}"));
    let layout = format!("((bytes,uint8,bytes){suffix})");
    let read = format!("{init} Row{suffix} xs={layout}.decode(reply);");
    for (variant,&(n,width,ref raw)) in frames.iter().enumerate() {
        let mut add = |mode: &str, pick: usize, source: String, control: String, expected: Vec<u8>| {
            out.push(Comparison {
                name: format!("layout/decode/{shape}/{mode}/{width}"), source, control,
                value: (variant + (pick << 8)) as u128, expected, calls: 1, revert: false,
            });
        };
        let validate = format!("{read}halt reply;");
        add("validate",0,validate.clone(),format!("{init}halt reply;"),frame(raw));
        add("reencode",0,format!("{read}halt {layout}.encode(xs);"),validate,frame(raw));
        for (label,index) in [("first",0),("middle",n/2),("last",n-1)] {
            add(label,index,format!("{read}halt {access}[callvalue() >> 8].id;"),
                format!("{read}halt (callvalue() >> 8)+1;"),word(index as u128+1));
        }
        let pick = n/2;
        let pool = records::pool();
        for (field,data) in [("first",&pool[pick+1..pick+1+width]),("last",&pool[7..10+pick])] {
            let label = format!("field_{field}");
            add(&label,pick,format!("{read}halt {access}[callvalue() >> 8].{field};"),
                format!("{read}halt 0x{};",hex::encode(data)),frame(data));
        }
        let tally = n*(n+1) + (width+2)*n;
        add("iterate",0,format!("{read}uint total=0; uint i=0;
            while {{ if(i==len({access})){{break;}}
                total=total+{access}[i].id+len({access}[i].first)+len({access}[i].last);
                i=i+1;
            }}halt total;"),format!("{read}halt {tally};"),word(tally as u128));
    }
}

pub(super) fn validation_inputs(shape: &str) -> Vec<(&'static str,Vec<u8>)> {
    let raw = frames(shape).into_iter().find(|(_,width,_)| *width == 33).unwrap().2;
    let table: usize = match shape { "fixed" => 32, "nested" => 192, _ => 64 };
    let last = table + 5*32 + 4*256;
    let mut variants = vec![("canonical",raw.clone())];
    for (fault,offset) in [("narrow",62),("left_padding",191),("right_padding",255)] {
        let mut data = raw.clone();
        data[last + offset] ^= 1;
        variants.push((fault,data));
    }
    let mut alias = raw.clone();
    alias.copy_within(last..last+32,last+64);
    variants.push(("tail_alias",alias));
    let mut shared = raw.clone();
    shared.copy_within(table+96..table+128,table+128);
    variants.push(("row_alias",shared));
    if shape == "nested" {
        let mut groups = raw.clone();
        groups.copy_within(64..96,96);
        variants.push(("group_alias",groups));
    }
    variants.push(("truncated",raw[..raw.len()-32].to_vec()));
    variants.push(("trailing",[raw,vec![0;32]].concat()));
    variants
}

fn invalid(out: &mut Vec<Comparison>, shape: &str, suffix: &str, access: &str) {
    let frames = validation_inputs(shape);
    let mut init = format!("{ROW}bytes input=0x{};",hex::encode(&frames[0].1));
    for (i,(_,raw)) in frames.iter().enumerate().skip(1) {
        init.push_str(&format!("if(callvalue()=={}){{input=0x{};}}",i+1,hex::encode(raw)));
    }
    init.push_str(&format!("(bool paid,bytes note)=call(caller(),1,0x);if(!paid){{revert 'pay';}}
        (bool ok,bytes reply)=call({ECHO},0,input);if(!ok){{revert 'echo';}}"));
    let read = format!("{init}Row{suffix} xs=((bytes,uint8,bytes){suffix}).decode(reply);");
    for (i,(fault,_)) in frames.iter().enumerate() {
        let revert = i != 0;
        out.push(Comparison {
            name: format!("layout/invalid/{shape}/{fault}"),
            source: format!("{read}halt {access}[0].id;"),
            control: format!("{read}halt 1;"),
            value: (i+1) as u128, expected: if revert { vec![] } else { word(1) },
            calls: 2, revert,
        });
    }
}

pub(super) fn cases(_env: &Env) -> Vec<Comparison> {
    let mut out = Vec::new();
    packing(&mut out);
    decoding(&mut out,"dynamic","[]","xs");
    decoding(&mut out,"fixed","[5]","xs");
    decoding(&mut out,"nested","[][]","xs[1]");
    invalid(&mut out,"dynamic","[]","xs");
    invalid(&mut out,"fixed","[5]","xs");
    invalid(&mut out,"nested","[][]","xs[1]");
    out
}
