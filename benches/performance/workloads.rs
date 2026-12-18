use super::*;

fn frame(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(),data.to_vec()].concat()
}

pub struct Case {
    pub name: String,
    pub source: String,
    pub value: u128,
    pub hand: Vec<u8>,
    pub native: Vec<u8>,
    pub expected: Vec<u8>,
    pub revert: bool,
    pub calls: usize,
}

impl Case {
    fn new(name: &str, method: &str, value: u128, source: &str, hand: Vec<u8>, expected: Vec<u8>) -> Self {
        Self {
            name: name.into(), source: source.into(), value, hand, expected,
            native: selector(&format!("{method}()")), revert: false, calls: 0,
        }
    }

    fn calls(mut self, n: usize) -> Self {
        self.calls = n;
        self
    }

    fn reverting(mut self) -> Self {
        self.revert = true;
        self
    }
}

pub fn all(e: &Env) -> Vec<Case> {
    let mut cases = vec![
        Case::new("empty","empty",0,"halt;",hand::scalar("empty"),vec![]),
        Case::new("identity","identity",42,"halt callvalue();",hand::scalar("identity"),word(42)),
        Case::new("divide","divide",7,"halt 1000/callvalue();",hand::scalar("divide"),word(142)),
        Case::new("divide_zero","divide",0,"halt 1000/callvalue();",hand::scalar("divide"),vec![]).reverting(),
    ];
    let affine = "halt callvalue()*3+7;";
    for (name,src) in [
        ("affine",affine),
        ("affine_locals","uint x=callvalue();uint y=x*3;uint z=y+7;halt z;"),
        ("affine_function","fn f(uint x)->uint{return x*3+7;}halt f(callvalue());"),
        ("affine_folded","halt callvalue()*(1+2)+(2**3-1);"),
        ("affine_guarded","uint x=uint(bytes(callvalue()));halt x*3+7;"),
    ] {
        cases.push(Case::new(name,"affine",17,src,hand::scalar("affine"),word(58)));
    }
    for n in [1,4,16] {
        let dead = (0..n).map(|i| format!("fn unused{i}(uint x)->uint{{return x+{i};}}")).collect::<Vec<_>>().join("\n");
        cases.push(Case::new(&format!("unused/{n}"),"affine",17,&format!("{dead}{affine}"),
            hand::scalar("affine"),word(58)));
    }

    for n in [0u128,1,4,16,32] {
        let expected = word(n*(n+1)/2);
        for (name,method,src) in [
            ("sum","sum","uint i=callvalue();uint s=0;while{if(i==0){break;}s=s+i;i=i-1;}halt s;"),
            ("sum_calls","sum","fn add(uint a,uint b)->uint{return a+b;}
                uint i=callvalue();uint s=0;while{if(i==0){break;}s=add(s,i);i=i-1;}halt s;"),
            ("recursive","recursive","fn sum(uint n)->uint{if(n==0){return 0;}return n+sum(n-1);}halt sum(callvalue());"),
        ] {
            cases.push(Case::new(&format!("{name}/{n}"),method,n,src,hand::counted(e,"sum"),expected.clone()));
        }
        let (mut a,mut b) = (0,1);
        for _ in 0..n { (a,b) = (b,a+b); }
        cases.push(Case::new(&format!("fibonacci/{n}"),"fibonacci",n,
            "uint a=0;uint b=1;uint n=callvalue();while{if(n==0){break;}
             uint next=a+b;a=b;b=next;n=n-1;}halt a;",hand::counted(e,"fibonacci"),word(a)));
        let packed: Vec<_> = (0..n).flat_map(word).collect();
        cases.push(Case::new(&format!("append_words/{n}"),"appendWords",n,
            "bytes data=0x;uint i=0;while{if(i==callvalue()){break;}data=concat(data,bytes(i));i=i+1;}
             halt uint(keccak(data));",hand::words(false),Keccak256::digest(&packed).to_vec()));
        let list = Token::Array((0..n).map(num).collect());
        let hash = Keccak256::digest(encode(&[list])).to_vec();
        cases.push(Case::new(&format!("grow/{n}"),"grow",n,
            "uint[] xs=uint[]();uint i=0;while{if(i==callvalue()){break;}push(xs,i);i=i+1;}
             halt uint(keccak((uint256[]).encode(xs)));",hand::words(true),hash.clone()));
        if n>0 {
            let items = (0..n).map(|x| x.to_string()).collect::<Vec<_>>().join(",");
            let zeroes = vec!["0";n as usize].join(",");
            let updates = format!("uint[] xs=[{zeroes}];uint i=0;while{{if(i==callvalue()){{break;}}
                xs[i]=i;i=i+1;}}halt uint(keccak((uint256[]).encode(xs)));");
            cases.push(Case::new(&format!("array_update/{n}"),"grow",n,&updates,hand::words(true),hash.clone()));
            let src = format!("uint[] xs=[{items}];halt uint(keccak((uint256[]).encode(xs)));");
            cases.push(Case::new(&format!("array_literal/{n}"),"grow",n,&src,hand::words(true),hash));
        }
    }

    for size in [0usize,1,31,32,33,256,1024,4096] {
        let data: Vec<_> = (0..size).map(|i| (i*73+19) as u8).collect();
        let decl = format!("bytes b=0x{};",hex::encode(&data));
        let start = size/4;
        for (name,body,value,expected) in [
            ("hashBlob","halt keccak(b);".to_string(),0,frame(&Keccak256::digest(&data))),
            ("middle",format!("halt slice(b,{start},{});",size/2),0,frame(&data[start..start+size/2])),
            ("pair","halt (uint256,bytes).encode(callvalue(),b);".to_string(),37,
                frame(&encode(&[num(37),Token::Bytes(data.clone())]))),
        ] {
            let mut case = Case::new(&format!("{name}/{size}"),name,value,&format!("{decl}{body}"),
                hand::blob(name,&data),expected);
            case.native = abi(&format!("{name}(bytes)"),&[Token::Bytes(data.clone())]);
            cases.push(case);
        }
    }
    cases.extend(finance(e));
    cases
}

fn finance(e: &Env) -> Vec<Case> {
    let mut cases = Vec::new();
    let imports = format!("import t from 'Asset.json';address token={:#x};",e.asset);
    let read = "(bool ok,bytes ret)=call(token,0,t.balanceOf(address).encode(self()));
        if(!ok){revert;}uint owned=t.balanceOf(address).decode(ret);";
    for n in [1,2,4,8,16] {
        let src = format!("{imports}uint i=0;uint total=0;while{{if(i==callvalue()){{break;}}
            {read}total=total+owned;i=i+1;}}halt total;");
        cases.push(Case::new(&format!("reads/{n}"),"reads",n,&src,hand::counted(e,"reads"),
            word(n*FUNDS)).calls(n as usize));
    }
    for method in ["transfer","half","rollback"] {
        let mut src = imports.clone();
        if method=="half" { src.push_str(read); }
        let amount = if method=="half" {"owned/2"} else {"callvalue()"};
        src.push_str(&format!("(bool sent,bytes reply)=call(token,0,t.transfer(address,uint256).encode(caller(),{amount}));
            if(!sent){{revert;}}"));
        let rollback = method=="rollback";
        src.push_str(if rollback {"revert;"} else {"halt uint(reply);"});
        let case = Case::new(method,method,if method=="half" {0} else {1000},&src,hand::payment(e,method),
            if rollback {vec![]} else {word(1)}).calls(if method=="half" {2} else {1});
        cases.push(if rollback {case.reverting()} else {case});
    }
    let prefix = format!("import r from 'Router.json';{imports}address router={:#x};address output={:#x};
        (bool ok,bytes ret)=call(token,0,t.approve(address,uint256).encode(router,callvalue()));
        if(!ok || !t.approve(address,uint256).decode(ret)){{revert;}}",e.router,e.out);
    let v2 = "address[] path=[token,output];
        (bool quoted,bytes data)=call(router,0,r.getAmountsOut(uint256,address[]).encode(callvalue(),path));
        if(!quoted){revert;}uint[] q=r.getAmountsOut(uint256,address[]).decode(data);
        bytes order=r.swapExactTokensForTokens(uint256,uint256,address[],address,uint256)
            .encode(callvalue(),q[1],path,caller(),4000000000);
        (bool paid,bytes reply)=call(router,0,order);if(!paid){revert;}
        uint[] values=r.swapExactTokensForTokens(uint256,uint256,address[],address,uint256).decode(reply);
        halt values[1];";
    let n = 1000;
    let out = n*997*RESERVE_OUT/(RESERVE_IN*1000+n*997);
    cases.push(Case::new("swap_v2","v2",n,&format!("{prefix}{v2}"),hand::v2(e),word(out)).calls(3));
    let v3 = "struct Params {address a;address b;uint fee;address who;uint expiry;uint n;uint min;uint limit;}
        Params p=Params(token,output,3000,caller(),4000000000,callvalue(),1,0);
        bytes order=r.exactInputSingle((address,address,uint24,address,uint256,uint256,uint256,uint160)).encode(p);
        (bool paid,bytes reply)=call(router,0,order);if(!paid){revert;}
        halt uint(reply);";
    cases.push(Case::new("swap_v3","v3",n,&format!("{prefix}{v3}"),hand::v3(e),word(997)).calls(2));
    for n in [1u32,2,4,8] {
        let src = format!("import b from 'Book.json';{imports}
            struct Order {{address maker;uint amount;bytes memo;}}
            Order[] orders=Order[]();uint i=0;while{{if(i==callvalue()){{break;}}
                {read}push(orders,Order(self(),owned,0x));i=i+1;}}
            (bool done,bytes raw)=call({:#x},0,b.submitBatch(Order[]).encode(orders));
            if(!done){{revert;}}halt uint(raw);",e.book);
        let order = Token::Tuple(vec![address(e.executor),num(FUNDS),Token::Bytes(vec![])]);
        let digest = Keccak256::digest(encode(&[Token::Array(vec![order;n as usize])])).to_vec();
        cases.push(Case::new(&format!("batch/{n}"),"batch",n.into(),&src,hand::batch(e,n),digest).calls(n as usize+1));
    }
    cases
}
