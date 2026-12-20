#[allow(dead_code)]
#[path = "common/performance.rs"]
mod perf;

#[path = "common/runtime.rs"]
mod runtime;
#[path = "common/analysis.rs"]
mod support;

use runtime::{execute, Outcome, Outcome::{Returned, Reverted}};
use support::{checked, literal, word};

fn compile(source: &str) -> Vec<u8> {
    mulc::compile(source).unwrap_or_else(|e| panic!("rejected {source}: {e:#}"))
}

fn run(source: &str, value: u128, expected: Outcome) {
    let src = source.replace("$echo", &literal(&runtime::ECHO))
        .replace("$fail", &literal(&runtime::FAIL))
        .replace("$counter", &literal(&runtime::COUNTER));
    assert_eq!(execute(&compile(&src), value), expected, "{source} with callvalue={value}");
}

fn bytes(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(), data.to_vec()].concat()
}

fn blobs(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = (items.len() as u32).to_le_bytes().to_vec();
    for item in items {
        out.extend(bytes(item));
    }
    out
}

fn blob(data: &[u8]) -> String {
    if data.len() == 20 {
        format!("slice({}00,0,20)", literal(data))
    } else {
        literal(data)
    }
}

fn pattern(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 73 + 19) as u8).collect()
}

mod record_tail {
    use super::*;
    use ethabi::{Token, encode, ethereum_types::U256};
    use proptest::prelude::*;

    type Row = (U256, Vec<u8>);

    fn wire(rows: &[Row]) -> Vec<u8> {
        encode(&[Token::Array(rows.iter().map(|(amount,memo)| Token::Tuple(vec![
            Token::Address(runtime::USER.into()), Token::Uint(*amount), Token::Bytes(memo.clone()),
        ])).collect())])
    }

    fn source(raw: &[u8], pop: bool) -> String {
        let (index, edit, trim) = if pop {
            ("len(rows)-1", "pop(rows);", "")
        } else {
            ("len(rows)-1-i", "", "rows=slice(rows,0,len(rows)-i);")
        };
        format!("struct Row {{address owner;uint amount;bytes memo;}}
            struct Result {{Row[] before;Row[] after;}}
            (bool ok,bytes reply)=call({},0,{});if(!ok){{revert 'echo';}}
            Row[] rows=(Row[]).decode(reply);Row[] snapshot=rows;
            uint total=0;uint i=0;
            while{{if(i==callvalue()){{break;}}total=total+rows[{index}].amount;{edit}i=i+1;}}
            {trim}push(rows,Row(self(),total,bytes(i)));halt Result(snapshot,rows);",
            literal(&runtime::ECHO),literal(raw))
    }

    fn expected(rows: &[Row], removed: usize, kept: usize, seed: u32) -> Outcome {
        let row = |owner: [u8;20], amount: U256, memo: &[u8]| {
            let mut word = [0;32];
            amount.to_big_endian(&mut word);
            bytes(&[owner.to_vec(),word.to_vec(),bytes(memo)].concat())
        };
        let initial = rows.iter().map(|(n,b)| row(runtime::USER,*n,b)).collect::<Vec<_>>();
        let sum = rows[rows.len()-removed..].iter()
            .fold(U256::from(seed), |sum,(n,_)| sum.overflowing_add(*n).0);
        let mut changed = initial[..kept].to_vec();
        changed.push(row(runtime::VM,sum,&word(removed as u128)));
        let table = |items: Vec<Vec<u8>>| [(items.len() as u32).to_le_bytes().to_vec(),items.concat()].concat();
        Returned(bytes(&[table(initial),table(changed)].concat()))
    }

    #[test]
    fn removal_preserves_snapshot_and_wraps_the_unsigned_sum() {
        let input = [(U256::from(13),pattern(33)),(U256::from(2),pattern(32)),(U256::MAX,vec![])];
        for pop in [false,true] {
            for rows in [&input[..],&input[..0]] {
                let code = compile(&source(&wire(rows),pop));
                for n in 0..=rows.len() {
                    assert_eq!(execute(&code,n as u128),expected(rows,n,rows.len()-n,0));
                }
                for n in [rows.len() as u128 + 1,(1u128<<96)+1,u128::MAX] {
                    assert_eq!(execute(&code,n),Reverted(vec![]));
                }
            }
        }
    }

    #[test]
    fn invalid_padding_is_rejected_even_for_discarded_records() {
        let mut data = wire(&[(U256::from(9),pattern(1))]);
        *data.last_mut().unwrap() = 1;
        for pop in [false,true] {
            let code = compile(&source(&data,pop));
            for n in [0,1] { assert_eq!(execute(&code,n),Reverted(vec![])); }
        }
    }

    #[test]
    fn independent_slice_length_and_initial_sum_are_observable() {
        let rows = [(U256::from(3),pattern(1)),(U256::from(11),pattern(64))];
        let program = source(&wire(&rows),false)
            .replace("total=0", "total=7").replace("0,len(rows)-i", "0,len(rows)");
        run(&program,1,expected(&rows,1,2,7));
    }

    #[test]
    fn limits_reading_the_live_table_counter_or_sum_are_recomputed() {
        let rows = [(3u32,1),(11,64),(0,32),(1,0)].map(|(n,w)| (U256::from(n),pattern(w)));
        let program = source(&wire(&rows),true).replace("total=0","total=1");
        for limit in ["len(rows)","(i+1)/2+1","total"] {
            run(&program.replace("callvalue()",limit),0,expected(&rows,2,2,1));
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 20, failure_persistence: None, ..Default::default() })]

        #[test]
        fn pop_and_slice_produce_the_same_native_rows(
            input in prop::collection::vec((any::<[u8;32]>(),prop::collection::vec(any::<u8>(),0..69)),0..9),
            pick in 0usize..64
        ) {
            let rows = input.into_iter().map(|(n,b)| (U256::from_big_endian(&n),b)).collect::<Vec<_>>();
            let n = pick % (rows.len()+1);
            let result = expected(&rows,n,rows.len()-n,0);
            for pop in [false,true] {
                let code = compile(&source(&wire(&rows),pop));
                prop_assert_eq!(&execute(&code,n as u128),&result);
            }
        }
    }
}

mod retained_rows {
    use super::*;
    use proptest::prelude::*;
    use sha3::{Digest, Keccak256};

    const POOL: usize = 288;

