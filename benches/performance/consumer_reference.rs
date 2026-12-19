fn consumer_echo(t: &mut Tape) {
    t.push(&[Address::with_last_byte(4).as_slice(), &[0;32]].concat());
    t.low(0);
    t.op(CALL);
    t.check();
}

fn consumer_response(env: &Env, pool: &[u8], exit: Option<u8>) -> Vec<u8> {
    let mut t=Tape::default();
    let start=128+pool.len() as u32;
    t.op(VALUE);
    for displacement in [start+4,start+36,4] {
        t.op(VALUE);
        t.number(displacement.into());
        t.op(ADD);
    }
    t.push(pool);
    t.little(0);
    t.push(&128u32.to_be_bytes());
    t.low(0);
    t.op(DUP);
    consumer_echo(&mut t);
    if let Some(op)=exit {
        t.low(32);
        t.push(&4u32.to_be_bytes());
        t.op(POP);
        t.push(&selector("transfer(address,uint256)"));
        t.address(CALLER);
        t.number(1);
        t.push(&[env.asset.as_slice(), &[0;32], &68u32.to_be_bytes()].concat());
        t.op(CALL);
        t.check();
        t.low(64);
        t.push(&4u32.to_be_bytes());
        t.op(POP);
        t.number(1);
        t.op(EQ);
        t.check();
        consumer_echo(&mut t);
        t.push(&start.to_be_bytes());
        t.low(96);
        t.op(op);
        return t.0;
    }
    t.low(32);
    t.push(&4u32.to_be_bytes());
    t.op(DUP);
    t.range(SWAP,28,4);
    for _ in 0..2 {
        t.low(32);
        t.push(&4u32.to_be_bytes());
        t.op(POP);
    }
    t.push(&(start+4).to_be_bytes());
    t.low(0);
    t.op(POP);
    t.op(VALUE);
    t.invoke(Address::with_last_byte(4),32,start+4,32);
    t.load(0);
    t.op(ADD);
    t.number(1);
    t.op(ADD);
    t.finish(start+4,32)
}

fn probe_reference(mode: &str, success: bool, width: usize) -> Option<(Vec<u8>,Vec<u8>)> {
    let init=consumer_controls::probe_init(width,success);
    let request=vec![0x42;128];
    let mut t=Tape::default();
    t.op(VALUE);
    t.push(&request);
    t.push(&init);
    t.number(0);
    t.push(&(init.len() as u32).to_be_bytes());
    t.op(6);
    t.check();
    t.push(&32u32.to_be_bytes());
    t.low(0);
    t.op(DUP);
    t.range(DUP,160,20);
    t.number(0);
    t.low(0);
    t.op(CALL);
    let end=180+width as u32;
    let kind=match mode {
        "status" => { t.byte_word(end+4); 0 }
        "length" => {
            t.push(&[0;28]);
            t.range(DUP,end,4);
            1
        }
        "word" | "abi" => {
            t.push(&[0;28]);
            t.range(DUP,end,4);
            t.number(32);
            t.op(EQ);
            t.check();
            if mode=="abi" {
                t.load(180);
                t.number(2);
                t.op(LT);
                t.check();
            }
            t.load(180);
            if mode=="word" {2} else {3}
        }
        _ => return None,
    };
    t.op(VALUE);
    t.op(ADD);
    let native=abi("consumerProbe(bytes,bytes,uint256)",&[Token::Bytes(init),Token::Bytes(request),num(kind)]);
    Some((t.finish(end+5,32),native))
}

