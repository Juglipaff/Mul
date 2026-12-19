use super::*;

const ORDER: &str = "struct Order {address maker; uint amount; bytes memo;}";
const ENCODE: &str = "b.submitBatch(Order[]).encode(orders)";
const SUBMIT: &str = "submitBatch((address,uint256,bytes)[])";

type Catalog = Vec<(Case, Option<String>)>;

fn literal(data: &[u8]) -> String {
    format!("0x{}", hex::encode(data))
}

fn frame(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(), data.to_vec()].concat()
}

pub(super) fn pool() -> Vec<u8> {
    (0..256).map(|i| (73*i + 19) as u8).collect()
}

#[derive(Clone, Copy)]
struct Shape {
    count: u32,
    width: u32,
    start: u32,
    trim: u32,
    seed: u32,
}

impl Shape {
    fn value(self) -> u128 {
        [self.count, self.width, self.start, self.trim, self.seed].into_iter()
            .rev().fold(0, |v, x| (v << 8) | u128::from(x))
    }

    fn rows(self, filtered: bool) -> Vec<(u32, u32)> {
        (1..=self.count).filter(|i| !filtered || i%3 != 1)
            .map(|i| (i, self.width - self.trim*i % (self.width + 1))).collect()
    }

    fn orders(self, env: &Env, filtered: bool, bad: u32) -> Token {
        let data = pool();
        Token::Array(self.rows(filtered).into_iter().map(|(i, width)| {
            let amount = if bad == i { 0 } else { self.seed + i };
            let memo = &data[self.start as usize..(self.start + width) as usize];
            Token::Tuple(vec![address(env.executor), num(amount.into()), Token::Bytes(memo.to_vec())])
        }).collect())
    }
}

fn decode(out: &mut Catalog, env: &Env, nested: bool) {
    let family = if nested { "packet" } else { "records" };
    let (ty, rows) = if nested { ("Packet", "decoded.orders") } else { ("Order[]", "decoded") };
    let mut init = format!("{ORDER} struct Packet {{Order[] orders; bytes note;}}");
    let mut frames = Vec::new();
    for (count, width, trim) in [(0,0,0),(1,33,0),(6,0,0),(6,65,5),(12,129,17)] {
        let shape = Shape { count, width, trim, seed: 1, start: 7 };
        let encode_frame = |s: Shape| {
            let orders = s.orders(env, false, 0);
            if nested {
                encode(&[Token::Tuple(vec![orders, Token::Bytes(pool()[..width as usize].to_vec())])])
            } else {
                encode(&[orders])
            }
        };
        let raw = encode_frame(shape);
        let data = literal(&raw);
        if frames.is_empty() {
            init.push_str(&format!("bytes input={data};"));
        } else {
            init.push_str(&format!("if((callvalue() & 255)=={}){{input={data};}}", frames.len()));
        }
        frames.push((shape, raw, encode_frame(Shape { seed: 2, ..shape })));
    }
    init.push_str("(bool ok,bytes reply)=call(0x0000000000000000000000000000000000000004,0,input);if(!ok){revert;}");
    for (variant, (shape, raw, changed)) in frames.into_iter().enumerate() {
        let suffix = format!("{}/{}", shape.count, shape.width);
        let widths: Vec<_> = shape.rows(false).into_iter().map(|r| r.1).collect();
        let mut modes = vec![("forward",0,0), ("validate",1,0), ("reencode",3,0), ("mutate",4,0)];
        if shape.count > 0 {
            modes.extend([("control_first",5,0), ("first",2,0)]);
            if shape.count > 1 {
                modes.extend([("control_middle",5,shape.count/2), ("middle",2,shape.count/2),
                    ("control_last",5,shape.count-1), ("last",2,shape.count-1)]);
            }
        }
        for (action, mode, index) in modes {
            let mut source = init.clone();
            if mode != 0 {
                source.push_str(&format!("{ty} decoded=({ty}).decode(reply);"));
            }
            source.push_str(&match mode {
                0 | 1 => "halt reply;".into(),
                2 => format!("halt {rows}[callvalue() >> 8].amount;"),
                3 => format!("halt ({ty}).encode(decoded);"),
                5 => "halt (callvalue() >> 8)+2;".into(),
                _ => format!("uint i=0;while{{if(i==len({rows})){{break;}}
                    {rows}[i].amount={rows}[i].amount+1;i=i+1;}}halt ({ty}).encode(decoded);"),
            });
            let expected = match mode {
                2 | 5 => word((shape.seed + index + 1).into()),
                4 => frame(&changed),
                _ => frame(&raw),
            };
            let base = match mode {
                0 | 5 => None,
                1 => Some("forward".to_string()),
                2 => Some(format!("control_{action}")),
                4 => Some("reencode".to_string()),
                _ => Some("validate".to_string()),
            };
            let case = Case {
                name: format!("decode/{family}/{action}/{suffix}"), source,
                value: variant as u128 | (u128::from(index) << 8),
                hand: hand::decode_records(&raw, &widths, nested.then_some(shape.width), mode),
                native: abi("decodeRecords(bytes,bool,uint256)", &[Token::Bytes(raw.clone()),
                    Token::Bool(nested), num(mode.into())]),
                expected, calls: 1, revert: false,
            };
            out.push((case, base.map(|b| format!("decode/{family}/{b}/{suffix}"))));
        }
    }
}