    fn source(period: usize, step: usize, suffix: &[u8], skip: bool, before: bool) -> String {
        let edit = format!("other=xs[i%2];other.memo=concat(other.memo,{});",literal(suffix));
        let branch = if skip { format!("if(i%{period}==0){{continue;}}{edit}") }
            else { format!("if(i%{period}!=0){{{edit}}}") };
        let write = format!("xs[i%2]=Row(self(),i,slice(scratch,32,(i*{step})%(width+1)));");
        let save = "if(i==pick){saved=xs;}";
        let update = if before { format!("{save}{write}") } else { format!("{write}{save}") };
        format!("struct Row {{address maker;uint id;bytes memo;}}
            struct Result {{Row[] current;Row[] saved;Row other;bytes digest;}}
            bytes pool={};uint n=callvalue() & 255;uint pick=(callvalue() >> 8) & 255;
            uint width=callvalue() >> 16;Row[] xs=[Row(self(),0,0x),Row(self(),0,0x)];
            Row[] saved=xs;Row other=xs[0];bytes digest=0x;uint i=0;
            while{{if(i==n){{break;}}i=i+1;
                bytes scratch=concat(bytes(i),slice(pool,0,width));
                digest=keccak(concat(digest,scratch));
                {update}{branch}
            }}halt Result(xs,saved,other,digest);",literal(&pattern(POOL)))
    }

    fn expected(n: usize, pick: usize, width: usize, period: usize, step: usize, suffix: &[u8]) -> Outcome {
        if n > 0 && width > POOL { return Reverted(vec![]); }
        let row = |i: usize, memo: &[u8]| {
            bytes(&[runtime::VM.to_vec(),word(i as u128),bytes(memo)].concat())
        };
        let pool = pattern(POOL);
        let mut live = vec![row(0,&[]);2];
        let mut saved = live.clone();
        let mut other = live[0].clone();
        let mut digest = Vec::new();
        for i in 1..=n {
            digest = Keccak256::new().chain_update(digest).chain_update(word(i as u128))
                .chain_update(&pool[..width]).finalize().to_vec();
            let memo = &pool[..(i*step)%(width+1)];
            live[i%2] = row(i,memo);
            if i == pick { saved = live.clone(); }
            if i%period != 0 { other = row(i,&[memo,suffix].concat()); }
        }
        let table = |rows: Vec<Vec<u8>>| [2u32.to_le_bytes().to_vec(),rows.concat()].concat();
        Returned(bytes(&[table(live),table(saved),other,bytes(&digest)].concat()))
    }

    fn input(n: usize, pick: usize, width: usize) -> u128 {
        n as u128 | (pick as u128)<<8 | (width as u128)<<16
    }

    #[test]
    fn snapshots_and_detached_memos_keep_the_exact_generation() {
        for skip in [true,false] {
            let program = compile(&source(3,17,&[255],skip,false));
            for (n,pick,width) in [(0,0,POOL+1),(1,1,0),(2,1,1),(3,3,31),(4,2,32),(5,0,33),
                (6,1,255),(7,8,256),(8,3,POOL),(9,9,POOL+1),(16,15,129),(255,255,1)] {
                assert_eq!(execute(&program,input(n,pick,width)),expected(n,pick,width,3,17,&[255]),
                    "n={n} pick={pick} width={width} skip={skip}");
            }
            assert_eq!(execute(&program,u128::MAX),Reverted(vec![]));
        }
    }

    #[test]
    fn snapshot_taken_before_the_write_excludes_that_iteration() {
        let program = compile(&source(3,17,&[255],true,true));
        for pick in [1,2,3,7,8] {
            assert_eq!(execute(&program,input(8,pick,35)),expected(8,pick-1,35,3,17,&[255]));
        }
    }

    #[test]
    fn last_detached_row_obeys_the_filter_at_counter_boundaries() {
        for (period,n,pick) in [(1,4,2),(2,8,0),(2,7,1),(255,255,254),(256,255,255)] {
            let program = compile(&source(period,17,&[255],true,false));
            assert_eq!(execute(&program,input(n,pick,31)),expected(n,pick,31,period,17,&[255]),
                "period={period} n={n} pick={pick}");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 24, failure_persistence: None, ..Default::default() })]

        #[test]
        fn continued_and_guarded_updates_preserve_all_roots_and_hash_every_chunk(
            n in 0usize..=16, pick in 0usize..=18, width in 0usize..=POOL+1,
            period in prop::sample::select(vec![2usize,3,4,7,255,257]), step in 1usize..=64,
            suffix in prop::collection::vec(any::<u8>(),1..=5),
        ) {
            let model = expected(n,pick,width,period,step,&suffix);
            for skip in [false,true] {
                let program = compile(&source(period,step,&suffix,skip,false));
                prop_assert_eq!(&execute(&program,input(n,pick,width)),&model);
            }
        }
    }
}

mod behavior {
    use super::*;
    use sha3::{Digest, Keccak256};

    macro_rules! cases {
        ($($name:ident: $src:literal, $value:expr => $result:expr;)+) => {$(
            #[test]
            fn $name() {
                run($src, $value, $result);
            }
        )+};
    }

