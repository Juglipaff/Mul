use super::*;

cases! {
    earlier_arguments_survive_nested_calls: "fn inc(uint n)->uint{return n+1;}
        fn pack(uint a,uint b,uint c)->uint{return a*100+b*10+c;}
        halt pack(inc(1),inc(inc(2)),inc(inc(inc(3))));", 0 => Returned(word(246));
    tuple_results_survive_next_call: "fn f(uint n)->(uint a,uint b){return (n+1,n*2);}
        (uint a,uint b)=f(3);(uint c,uint d)=f(a+b);halt a*1000000+b*10000+c*100+d;", 0 => Returned(word(4061120));
    tuple_return_evaluation_order: &counter("fn pair()->(uint a,uint b){return (tick(),tick());}
        (uint a,uint b)=pair();pair();halt a*100+b*10+tick();"), 0 => Returned(word(125));
    unused_results_keep_effects: &counter("uint x=tick();tick();tick();halt x*10+tick();"), 0 => Returned(word(14));
    void_return_restores_caller: &counter("fn visit(uint x){if(x>0){tick();return;}tick();tick();}
        uint x=tick();visit(x);visit(0);halt x*10+tick();"), 0 => Returned(word(15));
    mixed_tuple_and_discarded_results: "fn f(uint n)->(bytes x,bool b,address a){return (bytes(n),n>2,caller());}
        (bytes data,bool ok,address who)=f(4);f(0);halt uint(data)+10*uint(ok)+100*uint(who==caller());", 0 => Returned(word(114));
    dynamic_result_survives_sibling: "fn f(bytes x)->bytes{bytes y=concat(x,'!');return y;}
        halt concat(f('abc'),f(f('d')));", 0 => Returned(bytes(b"abc!d!!"));
    call_by_value: "fn change(uint[] xs)->uint{xs[0]=xs[0]+1;push(xs,xs[0]);return xs[2];}
        uint[] a=[7,9];uint n=change(a);halt a[0]*100+len(a)*10+n;", 0 => Returned(word(728));
    recursive_left_operand: "fn f(uint n)->uint{if(n==0){return 1;}uint k=uint(bytes(n+1));return k*f(n-1);}
        uint saved=callvalue()+3;halt saved+f(callvalue());", 6 => Returned(word(5049));
    recursive_sibling_results: "fn fib(uint n)->uint{if(n<2){return n;}return fib(n-1)+fib(n-2);}halt fib(callvalue());", 7 => Returned(word(13));
    mutual_frames: "fn a(uint n)->uint{if(n==0){return 1;}uint x=n*2;return b(n-1)+x;}
        fn b(uint n)->uint{if(n==0){return 2;}uint y=n*3;return a(n-1)+y;}halt a(4);", 0 => Returned(word(25));
    dynamic_recursion: "fn f(bytes b,uint n)->bytes{if(n==0){return b;}bytes old=b;
        bytes child=f(concat(b,'x'),n-1);return concat(child,old);}halt f('a',3);", 0 => Returned(bytes(b"axxxaxxaxa"));
    recursive_nonlocal_revert: "fn f(uint n)->uint{bytes saved=bytes(n);if(n==1){revert saved;}return n+f(n-1);}halt 10+f(5);", 0 => Reverted(bytes(&word(1)));
    recursive_nonlocal_halt: "fn f(uint n)->uint{if(n==1){halt bytes(n);}return n+f(n-1);}revert f(4);", 0 => Returned(bytes(&word(1)));
    branch_call_count: &counter("uint x=tick();bool b=(x==1 || tick()>1) && tick()==2;halt x*100+uint(b)*10+tick();"), 0 => Returned(word(113));
    nested_index_before_rhs: &counter("uint[][] x=[[7,8],[9,10]];x[tick()-1][tick()-1]=tick()*10+tick();
        halt x[0][1]*10+tick();"), 0 => Returned(word(345));
    indexed_push: &counter("uint[][] a=[[7],[8]];push(a[tick()-1],tick()+a[1][0]);halt a[0][1]*10+tick();"), 0 => Returned(word(103));
    tuple_decode_survives_encode: "bytes b=(uint256,bytes,bool).encode(callvalue(),'abc',true);
        (uint n,bytes data,bool flag)=(uint256,bytes,bool).decode(b);
        bytes other=(bytes,uint256).encode(data,n+1);if(!flag){revert;}halt other;", 9 =>
        Returned(bytes(&encode(&[Token::Bytes(b"abc".to_vec()),num(10)])));
    nested_abi_arrays: "uint[] xs=[2,5,7];bytes b=(uint256[],bytes).encode(xs,'tag');
        (uint[] ys,bytes tag)=(uint256[],bytes).decode(b);ys[1]=xs[0]+len(tag);push(ys,xs[2]);
        halt (bytes,uint256[],uint256).encode(tag,ys,len(xs));", 0 =>
        Returned(bytes(&encode(&[Token::Bytes(b"tag".to_vec()),Token::Array(vec![num(2),num(5),num(7),num(7)]),num(3)])));
    two_external_payloads: &format!("(bool a,bytes x)=call({},0,'abc');(bool b,bytes y)=call({},0,'xyz');
        if(!a || b){{revert;}}halt concat(x,y);",literal(&runtime::ECHO),literal(&runtime::FAIL)), 0 => Returned(bytes(b"abcxyz"));
    old_return_data_after_new_call: &format!("(bool ok,bytes old)=call({},0,bytes(callvalue()));
        call({},0,'other');if(!ok){{revert;}}halt uint(old)+callvalue();",literal(&runtime::ECHO),literal(&runtime::ECHO)), 7 => Returned(word(14));
    creation_status_and_address: &format!("(bool ok,address a)=create(callvalue(),0x60015ff3);
        call({},0,bytes(a));if(!ok){{revert;}}halt balance(a)+extcodesize(a);",literal(&runtime::ECHO)), 8 => Returned(word(9));
    hash_survives_second_hash: "bytes a=keccak('abc');bytes b=keccak('def');halt concat(a,b);", 0 =>
        Returned(bytes(&[Keccak256::digest(b"abc").to_vec(),Keccak256::digest(b"def").to_vec()].concat()));
}

#[test]
fn guards_revert_even_when_results_are_discarded_or_overwritten() {
    for body in [
        "uint[] a=[1];x=a[callvalue()];",
        "bytes b='abc';x=uint(b);",
        "uint[] a=uint[]();pop(a);",
        "slice('abc',callvalue(),3);",
        "bytes b=(uint8).encode(x+255);",
        "bool ok=(bool).decode(bytes(x+1));",
        "bytes b=concat((bytes).encode('abc'),0x00);bytes d=(bytes).decode(b);",
        "x=9/(x-1);",
    ] {
        check(&format!("uint x=callvalue();{body}x=0;halt x;"),1,Reverted(vec![]));
    }
}

#[test]
fn prior_valid_decode_does_not_supply_missing_or_aliased_tail_data() {
    let valid = encode(&[Token::Bytes(vec![1,2]),Token::Bytes(vec![3])]);
    let mut alias = valid.clone();
    alias[32..64].copy_from_slice(&word(64));
    let mut padding = valid.clone();
    *padding.last_mut().unwrap() = 1;
    let mut huge = valid.clone();
    huge[64..96].fill(255);
    let mut trailing = valid.clone();
    trailing.extend(word(0));
    for invalid in [alias,padding,huge,trailing,valid[..valid.len()-32].to_vec()] {
        let source = format!("(bytes a,bytes b)=(bytes,bytes).decode({});
            (bytes c,bytes d)=(bytes,bytes).decode({});
            halt concat(concat(a,c),concat(b,d));",literal(&valid),literal(&invalid));
        check(&source,0,Reverted(vec![]));
    }
}

#[test]
fn recursive_serializer_resumes_at_next_sibling_with_parent_fields_intact() {
    fn node(n: u128, children: &[Vec<u8>]) -> Vec<u8> {
        let mut data = word(n);
        data.extend((children.len() as u32).to_le_bytes());
        data.extend(children.concat());
        data.push((n%2==1) as u8);
        bytes(&data)
    }
    let source = "struct Tree {uint n;Tree[] kids;bool flag;}
        Tree leaf=Tree(3,Tree[](),true);
        Tree branch=Tree(2,[leaf],false);
        Tree root=Tree(callvalue(),[branch,leaf],true);
        {bytes scratch=bytes(root.n);if(uint(scratch)!=1){revert;}}
        halt root;";
    let leaf = node(3,&[]);
    let branch = node(2,std::slice::from_ref(&leaf));
    check(source,1,Returned(node(1,&[branch,leaf])));
}

#[test]
fn many_pending_function_arguments_survive_later_nested_calls() {
    for n in [2usize,8,17,32] {
        let join = |parts: Vec<String>| parts.join(",");
        let params = join((0..n).map(|i| format!("uint p{i}")).collect());
        let args = join((0..n).map(|i| format!("inc(inc(callvalue()+{i}))")).collect());
        let terms = (0..n).rev().map(|i| format!("p{i}*{}",i+1)).collect::<Vec<_>>().join("+");
        let source = format!("fn inc(uint x)->uint{{return x+1;}}
            fn weighted({params})->uint{{return {terms};}}halt weighted({args});");
        let expected = (0..n as u128).map(|i| (i+7)*(i+1)).sum();
        check(&source,5,Returned(word(expected)));
    }
}

#[test]
fn live_subexpressions_keep_order_inside_abi_arguments() {
    let source = counter("halt (uint256,bytes,uint256,bool).encode(
        tick()*10+tick(),concat(bytes(tick()),bytes(tick())),tick()+tick(),tick()==7);");
    let payload = Token::Bytes([word(3),word(4)].concat());
    check(&source,0,Returned(bytes(&encode(&[num(12),payload,num(11),Token::Bool(true)]))));
}