fn consumer_helper(pool: &[u8], dynamic: bool, steps: usize, sites: usize) -> (Vec<u8>,Vec<u8>) {
    let mut t=Tape::default();
    t.op(VALUE);
    if dynamic {
        t.load(0);
        t.number((pool.len()+1) as u128);
        t.op(LT);
        t.check();
    } else {
        t.number(3);
        t.op(MUL);
    }
    t.op(VALUE);
    if dynamic {t.push(pool);}
    let top=64+if dynamic {pool.len() as u32} else {0};
    let mut calls=Vec::new();
    for _ in 0..sites {
        if dynamic {
            t.push(&64u32.to_be_bytes());
            t.load(0);
        } else {
            t.load(32);
        }
        t.push(&[1,0,0,0,0]);
        let resume=t.0.len()-4;
        t.push(&[1]);
        calls.push(t.branch());
        t.mark(resume);
        if dynamic {
            t.load(32);
            t.op(ADD);
        }
        t.range(SWAP,32,32);
        t.range(POP,top,if dynamic {36} else {32});
    }
    t.load(32);
    if !dynamic {
        t.load(0);
        t.op(ADD);
    }
    t.range(RETURN,top,32);
    for patch in calls {t.mark(patch);}
    let argument=top+if dynamic {4} else {0};
    t.load(argument);
    for _ in usize::from(dynamic)..steps {
        if dynamic {t.load(argument);} else {t.number(1);}
        t.op(ADD);
    }
    t.range(SWAP,argument,32);
    t.range(POP,argument+37,32);
    t.op(JUMPI);
    let input=if dynamic {
        abi("consumerReads(bytes,uint256,uint256)",&[Token::Bytes(pool.to_vec()),num(steps as u128),num(sites as u128)])
    } else {
        abi("consumerUpdates(uint256,uint256)",&[num(steps as u128),num(sites as u128)])
    };
    (t.0,input)
}

pub(super) fn consumer_reference(env: &Env, pair: &Comparison) -> Option<(Vec<u8>,Vec<u8>)> {
    let pool:Vec<u8>=(0..512).map(|i| (73*i+17) as u8).collect();
    let mut t=Tape::default();
    let parts:Vec<_>=pair.name.split('/').collect();
    match parts.as_slice() {
        ["response","probe",mode,success,width,_] => {
            probe_reference(mode,success.parse().ok()?,width.parse().ok()?)
        }
        ["response","metadata",_] => Some((consumer_response(env,&pool,None),
            abi("consumerMetadata(bytes)",&[Token::Bytes(pool)]))),
        ["response","forward",exit,_] => {
            let op=match *exit { "halt"=>RETURN, "revert"=>REVERT, _=>return None };
            Some((consumer_response(env,&pool,Some(op)),
                abi("consumerForward(bytes,address,bool)",&[Token::Bytes(pool),address(env.asset),Token::Bool(op==REVERT)])))
        }
        ["response","boolean",_] => {
            let identity=Address::with_last_byte(4);
            t.op(VALUE);
            t.invoke(identity,32,0,32);
            t.push(b"next");
            t.invoke(identity,4,32,4);
            t.range(POP,32,4);
            t.load(0);
            t.number(2);
            t.op(LT);
            t.check();
            t.number(32);
            t.op(ADD);
            Some((t.finish(0,32),selector("consumerBoolean()")))
        }
        ["digest","nested",_] => {
            t.op(VALUE);
            t.load(0);
            t.number(506);
            t.op(LT);
            t.check();
            t.push(&pool);
            t.push(&39u32.to_be_bytes());
            t.low(0);
            t.op(SHA3);
            Some((t.finish(544,32),abi("consumerNested(bytes)",&[Token::Bytes(pool)])))
        }
        ["digest","chunks",_,_] => {
            t.op(VALUE);
            t.number(1024);
            t.op(DIV);
            t.op(VALUE);
            t.number(1024);
            t.op(MOD);
            t.load(0);
            t.load(32);
            t.op(SUB);
            t.load(32);
            t.number(128);
            t.op(ADD);
            t.push(&pool);
            t.push(&128u32.to_be_bytes());
            t.low(32);
            t.op(DUP);
            t.low(96);
            t.low(64);
            t.op(DUP);
            t.push(&640u32.to_be_bytes());
            t.low(0);
            t.op(SHA3);
            t.range(SWAP,0,32);
            Some((t.finish(0,32),abi("consumerChunks(bytes)",&[Token::Bytes(pool)])))
        }
        ["digest","hash_only" | "wrap",_] => {
            let framed=parts[1]=="wrap";
            t.op(VALUE);
            t.number(1024);
            t.op(MOD);
            t.push(&pool);
            if framed {t.push(&32u32.to_le_bytes());}
            t.push(&32u32.to_be_bytes());
            t.low(0);
            t.op(SHA3);
            Some((t.finish(544,if framed {36} else {32}),
                abi("consumerDigest(bytes,bool)",&[Token::Bytes(pool),Token::Bool(framed)])))
        }
        ["helper","scalar",steps,sites] => Some(consumer_helper(&pool,false,
            steps.parse().ok()?,sites.parse().ok()?)),
        ["helper","dynamic",steps,sites,_] => Some(consumer_helper(&pool,true,
            steps.parse().ok()?,sites.parse().ok()?)),
        _ => None,
    }
}