    cases! {
        old_and_new_bindings_live_across_scopes: "bytes x=bytes(callvalue());bytes saved=x;
        {bytes t=concat(x,'a');x=slice(t,1,32);}
        {bytes t=concat(x,'b');x=slice(t,1,32);}
        halt concat(saved,x);", 17 => Returned(bytes(&[word(17),word(17)[2..].to_vec(),b"ab".to_vec()].concat()));
        retained_interior_slice: "bytes a='left';bytes mid=0x;bytes z='right';
        {bytes tmp=concat(a,z);mid=slice(tmp,2,4);}
        z=concat(z,'!');halt concat(a,concat(mid,z));", 0 => Returned(bytes(b"leftftriright!"));
        overlapping_lifetimes: "bytes b='abcdef';bytes x=slice(b,1,4);bytes y=slice(b,2,4);
        b=concat(y,x);halt concat(x,concat(b,y));", 0 => Returned(bytes(b"bcdecdefbcdecdef"));
        nested_array_snapshot: "bytes[][] a=[['a'],['b']];bytes[][] saved=a;
        {bytes t=concat(a[0][0],a[1][0]);push(a[0],t);a[1][0]=concat(t,'!');}
        halt concat(saved[0],concat(a[0],a[1]));", 0 =>
            Returned(blobs(&[b"a".to_vec(),b"a".to_vec(),b"ab".to_vec(),b"ab!".to_vec()]));
        struct_escape: "struct Row {bytes key;bytes[] data;}Row r=Row('k',['a']);Row before=r;
        {bytes x=concat(r.key,r.data[0]);r=Row(x,[r.key,x]);}
        r.data[0]='b';halt concat(before.data,concat(r.data,[r.key]));", 0 =>
            Returned(blobs(&[b"a".to_vec(),b"b".to_vec(),b"ka".to_vec(),b"ka".to_vec()]));
        array_of_views_keeps_all_generations: "bytes[] a=bytes[]();uint i=0;
        while{if(i==callvalue()){break;}bytes b=concat('!',bytes(i));push(a,slice(b,1,32));i=i+1;}
        halt a;", 6 => Returned(blobs(&(0..6).map(word).collect::<Vec<_>>()));
        tuple_alias_detaches: "fn pair(bytes[] v)->(bytes[] p,bytes[] q){push(v,'z');return (v,v);}
        bytes[] xs=['x'];(bytes[] a,bytes[] b)=pair(xs);a[0]='a';b[1]='b';halt concat(xs,concat(a,b));", 0 =>
            Returned(blobs(&[b"x".to_vec(),b"a".to_vec(),b"z".to_vec(),b"x".to_vec(),b"b".to_vec()]));
        return_escapes_branch: "fn pick(bytes b,uint n)->bytes{
        if(n==0){bytes x=concat(b,'a');return slice(x,1,2);}return concat(b,'b');}
        bytes x=pick('xy',0);bytes y=pick('xy',1);halt concat(x,y);", 0 => Returned(bytes(b"yaxyb"));
        recursive_live_parent: "fn f(uint n)->bytes{if(n==0){return 'z';}
        bytes saved=bytes(n);bytes child=f(n-1);return concat(child,saved);}
        halt f(3);", 0 => Returned(bytes(&[vec![122],word(1),word(2),word(3)].concat()));
        carry_across_continue_and_break: "bytes out='x';uint i=0;while{
        bytes t=concat(out,bytes(i));i=i+1;if(i==4){out=t;break;}
        if(i%2==1){out=t;continue;}out=slice(t,0,1);}halt out;", 0 =>
            Returned(bytes(&[vec![120],word(2),word(3)].concat()));
        inner_break_preserves_outer_temporary: "uint i=0;bytes x=0x;while{if(i==3){break;}
        bytes a=bytes(i);uint j=0;while{bytes t=concat(a,bytes(j));if(j==2){x=t;break;}j=j+1;}
        x=concat(x,a);i=i+1;}halt x;", 0 => Returned(bytes(&[word(2),word(2),word(2)].concat()));
        old_and_new_hash_inputs: "bytes first=keccak('a');bytes next=keccak(concat(first,'b'));
        halt concat(next,first);", 0 => {
                let a=Keccak256::digest(b"a").to_vec();
                let b=Keccak256::digest([a.clone(),vec![98]].concat()).to_vec();
                Returned(bytes(&[b,a].concat()))
            };
        caller_keeps_first_argument: "fn join(bytes a,bytes b)->bytes{return concat(a,b);}
        halt join(concat('L',bytes(callvalue())),concat(bytes(callvalue()+1),'R'));", 7 =>
            Returned(bytes(&[vec![76],word(7),word(8),vec![82]].concat()));
        retained_reply_across_success_and_failure: "(bool ok,bytes first)=call($echo,0,'saved');
        (bool failed,bytes reason)=call($fail,0,concat(first,'!'));
        (bool finalOk,bytes last)=call($echo,0,'new');if(!ok||failed||!finalOk){revert;}
        halt concat(first,concat(reason,last));", 0 => Returned(bytes(b"savedsaved!new"));
        counter_call_order: "bytes saved=0x;uint i=0;uint total=0;
        while{if(i==5){break;}(bool ok,bytes data)=call($counter,0,bytes(i));if(!ok){revert;}
        if(i==1){saved=data;}total=total*10+uint(data);i=i+1;}halt total*10+uint(saved);", 0 =>
            Returned(word(123452));
        short_circuit_skips_effect: "fn tick()->bytes{(bool ok,bytes x)=call($counter,0,0x);return x;}
        bytes a=tick();if(uint(a)==1||uint(tick())==2){halt concat(a,tick());}revert;", 0 =>
            Returned(bytes(&[word(1),word(2)].concat()));
        empty_after_dirty_storage: "bytes b='start';uint i=0;while{if(i==4){break;}
        bytes tmp=concat(b,bytes(i));b=slice(tmp,len(tmp),0);i=i+1;}halt b;", 0 => Returned(bytes(&[]));
        revert_escapes_nested_scope: "bytes why='bad';{bytes b=concat(why,bytes(callvalue()));
        {bytes x=concat(b,'!');revert x;}}", 9 => Reverted(bytes(&[b"bad".to_vec(),word(9),vec![33]].concat()));
        late_width_failure: "uint i=0;uint sum=0;while{if(i==5){break;}
        bytes b=slice(bytes(i),0,32-i/4);sum=sum+uint(b);i=i+1;}halt sum;", 0 => Reverted(vec![]);
        late_bounds_failure: "uint i=0;uint total=0;while{if(i==5){break;}
        bytes b=concat('abc',bytes(i));total=total+len(slice(b,i,32));i=i+1;}halt total;", 0 => Reverted(vec![]);
        late_division_failure: "uint i=0;uint total=0;while{if(i==5){break;}
        bytes b=bytes(4-i);total=total+100/uint(b);i=i+1;}halt total;", 0 => Reverted(vec![]);
    }

    #[test]
    fn imported_function_result_outlives_local_storage() {
        let src = "import m from 'part.mul';bytes a=m.take('ab');bytes b=m.take('cd');halt concat(a,b);";
        let lib = "export fn take(bytes b)->bytes{bytes tmp=concat('!',b);return slice(tmp,1,len(b));}";
        let ir = checked(src, &[("part.mul",lib)]);
        let code = mulc::codegen::generate_typed(&ir).unwrap();
        assert_eq!(execute(&code,0), Returned(bytes(b"abcd")));
    }

    #[test]
    fn canonical_padding_stays_zero_after_dirty_payload() {
        for n in [0,1,19,20,31,32,33,63,64,65,255,256,257,1024] {
            let data = pattern(n);
            let src = format!("bytes x={};bytes out=0x;uint i=0;
            while{{if(i==2){{break;}}bytes tmp={};if(i==1){{tmp=x;}}
            out=(bytes,uint256).encode(tmp,i);i=i+1;}}halt out;",blob(&data),blob(&[255;1057]));
            let wire = ethabi::encode(&[ethabi::Token::Bytes(data),ethabi::Token::Uint(1u64.into())]);
            run(&src,0,Returned(bytes(&wire)));
        }
    }

    #[test]
    fn malformed_tail_after_valid_decode_still_reverts() {
        let good = ethabi::encode(&[ethabi::Token::Bytes(vec![7])]);
        for at in [0,31,63,65,95] {
            let mut bad = good.clone();
            bad[at] = 255;
            let src = format!("bytes raw={};uint i=0;uint sum=0;while{{if(i==2){{break;}}
            bytes data=(bytes).decode(raw);sum=sum+len(data);raw={};i=i+1;}}halt sum;",
                blob(&good),blob(&bad));
            run(&src,0,Reverted(vec![]));
        }
    }
}

