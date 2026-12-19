use super::*;

const IDENTITY: &str = "0x0000000000000000000000000000000000000004";

fn framed(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(),data.to_vec()].concat()
}

pub(super) fn probe_init(width: usize, success: bool) -> Vec<u8> {
    let size=width as u16;
    let [hi,lo]=size.to_be_bytes();
    let runtime=[0x61,hi,lo,0x5f,if success {0xf3} else {0xfd}];
    let mut init=vec![0x60,5,0x60,10,0x5f,0x39,0x60,5,0x5f,0xf3];
    init.extend(runtime);
    init
}

fn probe_cases(rows: &mut Vec<Comparison>) {
    for success in [false,true] {
        for width in [0usize,31,32,33,512] {
            let init=probe_init(width,success);
            let setup=format!("(bool installed,address target)=create(0,0x{});
                if(!installed){{revert 'fixture';}}",hex::encode(init));
            for input in [0usize,128] {
                let request=format!("slice(0x{},0,callvalue())",hex::encode([0x42;128]));
                let call=format!("{setup}(bool ok,bytes r)=call(target,0,{request});");
                let cases=[
                    ("status","uint(ok)",u128::from(success),false),
                    ("length","len(r)",width as u128,false),
                    ("word","uint(r)",0,width!=32),
                    ("abi","uint((bool).decode(r))",0,width!=32),
                ];
                for (mode,expr,result,revert) in cases {
                    let control=if revert {
                        format!("{setup}call(target,0,{request});revert;")
                    } else {
                        format!("{setup}call(target,0,{request});halt callvalue()+{result};")
                    };
                    rows.push(Comparison {
                        name:format!("response/probe/{mode}/{success}/{width}/{input}"),
                        source:format!("{call}halt callvalue()+{expr};"),control,
                        value:input as u128,calls:1,revert,
                        expected:if revert {vec![]} else {word(input as u128+result)},
                    });
                }
            }
        }
    }
}

pub(super) fn cases(env: &Env) -> Vec<Comparison> {
    let mut rows=Vec::new();
    probe_cases(&mut rows);
    let pool:Vec<u8>=(0..512).map(|i| (73*i+17) as u8).collect();
    let data=format!("bytes pool=0x{};",hex::encode(&pool));
    for width in [0usize,1,31,32,33,128,256,512] {
        let value=width as u128;
        let prefix=format!("{data}bytes input=slice(pool,0,callvalue());
            (bool ok,bytes r)=call({IDENTITY},0,input);");
        let later=format!("(bool good,bytes other)=call({IDENTITY},0,bytes(callvalue()));
            if(!good){{revert 'echo';}}");
        rows.push(Comparison {
            name:format!("response/metadata/{width}"),
            source:format!("fn size(bytes b)->uint{{return len(b);}}
                {prefix}bytes a=r;{later}bytes b=a;halt size(b)+uint(ok)+uint(other);"),
            control:format!("{prefix}uint n=len(r);{later}halt n+uint(ok)+uint(other);"),
            value,expected:word(value*2+1),calls:2,revert:false,
        });
        let payment=format!("(bool sent,bytes reply)=call({:#x},0,t.transfer(address,uint256).encode(caller(),1));
            if(!sent||!t.transfer(address,uint256).decode(reply)){{revert 'payment';}}",env.asset);
        for revert in [false,true] {
            let exit=if revert {"revert"} else {"halt"};
            let forward=|save:&str,payload:&str| format!("import t from 'Asset.json';
                {prefix}{save}{payment}
                if(!ok||len({payload})!=callvalue()){{revert 'size';}}
                (bool done,bytes out)=call({IDENTITY},0,{payload});
                if(!done){{revert 'forward';}}{exit} out;");
            rows.push(Comparison {
                name:format!("response/forward/{exit}/{width}"),
                source:forward("bytes a=r;bytes b=a;","b"),control:forward("","r"),
                value,expected:framed(&pool[..width]),calls:3,revert,
            });
        }
        let digest=Keccak256::digest(&pool[..width]).to_vec();
        let slice="slice(pool,0,callvalue()%1024)";
        rows.push(Comparison {
            name:format!("digest/hash_only/{width}"),
            source:format!("{data}halt uint(keccak({slice}));"),
            control:format!("{data}bytes saved={slice};uint h=uint(keccak(saved));
                if(callvalue()>=1024){{halt saved;}}halt h;"),
            value,expected:digest.clone(),calls:0,revert:false,
        });
        rows.push(Comparison {
            name:format!("digest/wrap/{width}"),
            source:format!("{data}halt bytes(uint(keccak({slice})));"),
            control:format!("{data}halt keccak({slice});"),
            value,expected:framed(&digest),calls:0,revert:false,
        });
        for split in [0,width/2,width].into_iter().collect::<std::collections::BTreeSet<_>>() {
            let encoded=(width*1024+split) as u128;
            let prefix=format!("{data}uint n=callvalue()/1024;uint k=callvalue()%1024;");
            rows.push(Comparison {
                name:format!("digest/chunks/{width}/{split}"),
                source:format!("{prefix}halt uint(keccak(concat(slice(pool,0,k),slice(pool,k,n-k))));"),
                control:format!("{prefix}halt uint(keccak(slice(pool,0,n)));"),
                value:encoded,expected:digest.clone(),calls:0,revert:false,
            });
        }
    }
    for width in [0usize,1,31,32,33,128,505,506,513] {
        let revert=width>505;
        rows.push(Comparison {
            name:format!("digest/nested/{width}"),
            source:format!("{data}halt uint(keccak(slice(slice(pool,0,callvalue()+7),7,callvalue())));"),
            control:format!("{data}halt uint(keccak(slice(pool,7,callvalue())));"),
            value:width as u128,expected:if revert {vec![]} else {Keccak256::digest(&pool[7..7+width]).to_vec()},
            calls:0,revert,
        });
    }
    for n in [0u128,1,2] {
        let call=format!("(bool ok,bytes r)=call({IDENTITY},0,bytes(callvalue()));
            (bool next,bytes ignored)=call({IDENTITY},0,'next');if(!ok||!next){{revert 'call';}}");
        rows.push(Comparison {
            name:format!("response/boolean/{n}"),
            source:format!("fn decodeFlag(bytes x)->bool{{return (bool).decode(x);}}
                {call}bytes a=r;bool flag=decodeFlag(a);halt len(r)+uint(flag);"),
            control:format!("{call}bool flag=(bool).decode(r);halt len(r)+uint(flag);"),
            value:n,expected:if n>1 {vec![]} else {word(32+n)},calls:2,revert:n>1,
        });
    }
    for sites in [1usize,2,4] {
        for reads in [10usize,11,12,21,22] {
            let expr=std::iter::repeat_n("len(b)",reads).collect::<Vec<_>>().join("+");
            let prefix=format!("{data}bytes b=slice(pool,0,callvalue());uint total=callvalue();");
            for value in [0u128,65,512] {
                rows.push(Comparison {
                    name:format!("helper/dynamic/{reads}/{sites}/{value}"),
                    source:format!("fn score(bytes b)->uint{{return {expr};}}
                        {prefix}{}halt total;","total=total+score(b);".repeat(sites)),
                    control:format!("{prefix}{}halt total;",format!("total=total+({expr});").repeat(sites)),
                    value,expected:word(value*(1+reads*sites) as u128),calls:0,revert:false,
                });
            }
        }
        for steps in [11usize,12,13,19,20,21] {
            let body="x=x+1;".repeat(steps);
            let prefix="uint x=callvalue();uint live=x*3;";
            rows.push(Comparison {
                name:format!("helper/scalar/{steps}/{sites}"),
                source:format!("fn bump(uint x)->uint{{{body}return x;}}
                    {prefix}{}halt x+live;","x=bump(x);".repeat(sites)),
                control:format!("{prefix}{}halt x+live;",body.repeat(sites)),
                value:11,expected:word(44+(steps*sites) as u128),calls:0,revert:false,
            });
        }
    }
    rows
}