fn malformed(out: &mut Catalog, env: &Env) {
    let shape = Shape { count: 4, width: 33, start: 0, trim: 0, seed: 1 };
    let raw = encode(&[shape.orders(env, false, 0)]);
    let mut padding = raw.clone();
    *padding.last_mut().unwrap() = 1;
    let mut offset = raw.clone();
    offset[64 + 4*32 - 1] ^= 1;
    let mut trailing = raw.clone();
    trailing.extend([0; 32]);
    let mut short = raw.clone();
    short.pop();
    let inputs = [("padding", padding), ("offset", offset), ("trailing", trailing), ("truncated", short)];
    let mut init = format!("{ORDER}bytes input={};", literal(&raw));
    for (i, (_, data)) in inputs.iter().enumerate() {
        init.push_str(&format!("if(callvalue()=={}){{input={};}}", i+1, literal(data)));
    }
    init.push_str("(bool ok,bytes reply)=call(0x0000000000000000000000000000000000000004,0,input);
        if(!ok){revert;}Order[] decoded=(Order[]).decode(reply);");
    for (i, (kind, data)) in inputs.into_iter().enumerate() {
        for (action, mode, exit) in [("validate",1,"halt reply;"), ("project",2,"halt decoded[0].amount;"),
                                     ("reencode",3,"halt (Order[]).encode(decoded);")] {
            let case = Case {
                name: format!("decode/reject/{kind}/{action}"), source: format!("{init}{exit}"),
                value: i as u128 + 1, calls: 1, revert: true, expected: vec![],
                hand: hand::decode_records(&data, &[33;4], None, mode),
                native: abi("decodeRecords(bytes,bool,uint256)", &[Token::Bytes(data.clone()),
                    Token::Bool(false), num(mode.into())]),
            };
            out.push((case, None));
        }
    }
}

fn builder(form: &str, s: Shape) -> String {
    let memo = match form {
        "fixed" if s.width == 20 => format!("slice({},0,20)", literal(&pool()[..21])),
        "fixed" => literal(&pool()[..s.width as usize]),
        _ => "slice(pool,start,width-cut)".into(),
    };
    let amount = match form {
        "reject" => "uint amount=seed+i;if(i==(callvalue() >> 40)){amount=0;}",
        "fixed" | "variable" => "uint amount=seed+i+start+cut;",
        _ => "uint amount=seed+i;",
    };
    let insert = format!("push(orders,Order(self(),amount,{memo}));");
    let append = match form {
        "branch" => format!("if(i%3!=1){{{insert}}}"),
        "continue" => format!("if(i%3==1){{continue;}}{insert}"),
        _ => insert,
    };
    format!("uint n=callvalue() & 255;uint width=(callvalue() >> 8) & 255;
        uint start=(callvalue() >> 16) & 255;uint trim=(callvalue() >> 24) & 255;
        uint seed=(callvalue() >> 32) & 255;bytes pool={};
        Order[] orders=Order[]();uint i=0;
        while{{if(i==n){{break;}}i=i+1;uint cut=(trim*i)%(width+1);{amount}{append}}}", literal(&pool()))
}

fn pack(out: &mut Catalog, env: &Env, shape: Shape, forms: &[(&str, &str)], bad: u32) {
    let suffix = if bad == 0 { format!("{}/{}", shape.count, shape.width) } else { format!("bad/{bad}") };
    for &(form, base) in forms {
        let filtered = matches!(form, "branch" | "continue");
        let token = shape.orders(env, filtered, bad);
        let data = abi(SUBMIT, &[token]);
        let mode = match form {
            "revert" | "pre_revert" => 1,
            "hash" | "pre_hash" => 2,
            "submit" | "stored_submit" | "reject" | "pre_submit" => 3,
            _ => 0,
        };
        let prepared = form.starts_with("pre_");
        let stage = match form { "literal" => Some(0), "construct" => Some(1), "finalize" => Some(2), _ => None };
        let mut source = format!("import b from 'Book.json';{ORDER}");
        if form == "helper" {
            source.push_str("fn pack(Order[] xs)->bytes{return b.submitBatch(Order[]).encode(xs);}");
        }
        if stage.is_some() {
            source.push_str(&format!("uint path=callvalue() >> 48;if(path!=0){{{}
                if(path==2){{halt {ENCODE};}}if(path==3){{halt orders;}}}}halt {};", builder(form, shape), literal(&data)));
        } else {
            let mut input = ENCODE.to_owned();
            if prepared {
                input = literal(&data);
                if mode == 2 {
                    source.push_str(&format!("bytes raw={input};if((callvalue() >> 48)!=0){{raw=bytes(callvalue());}}"));
                    input = "raw".into();
                }
            } else {
                source.push_str(&builder(form, shape));
                if form == "helper" { input = "pack(orders)".into(); }
                if matches!(form, "stored" | "stored_submit") {
                    source.push_str(&format!("bytes data={input};"));
                    input = "data".into();
                }
            }
            source.push_str(&match mode {
                0 => format!("halt {input};"),
                1 => format!("revert {input};"),
                2 => format!("halt uint(keccak({input}));"),
                _ => format!("(bool ok,bytes raw)=call({:#x},0,{input});if(!ok){{revert raw;}}halt uint(raw);", env.book),
            });
        }
        let expected = match mode {
            2 => Keccak256::digest(&data).to_vec(),
            3 if bad != 0 => frame(&abi("Error(string)", &[Token::String("empty order".into())])),
            3 => Keccak256::digest(&data[4..]).to_vec(),
            _ => frame(&data),
        };
        let hand = if prepared || stage == Some(0) {
            hand::prepared(env.book, &data, mode)
        } else {
            hand::orders(env.book, &pool(), &shape.rows(filtered), mode, bad != 0)
        };
        let native = abi("records(bytes,bytes,uint256,bool)", &[
            Token::Bytes(if prepared { vec![] } else { pool() }),
            Token::Bytes(if prepared || stage.is_some() { data } else { vec![] }),
            num(mode.into()), Token::Bool(filtered)]);
        let case = Case {
            name: format!("pack/{form}/{suffix}"), source, hand, native, expected,
            value: shape.value() | (u128::from(bad) << 40) | (stage.unwrap_or(0) << 48),
            calls: usize::from(mode == 3), revert: mode == 1 || bad != 0,
        };
        out.push((case, (!base.is_empty()).then(|| format!("pack/{base}/{suffix}"))));
    }
}

fn ragged(out: &mut Catalog) {
    let bank = vec![vec![], vec![255;31], vec![1;32], vec![7;33], vec![9;65], vec![10;129]];
    let mut data = Vec::new();
    let mut starts = Vec::new();
    let mut widths = Vec::new();
    for item in &bank {
        starts.push(data.len().to_string());
        widths.push(item.len().to_string());
        data.extend_from_slice(item);
    }
    let builder = format!("struct Row {{uint id; bytes memo;}}
        bytes bank={};uint[] starts=[{}];uint[] widths=[{}];
        uint n=callvalue() & 255;uint salt=callvalue() >> 8;
        Row[] rows=Row[]();uint i=0;
        while{{if(i==n){{break;}}uint k=(i+salt)%len(widths);
        push(rows,Row(salt+i,slice(bank,starts[k],widths[k])));i=i+1;}}",
        literal(&data), starts.join(","), widths.join(","));
    for (count, salt) in [(0,0),(6,0),(6,1),(7,3)] {
        let mut sizes = Vec::new();
        let rows = (salt..salt+count).map(|i| {
            let memo = &bank[i%bank.len()];
            sizes.push(memo.len() as u32);
            Token::Tuple(vec![num(i as u128), Token::Bytes(memo.clone())])
        }).collect();
        let raw = encode(&[Token::Array(rows)]);
        for hash in [false, true] {
            let kind = if hash { "hash" } else { "return" };
            let base = format!("ragged/pre_{kind}/{count}/{salt}");
            for prepared in [true, false] {
                let mut source = String::new();
                let input = if prepared {
                    source.push_str(&format!("bytes data={};if((callvalue() >> 48)!=0){{data=bytes(callvalue());}}", literal(&raw)));
                    "data"
                } else {
                    source.push_str(&builder);
                    "(Row[]).encode(rows)"
                };
                source.push_str(&if hash { format!("halt uint(keccak({input}));") } else { format!("halt {input};") });
                let case = Case {
                    name: if prepared { base.clone() } else { format!("ragged/{kind}/{count}/{salt}") },
                    source, value: (count | salt << 8) as u128, calls: 0, revert: false,
                    expected: if hash { Keccak256::digest(&raw).to_vec() } else { frame(&raw) },
                    hand: if prepared { hand::prepared(Address::ZERO, &raw, if hash { 2 } else { 0 }) }
                          else { hand::rotated(&bank, &sizes, hash) },
                    native: abi("rotated(bytes[],bytes,bool)", &[
                        Token::Array(if prepared { vec![] } else { bank.iter().cloned().map(Token::Bytes).collect() }),
                        Token::Bytes(if prepared { raw.clone() } else { vec![] }), Token::Bool(hash)]),
                };
                out.push((case, (!prepared).then(|| base.clone())));
            }
        }
    }
}

const IDENTITY: &str = "0x0000000000000000000000000000000000000004";

#[derive(Clone, Copy, Debug)]
pub(super) enum Form { Direct, Continue, Helper, Echo }

fn inputs() -> String {
    format!("uint n=callvalue() & 255; uint width=(callvalue() >> 8) & 255;
        uint start=(callvalue() >> 16) & 255; uint trim=(callvalue() >> 24) & 255;
        uint seed=(callvalue() >> 32) & 255; bytes pool={};", literal(&pool()))
}

pub(super) fn builder_program(form: Form, edit: bool) -> String {
    let helper = if matches!(form, Form::Helper) {
        "fn make(uint id,bytes chunk)->Order{return Order(self(),id,chunk);}"
    } else { "" };
    let mut insert = "bytes chunk=slice(pool,start,width-(trim*i)%(width+1));".to_owned();
    if matches!(form, Form::Echo) {
        insert.push_str(&format!("(bool sent,bytes echoed)=call({IDENTITY},0,chunk);
            if(!sent){{revert;}}chunk=echoed;"));
    }
    let amount = if edit { "seed+i" } else { "seed+i+len(chunk)" };
    let make = if matches!(form, Form::Helper) { format!("make({amount},chunk)") }
               else { format!("Order(self(),{amount},chunk)") };
    insert.push_str(&format!("push(xs,{make});stream=concat(stream,chunk);"));
    if edit {
        insert.push_str("xs[len(xs)-1].amount=xs[len(xs)-1].amount+len(chunk);");
    }
    let body = if matches!(form, Form::Continue) {
        format!("if(i%period!=0){{continue;}}{insert}")
    } else { format!("if(i%period==0){{{insert}}}") };
    format!("{ORDER}{helper}struct Output {{Order[] live; Order[] saved; bytes stream;}}
        {}uint period=(callvalue() >> 40) & 255;Order[] xs=Order[]();Order[] saved=Order[]();
        bytes stream=0x;uint i=0;while{{if(i==n){{break;}}
        if(i==n/2){{saved=xs;}}i=i+1;{body}}}
        if((callvalue() >> 48)!=0){{halt len(xs)+len(saved)+len(stream);}}
        halt Output(xs,saved,stream);", inputs())
}

pub(super) fn scratch_program(hash_only: bool) -> String {
    let updates = if hash_only { "" } else {
        "xs[i%2]=Order(self(),i,slice(scratch,32,(i*17)%(width+1)));
         if(i==pick){saved=xs;}
         if(i%3==0){continue;}
         other=xs[i%2];other.memo=concat(other.memo,0xff);"
    };
    format!("{ORDER}struct Roots {{Order[] current;Order[] saved;Order other;bytes digest;}}
        bytes pool={};uint n=callvalue() & 255;uint pick=(callvalue() >> 8) & 255;
        uint width=callvalue() >> 16;Order[] xs=[Order(self(),0,0x),Order(self(),0,0x)];
        Order[] saved=xs;Order other=xs[0];bytes digest=0x;uint i=0;
        while{{if(i==n){{break;}}i=i+1;
            bytes scratch=concat(bytes(i),slice(pool,0,width));
            digest=keccak(concat(digest,scratch));
            {updates}
        }}halt Roots(xs,saved,other,digest);", literal(&pool()))
}

fn native_row(env: &Env, amount: u32, memo: &[u8]) -> Vec<u8> {
    frame(&[env.executor.as_slice().to_vec(), word(amount.into()), frame(memo)].concat())
}

fn native_rows(rows: &[Vec<u8>]) -> Vec<u8> {
    [(rows.len() as u32).to_le_bytes().to_vec(), rows.concat()].concat()
}

fn growth(out: &mut Catalog, env: &Env) {
    let data = pool();
    for (count, width, period) in [(0,0,1),(8,0,1),(8,33,255),(16,65,2),(32,129,1),(64,129,1),(64,65,8)] {
        let s = Shape { count, width, start: 3, trim: 17, seed: 7 };
        let selected: Vec<_> = s.rows(false).into_iter().filter(|(i,_)| i % period == 0).collect();
        let mut stream = Vec::new();
        let rows: Vec<_> = selected.iter().map(|&(i,w)| {
            let memo = &data[3..3+w as usize];
            stream.extend_from_slice(memo);
            native_row(env, s.seed + i + w, memo)
        }).collect();
        let saved = (count / 2 / period) as usize;
        for scalar in [true, false] {
            let suffix = format!("{}/{count}/{width}/{period}", if scalar { "length" } else { "return" });
            let expected = if scalar { word((rows.len()+saved+stream.len()) as u128) }
                else { frame(&[native_rows(&rows), native_rows(&rows[..saved]), frame(&stream)].concat()) };
            for (name, form, edit, base) in [
                ("direct", Form::Direct, false, None), ("helper", Form::Helper, false, Some("direct")),
                ("continue", Form::Continue, false, Some("direct")), ("edited", Form::Direct, true, Some("direct")),
                ("echo", Form::Echo, false, None), ("echo_edited", Form::Echo, true, Some("echo")),
            ] {
                let echo = matches!(form, Form::Echo);
                out.push((Case {
                    name: format!("growth/{name}/{suffix}"), source: builder_program(form, edit),
                    value: s.value() | (u128::from(period) << 40) | (u128::from(scalar) << 48),
                    hand: hand::growth(&data, &selected, saved, echo, scalar),
                    native: abi("growth(bytes,bool)", &[Token::Bytes(data.clone()), Token::Bool(echo)]),
                    expected: expected.clone(), calls: if echo { rows.len() } else { 0 }, revert: false,
                }, base.map(|b| format!("growth/{b}/{suffix}"))));
            }
        }
    }
}

fn scratch(out: &mut Catalog, env: &Env) {
    let data = pool();
    for (n, pick, width) in [(0u32,0u32,0usize),(8,3,0),(40,3,0),(8,3,129),(40,3,129),
                              (8,3,256),(40,3,256),(104,3,256),(32,24,33)] {
        let suffix = format!("{n}/{width}/{pick}");
        for hash_only in [true, false] {
            let mut live = vec![native_row(env, 0, &[]); 2];
            let mut saved = live.clone();
            let mut other = live[0].clone();
            let mut digest = vec![];
            for i in 1..=n {
                digest = Keccak256::digest([digest, word(i.into()), data[..width].to_vec()].concat()).to_vec();
                if hash_only { continue; }
                let memo = &data[..(i as usize * 17) % (width + 1)];
                live[i as usize % 2] = native_row(env, i, memo);
                if i == pick { saved = live.clone(); }
                if i % 3 != 0 { other = native_row(env, i, &[memo, &[255]].concat()); }
            }
            let kind = if hash_only { "hash" } else { "mutate" };
            out.push((Case {
                name: format!("scratch/{kind}/{suffix}"), source: scratch_program(hash_only),
                value: u128::from(n) | (u128::from(pick) << 8) | ((width as u128) << 16),
                expected: frame(&[native_rows(&live), native_rows(&saved), other, frame(&digest)].concat()),
                hand: hand::scratch(&data, n, pick, width as u32, hash_only),
                native: abi("scratch(bytes,bool)", &[Token::Bytes(data.clone()), Token::Bool(hash_only)]),
                calls: 0, revert: false,
            }, (!hash_only).then(|| format!("scratch/hash/{suffix}"))));
        }
    }
}

fn mutations(out: &mut Catalog, env: &Env) {
    let data = pool();
    for (count, width) in [(0,0),(1,33),(8,0),(8,129),(12,65),(48,33)] {
        let s = Shape { count, width, trim: 7, start: 0, seed: 1 };
        let raw = encode(&[s.orders(env, false, 0)]);
        let widths: Vec<_> = s.rows(false).iter().map(|r| r.1).collect();
        let initial: Vec<_> = widths.iter().enumerate().map(|(k,&w)|
            native_row(env, k as u32+2, &data[..w as usize])).collect();
        let init = format!("{ORDER} struct Pair {{Order[] before;Order[] after;}}(bool ok,bytes reply)=call({IDENTITY},0,{});if(!ok){{revert;}}
            Order[] decoded=(Order[]).decode(reply);", literal(&raw));
        let mut add = |name: &str, base: Option<&str>, mode: u32, arg: u32, body: &str, expected: Vec<u8>| {
            let key = |kind: &str| format!("records/{kind}/{count}/{width}/{arg}");
            out.push((Case {
                name: key(name), source: format!("{init}{body}"), value: arg.into(),
                native: abi("editRecords(bytes,uint256)", &[Token::Bytes(raw.clone()),num(mode.into())]),
                hand: hand::edit_records(&raw, &widths, mode, arg),
                calls: 1, revert: false, expected,
            }, base.map(key)));
        };
        if count != 48 {
            let sum = (0..count).map(|i| i+2+widths[i as usize]).sum::<u32>();
            for (kind, mode, arg, body) in [
                ("length", 1, count, "halt len(decoded);"),
                ("iterate", 2, sum, "uint i=0;uint total=0;while{if(i==len(decoded)){break;}
                    total=total+decoded[i].amount+len(decoded[i].memo);i=i+1;}halt total;"),
            ] {
                let control = format!("validate_{kind}");
                add(&control, None, 0, arg, "halt callvalue();", word(arg.into()));
                add(kind, Some(&control), mode, arg, body, word(arg.into()));
            }
        }
        if count == 8 {
            for k in [0,4,7] {
                add("roundtrip", None, 3, k, "halt (Order[]).encode(decoded);", frame(&raw));
                let mut changed = raw.clone();
                let pos = 64 + 32*count + widths[..k as usize].iter().map(|w| 128+w.div_ceil(32)*32).sum::<u32>();
                changed[pos as usize+63] += 1;
                add("mutate", Some("roundtrip"), 4, k, "uint k=callvalue();decoded[k].amount=decoded[k].amount+1;
                    halt (Order[]).encode(decoded);", frame(&changed));
            }
            for rounds in [0,8,32,64] {
                let mut amounts: Vec<_> = (2..count+2).collect();
                for i in 0..rounds { amounts[(i%count) as usize] += i; }
                let changed = amounts.iter().zip(&widths).map(|(&v,&w)| native_row(env,v,&data[..w as usize]));
                let rows: Vec<_> = initial.iter().cloned().chain(changed).collect();
                add("repeat", None, 5, rounds, "Order[] saved=decoded;uint i=0;while{if(i==callvalue()){break;}
                    uint k=i%len(decoded);decoded[k].amount=decoded[k].amount+i;i=i+1;}halt concat(saved,decoded);",
                    native_rows(&rows));
            }
        }
        if count == 48 {
            for removed in [0,1,8,16,32,48] {
                let left = count-removed;
                let mut after = initial[..left as usize].to_vec();
                after.push(native_row(env,(left+2..count+2).sum(),&word(removed.into())));
                let expected = frame(&[native_rows(&initial),native_rows(&after)].concat());
                for (kind, action, trim, base) in [
                    ("slice","sum=sum+decoded[len(decoded)-1-i].amount;","decoded=slice(decoded,0,len(decoded)-i);",None),
                    ("pop","sum=sum+decoded[len(decoded)-1].amount;pop(decoded);","",Some("slice")),
                ] {
                    let body = format!("Order[] saved=decoded;
                        uint sum=0;uint i=0;while{{if(i==callvalue()){{break;}}{action}i=i+1;}}
                        {trim}push(decoded,Order(self(),sum,bytes(i)));halt Pair(saved,decoded);");
                    add(kind,base,6,removed,&body,expected.clone());
                }
            }
        }
    }
}

pub fn cases(env: &Env) -> Catalog {
    let mut out = Vec::new();
    decode(&mut out, env, false);
    decode(&mut out, env, true);
    malformed(&mut out, env);
    let mixed = Shape { count: 8, width: 65, start: 7, trim: 11, seed: 3 };
    for (count, width, trim) in [(0,0,0),(1,0,0),(4,32,0),(8,65,11),(8,129,17),(16,65,11)] {
        let shape = Shape { count, width, trim, ..mixed };
        pack(&mut out, env, shape, &[
            ("pre_return",""), ("return","pre_return"), ("stored","return"), ("helper","return"),
            ("pre_revert",""), ("revert","pre_revert"), ("pre_hash",""), ("hash","pre_hash"),
            ("pre_submit",""), ("submit","pre_submit"), ("stored_submit","pre_submit"),
            ("branch",""), ("continue","branch"), ("literal",""), ("construct","literal"),
            ("finalize","construct"),
        ], 0);
    }
    for bad in [1,4,8] {
        pack(&mut out, env, mixed, &[("pre_submit",""), ("reject","pre_submit")], bad);
    }
    for width in [0,1,20,31,32,33,63,64,65,129] {
        let shape = Shape { width, start: 0, trim: 0, ..mixed };
        pack(&mut out, env, shape, &[("fixed",""), ("variable","fixed")], 0);
    }
    ragged(&mut out);
    growth(&mut out, env);
    scratch(&mut out, env);
    mutations(&mut out, env);
    out
}