mod properties {
    use super::*;
    use ethabi::{encode, Token};
    use proptest::prelude::*;
    use sha3::{Digest, Keccak256};
    use std::fmt::Write;

    fn payload() -> impl Strategy<Value = Vec<u8>> {
        prop_oneof![
            prop::sample::select(vec![0usize,1,19,20,21,31,32,33,63,64,65,127,128,129,255,256,257]),
            0usize..193
        ].prop_flat_map(|n| prop::collection::vec(any::<u8>(),n))
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 32, max_shrink_iters: 48, failure_persistence: None, ..Default::default() })]

        #[test]
        fn rotating_snapshots_follow_value_semantics(seed in payload(), ops in prop::collection::vec((0u8..6,any::<u8>()),1..16)) {
            let mut src = format!("bytes a={};bytes b='keep';bytes c=0x;",blob(&seed));
            let (mut a,mut b,mut c) = (seed,b"keep".to_vec(),Vec::new());
            for (op,x) in ops {
                match op {
                    0 => { src.push_str("b=a;"); b=a.clone(); }
                    1 => { src.push_str("c=b;"); c=b.clone(); }
                    2 => {
                        write!(src,"{{bytes t=concat(a,{});a=t;}}",blob(&[x])).unwrap();
                        a.push(x);
                    }
                    3 => {
                        let start = x as usize % (a.len()+1);
                        write!(src,"a=slice(a,{start},{});",a.len()-start).unwrap();
                        a=a[start..].to_vec();
                    }
                    4 => {
                        src.push_str("{bytes tmp=keccak(a);a=b;b=tmp;}");
                        let digest=Keccak256::digest(&a).to_vec();
                        a=b;
                        b=digest;
                    }
                    _ => { src.push_str("{bytes tmp=a;a=c;c=tmp;}"); std::mem::swap(&mut a,&mut c); }
                }
            }
            src.push_str("bytes[] values=[a,b,c];halt values;");
            run(&src,0,Returned(blobs(&[a,b,c])));
        }

        #[test]
        fn loop_keeps_selected_generations(seed in payload(), rounds in 1u128..12, pick in 0u128..12) {
            let chosen=pick%rounds;
            let src=format!("bytes seed={};bytes first=0x;bytes last=0x;uint i=0;
            while{{if(i==callvalue()){{break;}}bytes t=concat(seed,bytes(i));
            if(i=={chosen}){{first=t;}}last=t;i=i+1;}}bytes[] result=[seed,first,last];halt result;",blob(&seed));
            let item=|i| [seed.clone(),word(i)].concat();
            run(&src,rounds,Returned(blobs(&[seed.clone(),item(chosen),item(rounds-1)])));
        }

        #[test]
        fn temporary_encoding_matches_independent_wire_format(a in payload(), b in payload(), n in any::<u64>()) {
            let src=format!("bytes a={};bytes b={};bytes wire=(bytes,uint256,bytes).encode(a,callvalue(),b);
            bytes changed=concat(b,a);(bytes x,uint k,bytes y)=(bytes,uint256,bytes).decode(wire);
            bytes[] result=[wire,y,changed,bytes(k),x];halt result;",blob(&a),blob(&b));
            let wire=encode(&[Token::Bytes(a.clone()),Token::Uint(n.into()),Token::Bytes(b.clone())]);
            let changed=[b.clone(),a.clone()].concat();
            run(&src,n.into(),Returned(blobs(&[wire,b,changed,word(n.into()),a])));
        }

        #[test]
        fn independent_rolling_hash(seed in payload(), n in 0u128..13) {
            let src=format!("bytes h={};uint i=0;while{{if(i==callvalue()){{break;}}
            h=keccak(concat(h,bytes(i)));i=i+1;}}halt h;",blob(&seed));
            let mut digest=seed;
            for i in 0..n {
                digest=Keccak256::digest([digest,word(i)].concat()).to_vec();
            }
            run(&src,n,Returned(bytes(&digest)));
        }

        #[test]
        fn overlap_after_slice_and_reallocation(a in payload(), b in payload(), offset in any::<u16>()) {
            let cut=usize::from(offset)%(a.len()+1);
            let src=format!("bytes original={};bytes left=slice(original,0,{cut});
            bytes right=slice(original,{cut},{});bytes next=concat(right,{});
            original=concat(next,left);halt concat(left,original);",blob(&a),a.len()-cut,blob(&b));
            run(&src,0,Returned(bytes(&[a.as_slice(),&b,&a[..cut]].concat())));
        }

        #[test]
        fn mixed_call_status_and_data_lifetimes(schedule in prop::collection::vec((any::<bool>(),payload()),1..8)) {
            let mut src=String::from("bytes[] kept=bytes[]();");
            let mut expected=Vec::new();
            for (success,data) in schedule {
                let target=if success {"$echo"} else {"$fail"};
                write!(src,"{{(bool ok,bytes b)=call({target},0,{});push(kept,concat(bytes(ok),b));}}",blob(&data)).unwrap();
                expected.push([vec![u8::from(success)],data].concat());
            }
            src.push_str("halt kept;");
            run(&src,0,Returned(blobs(&expected)));
        }

        #[test]
        fn loop_control_and_revert_payload(n in 1u128..16, stop in 0u128..18, fail in any::<bool>()) {
            let exit=if fail {"revert saved;"} else {"break;"};
            let src=format!("bytes saved=0x;uint i=0;while{{if(i==callvalue()){{break;}}
            bytes t=concat(bytes(i),'!');i=i+1;if(i%3==0){{continue;}}
            saved=t;if(i=={stop}){{{exit}}}}}halt saved;");
            let mut last=Vec::new();
            let mut reverted=false;
            for i in 1..=n {
                if i%3==0 { continue; }
                last=[word(i-1),vec![33]].concat();
                if i==stop { reverted=fail; break; }
            }
            run(&src,n,if reverted {Reverted(bytes(&last))} else {Returned(bytes(&last))});
        }

        #[test]
        fn dirty_predecessor_cannot_mask_invalid_width(data in payload(), width in 0usize..66) {
            let src=format!("bytes b=bytes(callvalue());uint saved=uint(b);b=concat({},bytes(saved));
            b=slice(b,0,{});halt uint(b);",blob(&data),width);
            let mut raw=data;
            raw.extend(word(71));
            let result=if width==32 {Returned(raw[..32].to_vec())} else {Reverted(vec![])};
            run(&src,71,result);
        }
    }
}

mod performance {
    use super::*;
    use proptest::prelude::*;
    use crate::perf::{fixture, Case, Env};
    use sha3::{Digest, Keccak256};
    use serde_json::Value;

    mod measurement_contract {
        use super::{Case, Env, fixture};

        fn context() -> (&'static Env, &'static std::collections::BTreeMap<String,String>) {
            let f = fixture();
            (&f.env,&f.imports)
        }

        include!("common/measurement_checks.rs");

        #[test]
        fn memory_samples_identify_missing_required_counters() {
            for field in ["execution_gas","steps","peak_frame_bytes"] {
                let mut row = serde_json::json!({"execution_gas":0,"steps":0,"peak_frame_bytes":0});
                row.as_object_mut().unwrap().remove(field);
                let text = diagnostic(catch_unwind(|| super::Cost::read(&row)).unwrap_err());
                assert!(text.contains(field), "{field}: {text}");
            }
        }

        proptest! {
            #[test]
            fn workspace_cost_is_independent_of_transaction_and_copy_volume(
                execution in any::<u64>(), peak in any::<u64>(), steps in any::<u64>(), noise in any::<u64>(),
            ) {
                let row = serde_json::json!({"execution_gas":execution,"steps":steps,"peak_frame_bytes":peak,
                    "tx_gas":noise,"copied_bytes":noise,"calldata_bytes":noise,"refund":noise});
                let cost = super::Cost::read(&row);
                prop_assert_eq!((cost.gas,cost.peak,cost.steps),(execution,peak,steps));
            }
        }
    }

    #[derive(Clone, Copy, Debug)]
    struct Cost {
        peak: u64,
        gas: u64,
        steps: u64,
    }

    impl Cost {
        fn read(m: &Value) -> Self {
            Self {
                peak: crate::perf::metrics::metric(m, "peak_frame_bytes"),
                gas: crate::perf::metrics::metric(m, "execution_gas"),
                steps: crate::perf::metrics::metric(m, "steps"),
            }
        }
    }

    fn measure(code: &[u8], src: &str, n: u128, expected: Vec<u8>, calls: usize, revert: bool) -> Cost {
        let case = Case {
            name: format!("memory reclamation n={n} {src}"), source: src.into(), value: n,
            expected, calls, revert, native: vec![], hand: vec![],
        };
        let (metrics,_) = fixture().env.measure(&case,"Mul",Some(code));
        Cost::read(&metrics)
    }

    const FOUR_WORDS: u64 = 4*32;

    fn bounded(src: &str, counts: &[u128], expected: impl Fn(u128)->Vec<u8>, calls: usize) {
        let code = compile(src);
        let sample = |n: u128| measure(&code,src,n,expected(n),calls*n as usize,false);
        let warm = sample(counts[0]);
        let mut failures = vec![];
        for &n in &counts[1..] {
            let cost = sample(n);
            if cost.peak > warm.peak + FOUR_WORDS {
                failures.push(format!("{} -> {n} iterations, {} -> {} B, limit {} B",
                    counts[0],warm.peak,cost.peak,warm.peak+FOUR_WORDS));
            }
        }
        assert!(failures.is_empty(),"{src}\n{}",failures.join("\n"));
    }

    fn sum(n: u128) -> u128 {
        n*n.saturating_sub(1)/2
    }

    fn counted(body: &str) -> String {
        format!("uint i=0;uint total=0;while{{if(i==callvalue()){{break;}}{body}i=i+1;}}halt total;")
    }

    macro_rules! loops {
        ($($name:ident: $body:literal => $expected:expr;)+) => {$(
            #[test]
            fn $name() {
                bounded(&counted($body),&[2,8,32,64],$expected,0);
            }
        )+};
    }

    loops! {
        scalar_control: "total=total+i;" => |n| word(sum(n));
        word_round_trip: "bytes b=bytes(i);total=total+uint(b);" => |n| word(sum(n));
        bool_round_trip: "bytes b=bytes(i%2==0);total=total+uint(bool(b));" => |n| word((n+1)/2);
        address_round_trip: "address a=address(bytes(caller()));if(a==caller()){total=total+1;}" => word;
        signed_round_trip: "bytes b=bytes(-sint(i));total=total+uint(-sint(b));" => |n| word(sum(n));
        scoped_conversions: "{bytes a=bytes(i);total=total+uint(a);}{bytes b=bytes(i+1);total=total+uint(b);}" => |n| word(n*n);
        nested_concat_slice: "bytes data=concat('abc',concat(bytes(i),'xyz'));total=total+uint(slice(data,3,32));" => |n| word(sum(n));
        ephemeral_array: "uint[] xs=[i,i+1,i+2];total=total+xs[i%3];" => |n| word((0..n).map(|i|i+i%3).sum());
        ephemeral_bytes_array: "bytes[] xs=[bytes(i),bytes(i+1)];total=total+uint(xs[i%2]);" => |n| word(sum(n)+n/2);
        temporary_array_slice: "uint[] xs=[i,i+1,i+2];uint[] part=slice(xs,i%2,2);total=total+part[1];" => |n| word(sum(n)+n+n/2);
        temporary_array_concat: "uint[] a=[i];uint[] b=[i+1];uint[] c=concat(a,b);total=total+c[1];" => |n| word(sum(n)+n);
        array_update_then_discard: "uint[] a=[i,0];a[1]=a[0]+1;total=total+a[1];" => |n| word(sum(n)+n);
        push_pop_then_discard: "uint[] a=[i];push(a,i+1);total=total+a[1];pop(a);total=total+a[0];" => |n| word(n*n);
        alternating_allocations: "if(i%2==0){bytes b=bytes(i);total=total+uint(b);}else{
        bytes c=concat('!',bytes(i));total=total+uint(slice(c,1,32));}" => |n| word(sum(n));
        nested_loops: "uint j=0;bytes a=bytes(i);while{if(j==3){break;}bytes tmp=concat(a,bytes(j));
        total=total+uint(slice(tmp,32,32));j=j+1;}total=total+uint(a);" => |n| word(sum(n)+3*n);
        abi_static_encode: "bytes b=(uint256,uint256).encode(i,i+1);total=total+uint(slice(b,32,32));" => |n| word(sum(n)+n);
        abi_dynamic_encode: "bytes b=(bytes).encode(bytes(i));total=total+uint(slice(b,64,32));" => |n| word(sum(n));
        abi_dynamic_decode: "bytes raw=concat(bytes(uint(32)),concat(bytes(uint(32)),bytes(i)));
        bytes b=(bytes).decode(raw);total=total+uint(b);" => |n| word(sum(n));
        abi_array_decode: "bytes raw=concat(bytes(uint(32)),concat(bytes(uint(1)),bytes(i)));
        uint[] a=(uint256[]).decode(raw);total=total+a[0];" => |n| word(sum(n));
        abi_round_trip: "bytes wire=(uint256,bytes).encode(i,bytes(i+1));bytes copy=concat(wire,0x);
        (uint u,bytes b)=(uint256,bytes).decode(copy);total=total+u+uint(b);" => |n| word(n*n);
    }

    #[test]
    fn fixed_working_set_at_512_iterations() {
        bounded(&counted("total=total+uint(bytes(i));"),&[2,8,32,128,512],|n|word(sum(n)),0);
    }

    #[test]
    fn new_value_survives_continue() {
        let src="uint i=0;uint total=0;bytes carry=bytes(i);while{if(i==callvalue()){break;}
        bytes next=bytes(i+1);i=i+1;if(i%2==1){carry=next;continue;}
        total=total+uint(carry)+uint(next);carry=next;}halt total+uint(carry);";
        bounded(src,&[2,8,32,64],|n|word(sum(n)+2*n),0);
    }

    #[test]
    fn scratch_inside_loop_condition() {
        let src="uint i=0;while{if(uint(bytes(i))==callvalue()){break;}i=i+1;}halt i;";
        bounded(src,&[2,8,32,128],word,0);
    }

    #[test]
    fn skipped_and_taken_rhs_remain_bounded() {
        let src=counted("if(i%2==0||uint(bytes(i))>0){total=total+1;}");
        bounded(&src,&[2,8,32,64],word,0);
    }

    #[test]
    fn one_retained_snapshot_plus_current_value() {
        let src="uint i=0;bytes saved=0x;bytes current=0x;while{if(i==callvalue()){break;}
        current=concat('prefix',bytes(i));if(i==1){saved=current;}i=i+1;}halt concat(saved,current);";
        bounded(src,&[3,8,32,64],|n|bytes(&[b"prefix".to_vec(),word(1),b"prefix".to_vec(),word(n-1)].concat()),0);
    }

    #[test]
    fn struct_with_dynamic_field() {
        let src="struct Row {uint id;bytes data;}uint i=0;uint total=0;while{if(i==callvalue()){break;}
        Row r=Row(i,bytes(i+1));total=total+r.id+uint(r.data);i=i+1;}halt total;";
        bounded(src,&[2,8,32,64],|n|word(n*n),0);
    }

    #[test]
    fn scratch_in_non_inlined_leaf() {
        let src="fn leaf(uint x)->uint{bytes b=concat('!',bytes(x));bytes part=slice(b,1,32);
        if(x==0){return 1;}return uint(part)+1;}".to_owned()+&counted("total=total+leaf(i);");
        bounded(&src,&[2,8,32,64],|n|word(sum(n)+n),0);
    }

    #[test]
    fn dynamic_leaf_result_is_consumed_before_next_call() {
        let src="fn make(uint x)->bytes{bytes a=bytes(x);bytes b=concat('!',a);return slice(b,1,32);}"
            .to_owned()+&counted("bytes result=make(i);total=total+uint(result);");
        bounded(&src,&[2,8,32,64],|n|word(sum(n)),0);
    }

    #[test]
    fn rolling_digest() {
        let src="bytes state=bytes(uint(0));uint i=0;while{if(i==callvalue()){break;}
        state=keccak(concat(state,bytes(i)));i=i+1;}halt state;";
        bounded(src,&[2,8,32,64],|n|{
            let mut state=word(0);
            for i in 0..n { state=Keccak256::digest([state,word(i)].concat()).to_vec(); }
            bytes(&state)
        },0);
    }

    fn varying_width(width: usize, rounds: u128) {
        let src=format!("bytes seed={};uint i=0;uint total=0;while{{if(i==callvalue()){{break;}}
        bytes tmp=concat(seed,bytes(i));total=total+uint(slice(tmp,len(seed),32));i=i+1;}}halt total;",
            blob(&pattern(width)));
        bounded(&src,&[2,rounds],|n|word(sum(n)),0);
    }

    #[test]
    fn alignment_boundaries_and_large_payloads() {
        for width in [0,1,19,20,31,32,33,63,64,65,255,256,257,1024,4096] {
            varying_width(width,16);
        }
    }

    #[test]
    fn occasional_large_temporary_sets_high_water_mark_only_once() {
        let src=format!("bytes big={};uint i=0;uint total=0;while{{if(i==callvalue()){{break;}}
        bytes payload='x';if(i%4==0){{payload=big;}}bytes tmp=concat(payload,bytes(i));
        total=total+uint(slice(tmp,len(payload),32));i=i+1;}}halt total;",blob(&pattern(2049)));
        bounded(&src,&[4,8,32,64],|n|word(sum(n)),0);
    }

    #[test]
    fn straight_line_temporary_churn() {
        let cost=|n:usize| {
            let src=format!("uint x=callvalue();{}halt x;","{bytes b=bytes(x+1);x=uint(b);}".repeat(n));
            measure(&compile(&src),&src,7,word(7+n as u128),0,false)
        };
        let small=cost(2);
        let large=cost(48);
        assert!(large.peak<=small.peak+FOUR_WORDS,"{small:?} -> {large:?}");
    }

    const IDENTITY: &str = "0x0000000000000000000000000000000000000004";

    fn echo_loop(consume: &str, expected: impl Fn(u128)->Vec<u8>) {
        let body=format!("(bool ok,bytes reply)=call({IDENTITY},0,bytes(i));{consume}");
        bounded(&counted(&body),&[2,8,32,64],expected,1);
    }

    #[test]
    fn external_status_only() {
        echo_loop("if(ok){total=total+1;}",word);
    }

    #[test]
    fn external_length_only() {
        echo_loop("total=total+len(reply);",|n|word(32*n));
    }

    #[test]
    fn external_checked_word() {
        echo_loop("if(!ok){revert;}total=total+uint(reply);",|n|word(sum(n)));
    }

    #[test]
    fn external_discard_with_fresh_input() {
        let src=counted(&format!("call({IDENTITY},0,concat(bytes(i),'abc'));total=total+i;"));
        bounded(&src,&[2,8,32,64],|n|word(sum(n)),1);
    }

    #[test]
    fn retained_reply_and_nonterminal_decode() {
        let src=format!("bytes saved=0x;uint total=0;uint i=0;while{{if(i==callvalue()){{break;}}
        (bool ok,bytes b)=call({IDENTITY},0,bytes(i));if(!ok){{revert;}}
        if(i==1){{saved=b;}}uint x=(uint256).decode(b);total=total+x;i=i+1;}}halt total+uint(saved);");
        bounded(&src,&[3,8,32,64],|n|word(sum(n)+1),1);
    }

    #[test]
    fn constant_number_of_retained_values_with_growing_scratch_volume() {
        let src="bytes[] keep=bytes[]();uint i=0;uint total=0;while{if(i==callvalue()){break;}
        bytes b=concat('!',bytes(i));if(i<3){push(keep,b);}total=total+uint(slice(b,1,32));i=i+1;}
        push(keep,bytes(total));halt keep;";
        bounded(src,&[4,8,32,64],|n|blobs(&[
            [vec![33],word(0)].concat(),[vec![33],word(1)].concat(),[vec![33],word(2)].concat(),word(sum(n))
        ]),0);
    }

    #[test]
    fn terminal_failure_does_not_retain_prior_iterations() {
        let src="uint i=0;uint total=0;while{bytes b=concat('!',bytes(i));if(i==callvalue()){
        revert concat(b,bytes(total));}total=total+uint(slice(b,1,32));i=i+1;}";
        let code=compile(src);
        let sample=|n|measure(&code,src,n,bytes(&[vec![33],word(n),word(sum(n))].concat()),0,true);
        let warm=sample(2);
        let long=sample(64);
        assert!(long.peak<=warm.peak+FOUR_WORDS,"{warm:?} -> {long:?}");
    }

    fn benchmark_code(case: &Case, src: &str) -> Vec<u8> {
        let imports: Vec<_> = fixture().imports.iter().map(|(k,v)|(k.as_str(),v.as_str())).collect();
        mulc::codegen::generate_typed(&checked(src,&imports)).unwrap_or_else(|e|panic!("{}: {e:#}",case.name))
    }

    fn benchmark_cost(case: &Case, src: &str) -> Cost {
        let f=fixture();
        let (_,hand)=f.env.measure(case,"handwritten",Some(&case.hand));
        let (_,native)=f.env.measure(case,"Solidity",None);
        let (metrics,effects)=f.env.measure(case,"Mul",Some(&benchmark_code(case,src)));
        assert_eq!(effects,hand,"{} V1 effects",case.name);
        assert_eq!(effects,native,"{} Solidity effects",case.name);
        Cost::read(&metrics)
    }

    #[test]
    fn repeated_balance_reads_keep_one_working_set() {
        let sample=|n| {
            let case=&fixture().cases[&format!("reads/{n}")];
            benchmark_cost(case,&case.source)
        };
        let small=sample(2);
        for n in [4,8,16] {
            let cost=sample(n);
            assert!(cost.peak<=small.peak+FOUR_WORDS,"reads/{n}: {small:?} -> {cost:?}");
        }
    }

    #[test]
    fn repeated_balance_reads_retain_execution_budget() {
        let case=&fixture().cases["reads/16"];
        let cost=benchmark_cost(case,&case.source);
        assert!(cost.gas<=1_400_000 && cost.steps<=420_000,"reads/16: {cost:?}");
    }

    fn transfer_churn(rollback: bool) {
        let case=&fixture().cases[if rollback {"rollback"} else {"transfer"}];
        let exit=if rollback {"revert;"} else {"halt uint(reply);"};
        let prefix=case.source.strip_suffix(exit).expect("benchmark transfer exit");
        let sample=|n:u128| {
            let src=format!("{prefix}uint i=0;uint total=0;while{{if(i=={n}){{break;}}
            bytes tmp=concat(bytes(i),'x');total=total+uint(slice(tmp,0,32));i=i+1;}}
            if(total!={}){{revert 'sum';}}{exit}",sum(n));
            benchmark_cost(case,&src)
        };
        let first=sample(2);
        let last=sample(32);
        assert!(last.peak<=first.peak+FOUR_WORDS,"{}: {first:?} -> {last:?}",case.name);
    }

    #[test]
    fn retained_token_reply_and_effects_survive_churn() {
        transfer_churn(false);
    }

    #[test]
    fn late_revert_rolls_back_transfer_after_churn() {
        transfer_churn(true);
    }

    #[test]
    fn late_invalid_width_rolls_back_real_transfer() {
        let case=&fixture().cases["rollback"];
        let prefix=case.source.strip_suffix("revert;").unwrap();
        let src=format!("{prefix}uint i=0;uint total=0;while{{if(i==17){{break;}}
        bytes tmp=slice(bytes(i),0,32-i/16);total=total+uint(tmp);i=i+1;}}halt total;");
        benchmark_cost(case,&src);
    }

    #[test]
    fn reclamation_preserves_real_world_call_and_state_equivalence() {
        for name in ["half","swap_v2","swap_v3","batch/1","batch/4","batch/8"] {
            let case=&fixture().cases[name];
            benchmark_cost(case,&case.source);
        }
    }

    mod storage_lifetimes {
        use super::*;

        fn profile(
            src: &str, rounds: u128, calls: usize, revert: bool,
            expected: impl Fn(u128) -> Vec<u8>,
        ) {
            let code = compile(src);
            let sample = |n| measure(&code, src, n, expected(n), calls * n as usize, revert);
            let (warm, mid, end) = (sample(4), sample(8), sample(rounds));
            let samples = format!("{src}\n4: {warm:?}, 8: {mid:?}, {rounds}: {end:?}");
            eprintln!("{samples}");
            assert!(mid.peak.max(end.peak) <= warm.peak + FOUR_WORDS, "{samples}");
            for (metric, a, b, c) in [
                ("gas", warm.gas, mid.gas, end.gas),
                ("steps", warm.steps, mid.steps, end.steps),
            ] {
                assert!(a < b && b < c, "{metric} missing loop work: {samples}");
                let blocks = (rounds as u64 - 8) / 4;
                assert!(c - b <= (b - a) * blocks * 11 / 10 + 1024,
                    "{metric} per iteration increased: {samples}");
            }
        }

        fn retained(prefix: &[u8], rounds: u128, capture: u128, revert: bool) {
            let exit = if revert { "revert" } else { "halt" };
            let src = format!("fn fetch(bytes prefix,uint i)->(bytes data,bytes tag){{
                (bool ok,bytes reply)=call({IDENTITY},0,concat(prefix,bytes(i)));
                if(!ok){{revert;}}return (reply,slice(reply,len(prefix),32));
            }}
            bytes seed={};bytes saved=0x;uint i=0;uint total=0;
            while{{if(i==callvalue()){{break;}}
                (bytes payload,bytes tag)=fetch(seed,i);
                total=total+uint(tag);i=i+1;
                if(i=={capture}){{saved=payload;continue;}}
                if(i%2==0){{continue;}}
                total=total+len(payload);
            }}
            {exit} concat(saved,bytes(total));", blob(prefix));
            profile(&src, rounds, 1, revert, |n| {
                let count = n / 2 - capture % 2;
                let total = sum(n) + count * (prefix.len() as u128 + 32);
                bytes(&[prefix.to_vec(), word(capture - 1), word(total)].concat())
            });
        }

        #[test]
        fn escaped_tuple_reply_has_bounded_workspace_through_continue_and_exit() {
            for revert in [false, true] {
                retained(&pattern(33), 32, 1, revert);
                retained(&[], 32, 2, revert);
            }
        }

        fn rewritten(prefix: &[u8], rounds: u128) {
            let src = format!("fn edit(bytes[] row,uint i,bytes seed)->bytes[]{{
                row[0]=concat(seed,bytes(i));return row;
            }}
            bytes seed={};bytes[] row=[seed];bytes[] saved=row;
            uint i=0;uint total=0;
            while{{if(i==callvalue()){{break;}}
                bytes[] prior=row;row=edit(row,i,seed);
                if(i==1){{saved=prior;}}
                total=total+len(prior[0]);i=i+1;
            }}
            push(row,bytes(total));halt concat(saved,row);", blob(prefix));
            profile(&src, rounds, 0, false, |n| {
                let item = |i| [prefix.to_vec(), word(i)].concat();
                blobs(&[item(0), item(n - 1), word(n * prefix.len() as u128 + (n - 1) * 32)])
            });
        }

        #[test]
        fn dead_argument_versions_release_space_while_one_snapshot_survives() {
            for width in [0, 20, 31, 32, 33, 96] {
                rewritten(&pattern(width), 32);
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(12))]
            #[test]
            fn fixed_live_data_bounds_workspace_and_per_iteration_cost(
                prefix in prop::collection::vec(any::<u8>(), 0..97),
                blocks in 4u128..=8, capture in 1u128..=3, revert in any::<bool>(),
            ) {
                retained(&prefix, blocks * 4, capture, revert);
                rewritten(&prefix, blocks * 4);
            }
        }
    }

    fn linear_cost(body: &str, expected: impl Fn(u128)->Vec<u8>, gas_per_round: u64) {
        let src=counted(body);
        let code=compile(&src);
        let sample=|n|measure(&code,&src,n,expected(n),0,false);
        let (start,mid,end)=(sample(0),sample(16),sample(64));
        for (metric,zero,short,long,cap) in [
            ("execution gas",start.gas,mid.gas,end.gas,gas_per_round),
            ("EVM steps",start.steps,mid.steps,end.steps,gas_per_round/3)
        ] {
            let early=short.saturating_sub(zero);
            let later=long.saturating_sub(short);
            assert!(later<=early*3*11/10+1024,"{src} {metric} per iteration increased: {early}/16 -> {later}/48");
            assert!(long<=zero+64*cap,"{src} {metric}: {long} exceeds {}",zero+64*cap);
        }
    }

    #[test]
    fn reclamation_does_not_rescan_all_past_allocations() {
        linear_cost("bytes b=bytes(i);total=total+uint(b);",|n|word(sum(n)),100_000);
    }

    #[test]
    fn repeated_slices_keep_linear_execution_cost() {
        linear_cost("bytes b=concat('prefix',bytes(i));total=total+uint(slice(b,6,32));",|n|word(sum(n)),350_000);
    }

    #[test]
    fn repeated_hashes_keep_linear_execution_cost() {
        linear_cost("bytes digest=keccak(bytes(i));total=total^uint(digest);",|n|{
            let mut result=vec![0u8;32];
            for i in 0..n {
                for (dst,src) in result.iter_mut().zip(Keccak256::digest(word(i)).iter()) {
                    *dst^=*src;
                }
            }
            result
        },250_000);
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 12, max_shrink_iters: 8, failure_persistence: None, ..Default::default() })]

        #[test]
        fn random_scratch_sizes_are_bounded(width in 0usize..1025, rounds in 12u128..49) {
            varying_width(width,rounds);
        }

        #[test]
        fn branch_period_does_not_change_lifetime(period in 2u128..8, cycles in 4u128..9) {
            let body=format!("if(i%{period}==0){{bytes a=concat(bytes(i),'tag');total=total+uint(slice(a,0,32));}}
            else{{bytes b=bytes(i);total=total+uint(b);}}");
            bounded(&counted(&body),&[period,period*cycles],|n|word(sum(n)),0);
        }

        #[test]
        fn retained_snapshot_at_arbitrary_iteration(pick in 0u128..8, n in 16u128..49) {
            let src=format!("bytes saved=0x;uint i=0;uint total=0;while{{if(i==callvalue()){{break;}}
            bytes x=concat('!',bytes(i));if(i=={pick}){{saved=x;}}total=total+uint(slice(x,1,32));i=i+1;}}
            halt concat(saved,bytes(total));");
            bounded(&src,&[pick+2,n],|k|bytes(&[vec![33],word(pick),word(sum(k))].concat()),0);
        }

        #[test]
        fn repeated_external_payloads(width in 1usize..513, n in 10u128..33) {
            let body=format!("(bool ok,bytes data)=call({IDENTITY},0,{});if(!ok){{revert;}}total=total+len(data);",
                blob(&pattern(width)));
            bounded(&counted(&body),&[2,n],|k|word(k*width as u128),1);
        }
    }


    mod budget_checks {
        use proptest::prelude::*;
        use serde_json::json;

        proptest! {
            #[test]
            fn workspace_cost_keeps_gross_gas_steps_and_peak_separate(
                gas in any::<u64>(), steps in any::<u64>(), peak in any::<u64>()
            ) {
                let value = json!({"execution_gas":gas, "tx_gas":0, "steps":steps, "peak_frame_bytes":peak});
                let cost = super::Cost::read(&value);
                prop_assert_eq!((cost.gas,cost.steps,cost.peak), (gas,steps,peak));
            }
        }

        #[test]
        fn missing_workspace_measurement_is_not_a_free_sample() {
            let value = json!({"execution_gas":1,"steps":2});
            assert!(std::panic::catch_unwind(|| super::Cost::read(&value)).is_err());
        }
    }
}

