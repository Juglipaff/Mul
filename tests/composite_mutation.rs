#[allow(dead_code)]
#[path = "common/performance.rs"]
mod perf;

#[path = "common/runtime.rs"]
mod runtime;
#[path = "common/analysis.rs"]
mod support;

use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};
use support::{checked, literal, word};

fn bytes(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(),data.to_vec()].concat()
}

fn compile(source: &str) -> Vec<u8> {
    mulc::compile(source).unwrap_or_else(|e| panic!("rejected {source}: {e:#}"))
}

fn linked(source: &str, imports: &[(&str,&str)]) -> Vec<u8> {
    mulc::codegen::generate_typed(&checked(source,imports)).expect("emit imported program")
}

fn run(source: &str, cases: &[(u128,Outcome)]) {
    let code = compile(source);
    for (value,expected) in cases {
        assert_eq!(&execute(&code,*value),expected,"{source} with callvalue={value}");
    }
}

fn counter(body: &str) -> String {
    format!("fn tick()->uint{{
        (bool ok,bytes data)=call({},0,0x);
        if(!ok){{revert 'counter';}}
        return uint(data);
    }} {body}",literal(&runtime::COUNTER))
}

macro_rules! cases {
    ($($name:ident: $source:expr, $value:expr => $result:expr;)+) => {$(
        #[test]
        fn $name() {
            run($source,&[($value,$result)]);
        }
    )+};
}

macro_rules! guarded {
    ($($name:ident: $source:expr, $good:expr => $expected:expr, $bad:expr;)+) => {$(
        #[test]
        fn $name() {
            run($source,&[($good,Returned($expected)),($bad,Reverted(vec![]))]);
        }
    )+};
}


fn sequence(items: &[Vec<u8>]) -> Vec<u8> {
    [(items.len() as u32).to_le_bytes().to_vec(),items.concat()].concat()
}

fn words(values: &[u128]) -> Vec<u8> {
    sequence(&values.iter().copied().map(word).collect::<Vec<_>>())
}

fn blobs(values: &[&[u8]]) -> Vec<u8> {
    sequence(&values.iter().map(|v| bytes(v)).collect::<Vec<_>>())
}

fn array(values: &[u128]) -> String {
    if values.is_empty() { return "uint[]()".into(); }
    format!("[{}]",values.iter().map(u128::to_string).collect::<Vec<_>>().join(","))
}

fn matrix(rows: &[Vec<u128>]) -> Vec<u8> {
    sequence(&rows.iter().map(|r| words(r)).collect::<Vec<_>>())
}

fn bucket(tag: u128, cells: &[u128], memo: &[u8]) -> Vec<u8> {
    bytes(&[word(tag),words(cells),bytes(memo)].concat())
}

fn payload(data: &[u8]) -> String {
    if data.len()==20 { format!("slice({}00,0,20)",literal(data)) } else { literal(data) }
}

const FILTER: &str = "uint[] a=uint[]();uint i=0;while{if(i>=callvalue()){break;}
    if(i%2==0){push(a,i);}i=i+1;}halt a;";
const SKIP: &str = "uint[] a=uint[]();uint i=0;while{if(i>=callvalue()){break;}
    uint x=i;i=i+1;if(x%2!=0){continue;}push(a,x);}halt a;";
const HELPER: &str = "fn add(uint[] xs,uint n)->uint[]{if(n%2==0){push(xs,n);}return xs;}
    uint[] a=uint[]();uint i=0;while{if(i>=callvalue()){break;}a=add(a,i);i=i+1;}halt a;";

fn evens(n: u128) -> Vec<u8> {
    words(&(0..n).filter(|i|i%2==0).collect::<Vec<_>>())
}

mod streaming_records {
    use super::*;
    use proptest::prelude::*;
    use sha3::{Digest, Keccak256};

    fn retained_rows(rounds: usize, capture: usize, width: usize, factor: usize, suffix: &[u8], change: bool) {
        let pool = (0..512).map(|i| (i*71 + 3) as u8).collect::<Vec<_>>();
        let update = if change {
            format!("live[i%2]=R(self(),i,slice(input,32,(i*{factor})%(width+1)));
                if(i==pick){{saved=live;}}if(i%3==0){{continue;}}
                copy=live[i%2];copy.data=concat(copy.data,{});",payload(suffix))
        } else { String::new() };
        let src = format!("struct R {{address owner;uint id;bytes data;}}
            struct Report {{R[] current;R[] old;R item;bytes hash;}}
            bytes data={};uint n=callvalue()&255;uint pick=(callvalue()>>8)&255;
            uint width=callvalue()>>16;R[] live=[R(self(),0,0x),R(self(),0,0x)];
            R[] saved=live;R copy=live[0];bytes digest=0x;uint i=0;
            while{{if(i==n){{break;}}i=i+1;
                bytes input=concat(bytes(i),slice(data,0,width));
                digest=keccak(concat(digest,input));{update}
            }}halt Report(live,saved,copy,digest);",payload(&pool));
        let arg = (rounds | capture<<8 | width<<16) as u128;
        if rounds != 0 && width > pool.len() {
            run(&src,&[(arg, Reverted(vec![]))]);
            return;
        }
        let record = |id: usize, memo: &[u8]| {
            bytes(&[runtime::VM.to_vec(),word(id as u128),bytes(memo)].concat())
        };
        let mut current = vec![record(0,&[]);2];
        let mut saved = current.clone();
        let mut copy = current[0].clone();
        let mut digest = vec![];
        for i in 1..=rounds {
            digest = Keccak256::digest([digest,word(i as u128),pool[..width].to_vec()].concat()).to_vec();
            if change {
                let memo = &pool[..i*factor%(width+1)];
                current[i%2] = record(i,memo);
                if i == capture { saved = current.clone(); }
                if i%3 != 0 { copy = record(i,&[memo,suffix].concat()); }
            }
        }
        let report = bytes(&[sequence(&current),sequence(&saved),copy,bytes(&digest)].concat());
        run(&src,&[(arg,Returned(report))]);
    }

    #[test]
    fn retained_native_frames_preserve_memo_and_row_length_carries() {
        for change in [false,true] {
            for (rounds, capture, width) in [
                (0,0,513),(1,1,0),(2,1,33),(3,3,256),(4,7,256),(7,3,512),(1,1,513)
            ] {
                retained_rows(rounds,capture,width,255,&[0xee,0xdd],change);
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20))]
        #[test]
        fn retained_native_frames_keep_independent_row_histories(
            rounds in 0usize..13, capture in 0usize..14, width in 0usize..=512,
            factor in 1usize..=300, suffix in prop::collection::vec(any::<u8>(),1..=9),
            change in any::<bool>()
        ) {
            retained_rows(rounds,capture,width,factor,&suffix,change);
        }
    }

    fn rows(width: usize, rounds: usize, capture: usize, stride: usize, edit: bool) {
        let pool: Vec<_> = (0..width).map(|i| (i * 79 + 9) as u8).collect();
        let amount = if edit { "i" } else { "i+len(chunk)" };
        let update = if edit { "a[len(a)-1].n=a[len(a)-1].n+len(chunk);" } else { "" };
        let src = format!("struct R{{bool flag;uint n;bytes data;}}
            struct Report{{R[] live;R[] saved;bytes combined;}}
            bytes pool={};R[] a=R[]();R[] copy=R[]();bytes result=0x;uint i=0;
            while{{if(i==callvalue()){{break;}}if(i=={capture}){{copy=a;}}i=i+1;
                if(i%{stride}==0){{bytes chunk=slice(pool,0,(7*i)%(len(pool)+1));
                    push(a,R(i%2==0,{amount},chunk));result=concat(result,chunk);{update}
                }}
            }}
            halt Report(a,copy,result);", payload(&pool));
        let mut selected = Vec::new();
        let mut saved = Vec::new();
        let mut result = Vec::new();
        for i in 1..=rounds {
            if i - 1 == capture { saved = selected.clone(); }
            if i % stride != 0 { continue; }
            let data = &pool[..(7 * i) % (width + 1)];
            selected.push(bytes(&[vec![u8::from(i % 2 == 0)], word((i + data.len()) as u128), bytes(data)].concat()));
            result.extend_from_slice(data);
        }
        let expected = bytes(&[sequence(&selected), sequence(&saved), bytes(&result)].concat());
        let cases = [(rounds as u128, Returned(expected))];
        run(&src, &cases);
        if !edit {
            let append_first = src.replace(
                "push(a,R(i%2==0,i+len(chunk),chunk));result=concat(result,chunk);",
                "result=concat(result,chunk);push(a,R(i%2==0,i+len(chunk),chunk));",
            );
            assert_ne!(append_first, src);
            run(&append_first, &cases);
        }
    }

    #[test]
    fn modular_slices_preserve_snapshot_lengths_across_prefix_carries() {
        let pool = (0..=255).collect::<Vec<u8>>();
        let src = format!("struct R {{ address owner; uint n; bytes data; }}
            struct Report {{ R[] current; R[] prior; bytes data; }}
            uint n=callvalue()&255; uint w=(callvalue()>>8)&255;
            uint x=(callvalue()>>16)&255; uint step=(callvalue()>>24)&255;
            uint seed=(callvalue()>>32)&255; bytes pool={};
            uint stride=(callvalue()>>40)&255;
            R[] rows=R[](); R[] prior=R[](); bytes joined=0x; uint i=0;
            while{{if(i==n){{break;}} if(i==n/3){{prior=rows;}} i=i+1;
                if(i%stride==0){{bytes part=slice(pool,x,w-(step*i)%(w+1));
                push(rows,R(self(),seed+i+len(part),part)); joined=concat(joined,part);}}
            }}
            if((callvalue()>>48)!=0){{halt len(rows)+len(prior)+len(joined);}}
            halt Report(rows,prior,joined);", literal(&pool));
        let code = compile(&src);
        for (n,w,x,step,stride) in [(8usize,0usize,0usize,2usize,1usize),(7,255,1,0,2),
            (11,213,3,17,1),(97,9,5,129,22),(255,2,2,1,255)] {
            let input = (n | w<<8 | x<<16 | step<<24 | 255<<32 | stride<<40) as u128;
            let mut joined = Vec::new();
            let mut rows = Vec::new();
            for i in (stride..=n).step_by(stride) {
                let part = &pool[x..x+w-step*i%(w+1)];
                rows.push(bytes(&[runtime::VM.to_vec(),word((255+i+part.len()) as u128),bytes(part)].concat()));
                joined.extend_from_slice(part);
            }
            let saved = &rows[..n/3/stride];
            let expected = bytes(&[sequence(&rows),sequence(saved),bytes(&joined)].concat());
            assert_eq!(execute(&code,input), Returned(expected));
            assert_eq!(execute(&code,input | 1<<48), Returned(word((rows.len()+saved.len()+joined.len()) as u128)));
        }
    }

    #[test]
    fn edited_and_direct_rows_keep_native_prefixes_and_snapshots() {
        for (width, rounds, capture, stride) in [(0, 0, 0, 1), (20, 5, 2, 2), (33, 9, 4, 1), (256, 17, 9, 3)] {
            for edit in [false, true] {
                rows(width, rounds, capture, stride, edit);
            }
        }
    }

    #[test]
    fn empty_filter_and_skipped_divisor_preserve_first_failure() {
        let src = "struct R{uint k;bytes x;}R[] a=R[]();bytes stream=0x;uint i=0;
            while{if(i==callvalue()){break;}i=i+1;if(i%callvalue()==0){
                bytes p=slice(0x0102,0,i);push(a,R(i,p));stream=concat(stream,p);
                a[len(a)-1].k=a[len(a)-1].k+len(p);
            }}halt a;";
        run(src, &[(0, Returned(sequence(&[]))), (3, Reverted(vec![]))]);
    }

    #[test]
    fn selected_slices_check_the_offset_only_after_the_filter() {
        let src = "struct Item{uint n;bytes part;}bytes pool=0x010203;bytes out=0xff;
            Item[] rows=Item[]();uint offset=callvalue()>>8;uint n=callvalue()&255;uint i=0;
            while{if(i==n){break;}i=i+1;if(i%2==0){
                bytes part=slice(pool,offset,i-2);
                push(rows,Item(i+len(part),part));out=concat(out,part);
            }}halt out;";
        run(src, &[
            (1025, Returned(bytes(&[255]))), (1026, Reverted(vec![])),
            (770, Returned(bytes(&[255]))), (260, Returned(bytes(&[255,2,3]))),
            (516, Reverted(vec![])),
        ]);
        let observed = src.replace("i%2==0", "len(out)<3 && i%2==0");
        run(&observed, &[(262, Returned(bytes(&[255,2,3])))]);
    }

    #[test]
    fn skipped_rows_still_capture_snapshots_before_the_first_append() {
        let source = "struct Row{uint n;bytes data;}bytes pool=0xaabb;uint start=callvalue()>>8;
            Row[] live=[Row(9,0x)];Row[] saved=Row[]();bytes out=0x01;
            uint i=0;uint n=callvalue()&255;
            while{if(i==n){break;}if(i==1){saved=live;}i=i+1;
                if(i%4!=0){continue;}bytes chunk=slice(pool,start,1);
                push(live,Row(i,chunk));out=concat(out,chunk);
            }halt len(saved)*100+len(live)*10+len(out);";
        run(source, &[(768,Returned(word(11))), (771,Returned(word(111))),
            (772,Reverted(vec![])), (4,Returned(word(122))), (8,Returned(word(133)))]);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(16))]

        #[test]
        fn partial_filters_do_not_leak_old_or_future_rows(
            width in 0usize..97, rounds in 0usize..15, capture in 0usize..16,
            stride in 1usize..7, edit in any::<bool>(),
        ) {
            rows(width, rounds, capture, stride, edit);
        }

        #[test]
        fn rolling_hash_uses_exact_previous_digest_and_current_prefix(
            n in 0u128..14, width in 0usize..36, seed in prop::collection::vec(any::<u8>(), 0..36),
        ) {
            let pool: Vec<u8> = (0..33).collect();
            let source = format!("bytes pool={};uint width={width};uint i=0;bytes digest={};
                while{{if(i==callvalue()){{break;}}i=i+1;
                    bytes tmp=concat(bytes(i),slice(pool,0,width));
                    digest=keccak(concat(digest,tmp));}}halt digest;", literal(&pool), payload(&seed));
            let outcome = if width > pool.len() && n > 0 {
                Reverted(vec![])
            } else {
                let mut value = seed;
                for i in 1..=n {
                    value = Keccak256::digest([value,word(i),pool[..width].to_vec()].concat()).to_vec();
                }
                Returned(bytes(&value))
            };
            run(&source, &[(n,outcome)]);
        }
    }

    #[test]
    fn rolling_digest_preserves_the_final_counter_and_initial_bytes() {
        let src = "struct Out{uint i;bytes seed;bytes digest;}
            bytes seed=0xab;bytes digest=seed;uint n=callvalue();uint i=7;
            bytes pool=0x0012;uint width=2;
            while{if(i==n){break;}i=i+1;
                bytes chunk=concat(bytes(i),slice(pool,0,width));
                digest=keccak(concat(digest,chunk));
            }halt Out(i,seed,digest);";
        let mut hash = vec![0xab];
        let mut cases = Vec::new();
        for n in 7u128..16 {
            if n > 7 { hash = Keccak256::digest([hash,word(n),vec![0,18]].concat()).to_vec(); }
            cases.push((n,Returned(bytes(&[word(n),bytes(&[0xab]),bytes(&hash)].concat()))));
        }
        run(src, &cases);
    }

    #[test]
    fn hashed_chunk_remains_readable_by_replaced_rows_and_their_snapshot() {
        let source = "struct R{uint n;bytes b;}struct Reply{R[] saved;R[] now;bytes hash;}
            R[] a=[R(0,0x)];R[] saved=a;bytes digest=0x99;uint i=0;
            while{if(i==callvalue()){break;}i=i+1;
                bytes tmp=concat(bytes(i),0x010203);
                digest=keccak(concat(digest,tmp));
                a[0]=R(i,slice(tmp,32,i));if(i==1){saved=a;}
            }halt Reply(saved,a,digest);";
        let row = |n: usize| sequence(&[bytes(&[word(n as u128), bytes(&[1,2,3][..n])].concat())]);
        let mut digest = vec![0x99];
        for n in 1..=3 {
            digest = Keccak256::digest([digest,word(n as u128),vec![1,2,3]].concat()).to_vec();
        }
        let expected = bytes(&[row(1),row(3),bytes(&digest)].concat());
        let cases = [(3,Returned(expected)), (4,Reverted(vec![]))];
        run(source, &cases);
        let sliced = source.replace("uint i=0;", "uint i=0;bytes buf=0x01020304;uint width=3;")
            .replace("bytes(i),0x010203", "bytes(i),slice(buf,0,width)");
        run(&sliced, &cases);
        let repeated = sliced.replace("if(i==1)", "if(i<=2)");
        let expected = bytes(&[row(2),row(3),bytes(&digest)].concat());
        run(&repeated, &[(3,Returned(expected))]);
    }

    #[test]
    fn conditional_memo_edits_keep_equal_tables_and_their_aliases_independent() {
        let src = "struct R{uint id;bytes memo;}struct Output{R[] current;R[] before;bytes tail;}
            bytes old=0x01;bytes extra=0x02;bytes next=0x112233;
            R[] rows=[R(1,old),R(2,extra)];R[] other=[R(1,old),R(2,extra)];R[] saved=other;
            if((callvalue()&1)!=0){saved=rows;}if((callvalue()&2)!=0){rows[1]=R(2,next);}
            halt Output(rows,saved,old);";
        let row = |n, data: &[u8]| bytes(&[word(n),bytes(data)].concat());
        let table = |last: &[u8]| sequence(&[row(1,&[1]),row(2,last)]);
        for (program, alternate) in [(src.to_string(),vec![2]),(src.replace("other=[R(1,old),R(2,extra)]",
            "other=[R(1,old),R(2,old)]"),vec![1])] {
            let mut cases = Vec::new();
            for i in 0u128..4 {
                let live = if i&2==0 {table(&[2])} else {table(&[17,34,51])};
                let saved = if i&1==0 {table(&alternate)} else {table(&[2])};
                cases.push((i,Returned(bytes(&[live,saved,bytes(&[1])].concat()))));
            }
            run(&program,&cases);
        }
    }

    #[test]
    fn returning_shared_tables_keeps_literal_fields_and_independent_snapshots() {
        let source = "struct Item{address who;uint n;bytes data;}
            struct Out{Item[] live;Item[] old;Item sample;bytes sum;}
            bytes pool=0x010203;uint stop=callvalue();uint width=2;
            Item[] rows=[Item(self(),11,0x),Item(caller(),22,0xcafe)];
            Item[] saved=rows;Item sample=rows[1];bytes sum=0x1234;uint i=0;
            while{if(i==stop){break;}i=i+1;
                bytes chunk=concat(bytes(i),slice(pool,0,width));
                sum=keccak(concat(sum,chunk));
            }halt Out(rows,saved,sample,sum);";
        let changed = source.replace("}halt Out", "rows[0]=Item(self(),i,0xaa);}halt Out");
        let item = |addr: &[u8], n, s: &[u8]| bytes(&[addr.to_vec(),word(n),bytes(s)].concat());
        let first = item(&runtime::VM,11,&[]);
        let last = item(&runtime::USER,22,&[0xca,0xfe]);
        let saved = sequence(&[first.clone(),last.clone()]);
        let mut hash = vec![0x12,0x34];
        for n in 0u128..=3 {
            if n != 0 { hash = Keccak256::digest([hash,word(n),vec![1,2]].concat()).to_vec(); }
            let row = if n == 0 { first.clone() } else { item(&runtime::VM,n,&[0xaa]) };
            let expected = |rows| Returned(bytes(&[rows,saved.clone(),last.clone(),bytes(&hash)].concat()));
            run(source,&[(n,expected(saved.clone()))]);
            run(&changed,&[(n,expected(sequence(&[row,last.clone()])))]);
            if n == 0 {
                run(&changed.replace("width=2","width=4"),
                    &[(n,expected(saved.clone())),(1,Reverted(vec![]))]);
            }
        }
        run(&source.replace("sample=rows[1]", "sample=rows[stop]"), &[(3,Reverted(vec![]))]);
    }

    #[test]
    fn cyclic_writes_preserve_untouched_slots_last_captures_and_early_failures() {
        let src = "struct R {uint n;bytes data;}
            struct Out {R[] current;R[] saved;R copy;bytes digest;}
            R[] a=[R(7,0xaa),R(8,0xbb),R(9,0xcc),R(10,0xdd)];
            R[] saved=a;R other=a[0];bytes pool=0xabcd;uint width=2;
            uint stop=callvalue();uint i=1;bytes digest=0x01;
            while{if(i==stop){break;}i=i+1;
                bytes chunk=concat(bytes(i),slice(pool,0,width));
                digest=keccak(concat(digest,chunk));
                a[i%4]=R(2*i,slice(chunk,32,i%(width+1)));
                if(i%5==2){saved=a;}
                if(i%7!=3){continue;}
                other=a[i%4];other.data=concat(other.data,0x1122);
            }halt Out(a,saved,other,digest);";
        let row = |n, data: &[u8]| bytes(&[word(n),bytes(data)].concat());
        let mut live = vec![row(7,&[170]),row(8,&[187]),row(9,&[204]),row(10,&[221])];
        let mut saved = live.clone();
        let mut copy = live[0].clone();
        let mut digest = vec![1];
        let mut cases = Vec::new();
        for n in 1usize..=25 {
            if n > 1 {
                let data = &[0xab,0xcd][..n%3];
                digest = Keccak256::digest([digest,word(n as u128),vec![0xab,0xcd]].concat()).to_vec();
                live[n%4] = row(2*n as u128, data);
                if n%5 == 2 { saved = live.clone(); }
                if n%7 == 3 { copy = row(2*n as u128, &[data,&[17,34]].concat()); }
            }
            if [1,2,3,4,8,11,15,25].contains(&n) {
                let result = bytes(&[sequence(&live),sequence(&saved),copy.clone(),bytes(&digest)].concat());
                cases.push((n as u128, Returned(result)));
            }
        }
        run(src, &cases);
        run(&src.replace("if(i%7!=3){continue;}", "if(i%7==3){").replace("0x1122);", "0x1122);}"), &cases);
        run(&src.replace(",R(10,0xdd)", ""), &[(3, Reverted(vec![]))]);
        run(&src.replace("i%(width+1)", "i%5"), &[(12, Reverted(vec![]))]);
    }

    #[test]
    fn rolling_hash_respects_mutating_slices_and_retained_digests() {
        let src = "struct H{bytes last;bytes first;bytes old;bytes tmp;}
            bytes seed=0xaabb;bytes hash=seed;bytes first=0x;bytes chunk=0x;
            bytes pool=0x01020304;uint width=1;uint i=0;
            while{if(i==callvalue()){break;}i=i+1;
                bytes tmp=concat(bytes(i),slice(pool,0,width));
                hash=keccak(concat(hash,tmp));
                if(i==1){first=hash;chunk=tmp;}width=width+1;
            }halt H(hash,first,seed,chunk);";
        let seed = vec![0xaa,0xbb];
        let mut last = seed.clone();
        let mut first = Vec::new();
        let mut chunk = Vec::new();
        for n in 0usize..=4 {
            if n != 0 {
                let tmp = [word(n as u128),vec![1,2,3,4][..n].to_vec()].concat();
                last = Keccak256::digest([last,tmp.clone()].concat()).to_vec();
                if n == 1 { first = last.clone(); chunk = tmp; }
            }
            let expected = bytes(&[bytes(&last),bytes(&first),bytes(&seed),bytes(&chunk)].concat());
            run(src, &[(n as u128,Returned(expected))]);
        }
        run(src, &[(5,Reverted(vec![]))]);
    }

    fn repeated_updates(memos: &[Vec<u8>], rounds: &[usize], edited_first: bool) {
        use ethabi::{encode, ethereum_types::U256, Token};
        let values: Vec<_> = (0..memos.len()).map(|i| U256::MAX - U256::from(i)).collect();
        let fields = |i: usize, v: U256| {
            let mut fields = [Token::Address([0x11 + i as u8;20].into()), Token::Uint(v)];
            if edited_first { fields.reverse(); }
            fields
        };
        let records = memos.iter().enumerate().map(|(i, memo)| {
            let mut fields = fields(i, values[i]).to_vec();
            fields.push(Token::Bytes(memo.clone()));
            Token::Tuple(fields)
        }).collect();
        let input = encode(&[Token::Array(records)]);
        let layout = if edited_first { "uint amount;address owner;" } else { "address owner;uint amount;" };
        let source = format!("struct Entry{{{layout}bytes memo;}}
            (bool ok,bytes raw)=call(0x0000000000000000000000000000000000000004,0,{});
            if(!ok){{revert;}}Entry[] entries=(Entry[]).decode(raw);Entry[] saved=entries;
            uint i=0;while{{if(i==callvalue()){{break;}}uint k=i%len(entries);
            entries[k].amount=entries[k].amount+i;i=i+1;}}halt concat(saved,entries);",payload(&input));
        let row = |i: usize, v: U256| {
            let mut parts = [vec![0x11 + i as u8;20],encode(&[Token::Uint(v)])];
            if edited_first { parts.reverse(); }
            bytes(&[parts.concat(),bytes(&memos[i])].concat())
        };
        let program = compile(&source);
        for &n in rounds {
            let expected = if memos.is_empty() && n > 0 {
                Reverted(vec![])
            } else {
                let mut updated = values.clone();
                for i in 0..n {
                    let index = i % memos.len();
                    updated[index] = updated[index].overflowing_add(U256::from(i)).0;
                }
                let rows = [&values, &updated].into_iter().flat_map(|state|
                    state.iter().enumerate().map(|(i, &v)| row(i,v))
                ).collect::<Vec<_>>();
                Returned(sequence(&rows))
            };
            assert_eq!(execute(&program,n as u128),expected,"rounds={n}, edited_first={edited_first}");
        }
    }

    #[test]
    fn repeated_updates_preserve_original_rows_and_wrap_edited_words() {
        for first in [false,true] {
            repeated_updates(&[], &[0,1], first);
            repeated_updates(&[vec![1]], &[0,1,2,7,8,255], first);
            let rows = [0,1,31,32,33,63,64,129].map(|n| vec![n as u8;n]);
            repeated_updates(&rows, &[0,1,7,8,9,15,16,17,32,64,129], first);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 20, failure_persistence: None, ..Default::default() })]
        #[test]
        fn repeated_updates_keep_dynamic_siblings_through_partial_cycles(
            memos in prop::collection::vec(prop::collection::vec(any::<u8>(),0..98),1..10),
            rounds in 0usize..200, first in any::<bool>()
        ) {
            repeated_updates(&memos,&[rounds],first);
        }
    }

    #[test]
    fn decoded_snapshots_preserve_dynamic_fields_and_validate_before_edits() {
        use ethabi::{Token, encode};
        let items = [vec![], vec![0x42; 31], vec![0x13; 33]];
        let raw = encode(&[Token::Array(items.iter().enumerate().map(|(i, b)|
            Token::Tuple(vec![Token::Bool(true), Token::Uint((i + 1).into()), Token::Bytes(b.clone())])
        ).collect())]);
        let prefix = |raw: &[u8]| format!("struct R{{bool ok;uint v;bytes data;}}
            struct P{{R[] before;R[] after;}}bytes src={};R[] a=(R[]).decode(src);R[] b=a;", payload(raw));
        let row = |val, b: &[u8]| bytes(&[vec![1],word(val),bytes(b)].concat());
        let saved: Vec<_> = items.iter().enumerate().map(|(i,b)| row(i as u128 + 1,b)).collect();
        let edit = "uint i=0;while{if(i==callvalue()){break;}uint k=i%len(a);a[k].v=a[k].v+2;i=i+1;}
            halt concat(b,a);";
        let mut rows = saved.clone();
        rows.extend([row(5,&items[0]),row(4,&items[1]),row(5,&items[2])]);
        run(&format!("{}{edit}",prefix(&raw)), &[(4,Returned(sequence(&rows)))]);
        for start in [0usize, 2] {
            let src = format!("{}{}",prefix(&raw),
                edit.replace("uint i=0", &format!("uint i={start}")).replace("+2;", "+i;"));
            let mut values = [1u128,2,3];
            let mut cases = vec![];
            for i in start..=17 {
                let mut both = saved.clone();
                both.extend(items.iter().enumerate().map(|(k,b)| row(values[k],b)));
                cases.push((i as u128,Returned(sequence(&both))));
                values[i%3] += i as u128;
            }
            run(&src, &cases);
        }
        let empty = encode(&[Token::Array(vec![])]);
        run(&format!("{}{}",prefix(&empty),edit.replace("+2;", "+i;")),
            &[(0,Returned(sequence(&[]))), (1,Reverted(vec![]))]);
        for (action, trim) in [("sum=sum+a[len(a)-1].v;pop(a);",""),
            ("sum=sum+a[len(a)-1-i].v;","a=slice(a,0,len(a)-i);")]
        {
            let src = format!("{}uint sum=7;uint i=0;while{{if(i==callvalue()){{break;}}{action}i=i+1;}}
                {trim}push(a,R(true,sum,bytes(i)));halt P(b,a);",prefix(&raw));
            let mut cases = vec![];
            for n in 0usize..=3 {
                let mut kept = saved[..3-n].to_vec();
                kept.push(row(7+(4-n as u128..=3).sum::<u128>(),&word(n as u128)));
                cases.push((n as u128,Returned(bytes(&[sequence(&saved),sequence(&kept)].concat()))));
            }
            cases.push((4,Reverted(vec![])));
            run(&src, &cases);
        }
        for action in ["uint i=0;while{if(i==callvalue()){break;}pop(a);i=i+1;}",
            "a=slice(a,0,len(a)-callvalue());"]
        {
            let src = format!("{}{action}push(a,R(true,42,0x11));halt P(b,a);",prefix(&raw));
            for n in 0usize..=3 {
                let mut kept = saved[..3-n].to_vec();
                kept.push(row(42,&[0x11]));
                let expected = bytes(&[sequence(&saved),sequence(&kept)].concat());
                run(&src, &[(n as u128,Returned(expected))]);
            }
            run(&src, &[(4,Reverted(vec![]))]);
        }
        let mut invalid = raw;
        *invalid.last_mut().unwrap() = 1;
        run(&format!("{}{edit}",prefix(&invalid)), &[(0,Reverted(vec![]))]);
    }

    #[test]
    fn appending_to_a_row_copy_keeps_the_original_and_sibling_fields() {
        let source = "struct Row{bytes b;uint id;bytes other;}struct State{Row original;Row changed;}
            Row[] rows=[Row(0x10,1,0xaa),Row(0x,2,0x0001)];Row copy=rows[0];uint i=0;
            while{if(i==callvalue()){break;}copy=rows[i];copy.b=concat(copy.b,0x12ff);i=i+1;}
            halt State(rows[callvalue()-1],copy);";
        let expected = |id, data: &[u8], rest: &[u8]| {
            let row = |d: &[u8]| bytes(&[bytes(d),word(id),bytes(rest)].concat());
            Returned(bytes(&[row(data),row(&[data,&[0x12,0xff]].concat())].concat()))
        };
        run(source, &[(1,expected(1,&[0x10],&[0xaa])), (2,expected(2,&[],&[0,1])), (3,Reverted(vec![]))]);
    }
}

mod ownership {
    use super::*;

    cases! {
        no_shared_storage_after_rejoin: "uint[] a=[1,2];uint[] b=a;push(a,3);b=a;
        pop(a);push(b,4);a[0]=5;halt concat(a,b);",0 => Returned(words(&[5,2,1,2,3,4]));
        extracted_child_outlives_parent: "uint[][] a=[[1],[2,3]];uint[] x=a[1];pop(a);push(a,[4]);
        push(x,5);a[1][0]=6;halt concat(a[1],x);",0 => Returned(words(&[6,2,3,5]));
        parent_keeps_replaced_child: "uint[] x=[1];uint[][] a=[x,x];x=uint[]();push(x,7);
        a[1]=x;push(a[1],8);push(a,x);x[0]=9;halt a;",0 =>
            Returned(matrix(&[vec![1],vec![7,8],vec![7]]));
        overlapping_slice_assignments: "uint[] x=[1,2,3,4];uint[] a=slice(x,0,3);uint[] b=slice(x,1,3);
        pop(a);push(a,b[1]);b[0]=7;x[2]=8;halt concat(x,concat(a,b));",0 =>
            Returned(words(&[1,2,8,4,1,2,3,7,3,4]));
        splice_from_own_tail: "uint[] a=[1,2,3,4];uint[] old=a;
        a=concat(slice(a,2,2),slice(a,0,2));a[1]=a[3];push(a,old[3]);halt concat(a,old);",0 =>
            Returned(words(&[3,2,1,2,4,1,2,3,4]));
        child_replacement_from_sibling: "uint[][] a=[[1,2],[3],[4]];uint[][] old=a;
        a[1]=a[0];a[0]=a[2];pop(a[1]);push(a[0],8);halt concat(old,a);",0 =>
            Returned(matrix(&[vec![1,2],vec![3],vec![4],vec![4,8],vec![1],vec![4]]));
        fixed_parent_dynamic_children: "bytes[2] a=['x','yz'];bytes[2] b=a;
        a[1]=concat(a[0],b[1]);b[0]=0x;a[0]=b[0];halt a;",0 =>
            Returned(bytes(&[bytes(b""),bytes(b"xyz")].concat()));
        nested_fixed_rows: "uint[2] row=[7,9];uint[2][] rows=[row,row];uint[2][] saved=rows;
        rows[1][0]=3;push(rows,rows[1]);rows[1][1]=0;halt concat(rows,saved);",0 =>
            Returned(sequence(&[[7,9],[3,0],[3,9],[7,9],[7,9]].map(|[a,b]|[word(a),word(b)].concat())));
        nested_record_replacement: "struct Boxed {uint tag;uint[] cells;bytes memo;}
        Boxed x=Boxed(1,[4],'abc');Boxed[] a=[x,x];Boxed[] old=a;
        a[1]=a[0];a[0].tag=8;push(a[1].cells,9);a[1].memo=0x;pop(a[0].cells);
        halt concat(old,a);",0 => Returned(sequence(&[bucket(1,&[4],b"abc"),bucket(1,&[4],b"abc"),
                bucket(8,&[],b"abc"),bucket(1,&[4,9],b"")]));
        snapshot_inside_record: "struct Pair {bytes[] left;bytes[] right;}bytes[] xs=['a','b'];
        Pair p=Pair(xs,xs);Pair q=p;pop(p.left);push(p.right,'c');q.left[1]='z';
        halt concat(concat(p.left,p.right),concat(q.left,q.right));",0 =>
            Returned(blobs(&[b"a",b"a",b"b",b"c",b"a",b"z",b"a",b"b"]));
        three_level_path: "struct Page {uint[][] rows;}struct Book {Page[] pages;}
        Page p=Page([[1],[2]]);Book b=Book([p,p]);Book old=b;
        push(b.pages[1].rows[0],9);b.pages[1].rows[1][0]=7;pop(b.pages[0].rows);
        halt concat(concat(b.pages[0].rows,b.pages[1].rows),old.pages[1].rows);",0 =>
            Returned(matrix(&[vec![1],vec![1,9],vec![7],vec![1],vec![2]]));
        repeated_child_construction: "bytes[] a=['a'];bytes[][] xs=bytes[][]();uint i=0;
        while{if(i==3){break;}push(xs,a);a[0]=concat(a[0],'!');i=i+1;}
        xs[1][0]='b';halt xs;",0 =>
            Returned(sequence(&[blobs(&[b"a"]),blobs(&[b"b"]),blobs(&[b"a!!"])]));
        dead_parent_live_last_child: "struct Batch {uint[] a;}Batch[] b=[Batch([4,5])];
        uint[] tail=b[0].a;pop(b);push(b,Batch([9]));tail[1]=b[0].a[0];halt tail;",0 =>
            Returned(words(&[4,9]));
        narrow_fields_preserve_neighbors: "struct Flag {bool yes;address who;bool active;}
        Flag[] a=[Flag(false,self(),true)];push(a,a[0]);a[0].who=caller();a[1].active=false;
        a[1].yes=true;halt a;",0 => Returned(sequence(&[
                [vec![0],runtime::USER.to_vec(),vec![1]].concat(),[vec![1],runtime::VM.to_vec(),vec![0]].concat()]));
        shrink_and_reuse_full_width: "uint[] a=[0,~callvalue()];uint[] old=a;pop(a);
        push(a,1<<255);a[0]=a[1]+a[1];halt concat(old,a);",0 =>
            Returned(sequence(&[word(0),vec![255;32],word(0),[vec![128],vec![0;31]].concat()]));
    }

    #[test]
    fn resizing_middle_child_keeps_both_neighbors_and_snapshot() {
        for n in [0,1,19,20,21,31,32,33,63,64,65,255,256,257,1024] {
            let data=(0..n).map(|i|(i*73+11) as u8).collect::<Vec<_>>();
            let src=format!("bytes[] a=['left','old','right'];bytes[] old=a;
            a[callvalue()]={};push(a,a[1]);a[1]=0x;halt concat(old,a);",payload(&data));
            run(&src,&[(1,Returned(blobs(&[b"left",b"old",b"right",b"left",b"",b"right",&data])))]);
        }
    }

    #[test]
    fn growth_across_count_prefix_boundaries_keeps_every_element() {
        for n in [3,4,7,8,15,16,31,32,63,64,127,128,254,255,256,257] {
            let mut xs=(0..n).collect::<Vec<u128>>();
            let src=format!("uint[] a={};uint[] old=a;push(a,callvalue());pop(a);pop(a);
            push(a,999);push(a,callvalue());halt concat(old,a);",array(&xs));
            let mut both=xs.clone();
            xs.pop();
            xs.extend([999,42]);
            both.extend(xs);
            run(&src,&[(42,Returned(words(&both)))]);
        }
    }
}

mod control {
    use super::*;

    cases! {
        snapshot_before_continue: "uint[] a=uint[]();uint[] old=uint[]();uint i=0;
        while{if(i==6){break;}i=i+1;if(i==3){old=a;continue;}push(a,i);}
        old[0]=7;halt concat(old,a);",0 => Returned(words(&[7,2,1,2,4,5,6]));
        break_after_growth: "uint[] a=uint[]();uint i=0;while{if(i==10){break;}push(a,i);
        if(i==callvalue()){break;}i=i+1;}push(a,len(a));halt a;",2 => Returned(words(&[0,1,2,3]));
        inner_break_outer_continue: "uint[] a=uint[]();uint i=0;while{if(i==4){break;}i=i+1;
        if(i==2){continue;}uint j=0;while{if(j==i){break;}push(a,10*i+j);
        if(j==1){break;}j=j+1;}}halt a;",0 => Returned(words(&[10,30,31,40,41]));
        both_branches_change_length: "uint[] a=[99];uint i=0;while{if(i==7){break;}
        if(i%3==2){pop(a);}else{push(a,i);}i=i+1;}halt a;",0 => Returned(words(&[99,0,3,6]));
        guard_depends_on_live_count: "uint[] a=[1,2,3,4,5];uint[] b=uint[]();
        while{if(len(a)==0){break;}push(b,a[len(a)-1]);pop(a);}halt b;",0 =>
            Returned(words(&[5,4,3,2,1]));
        shifted_live_storage: "uint[] a=[1];uint[] b=[2];uint i=0;while{if(i==4){break;}
        push(a,b[i]+1);push(b,a[i+1]+1);i=i+1;}halt concat(a,b);",0 =>
            Returned(words(&[1,3,5,7,9,2,4,6,8,10]));
        block_local_escapes: "uint[] a=uint[]();uint[] b=uint[]();uint i=0;while{if(i==4){break;}
        {uint[] tmp=[i,i+1];a=tmp;if(i==1){b=tmp;}tmp[0]=0;}push(a,i);i=i+1;}
        halt concat(a,b);",0 => Returned(words(&[3,4,3,1,2]));
        interleaved_scratch: "uint[] a=uint[]();bytes[] b=bytes[]();uint i=0;while{if(i==3){break;}
        bytes t=concat(bytes(i),'!');push(a,uint(slice(t,0,32)));push(b,slice(t,32,1));
        b[i]=concat(b[i],bytes(a[i]));i=i+1;}halt b;",0 =>
            Returned(sequence(&[0,1,2].map(|n|bytes(&[vec![33],word(n)].concat()))));
        helper_mutates_same_actual_twice: "fn pair(uint[] x,uint[] y)->(uint[] first,uint[] second){
        push(x,3);y[0]=4;return (x,y);}uint[] a=[1,2];(uint[] p,uint[] q)=pair(a,a);
        p[1]=7;push(q,8);halt concat(a,concat(p,q));",0 => Returned(words(&[1,2,1,7,3,4,2,8]));
        helper_returns_nested_snapshot: "struct R {uint[] data;}fn edit(R r)->R{
        push(r.data,9);return r;}R a=R([3]);R b=edit(a);b.data[0]=7;halt concat(a.data,b.data);",0 =>
            Returned(words(&[3,7,9]));
        recursive_child_keeps_parent: "fn extend(uint[][] a,uint n)->uint[][]{
        if(n==0){return a;}push(a[0],n);uint[][] result=extend(a,n-1);push(result,a[0]);return result;}
        uint[][] seed=[[0]];uint[][] result=extend(seed,3);halt concat(seed,result);",0 =>
            Returned(matrix(&[vec![0],vec![0,3,2,1],vec![0,3,2,1],vec![0,3,2],vec![0,3]]));
        early_return_with_saved_copy: "fn prefix(uint[] a,uint stop)->uint[]{uint i=0;while{
        if(i==stop){return a;}push(a,i);i=i+1;}}uint[] base=[9];uint[] out=prefix(base,callvalue());
        push(base,7);halt concat(base,out);",3 => Returned(words(&[9,7,9,0,1,2]));
        helper_mutation_discarded: "fn drop(uint[][] a){pop(a[0]);push(a,[7]);}
        uint[][] xs=[[1,2]];drop(xs);halt xs;",0 => Returned(matrix(&[vec![1,2]]));
        branch_changes_buffer_kind: "uint[] a=[1,2];uint[] b=[3,4];uint[] out=a;
        if(callvalue()!=0){out=b;}push(out,5);a[0]=7;b[1]=8;halt concat(out,concat(a,b));",1 =>
            Returned(words(&[3,4,5,7,2,3,8]));
    }

    #[test]
    fn conditional_ownership_changes_only_taken_path() {
        let src="uint[] a=[1,2];uint[] saved=[9];if(callvalue()!=0){saved=a;}else{push(a,3);}
        a[1]=5;push(saved,6);halt concat(saved,a);";
        run(src,&[(0,Returned(words(&[9,6,1,5,3]))),(1,Returned(words(&[1,2,6,1,5])))]);
    }

    #[test]
    fn same_filter_with_branch_continue_and_pass_by_value() {
        let cases=[0,1,2,3,7,8,9,16,31,32,33].map(|n|(n,Returned(evens(n))));
        for src in [FILTER,SKIP,HELPER] {run(src,&cases);}
    }

    #[test]
    fn both_loop_exits_keep_the_last_successful_write() {
        let src="uint[] a=[1];uint i=0;while{if(i==callvalue()){break;}push(a,i+2);
        if(len(a)==4){pop(a);break;}i=i+1;}halt a;";
        run(src,&[(0,Returned(words(&[1]))),(1,Returned(words(&[1,2]))),
            (2,Returned(words(&[1,2,3]))),(100,Returned(words(&[1,2,3])))]);
    }

    #[test]
    fn imported_helper_mutates_only_its_copy() {
        let src="import lib from 'edit.mul';uint[][] a=[[1],[2]];uint[][] b=lib.extend(a,callvalue());
        push(a[0],8);pop(b[1]);halt concat(a,b);";
        let code=linked(src,&[("edit.mul","export fn extend(uint[][] a,uint x)->uint[][]{
        push(a[0],x);push(a,a[0]);return a;}")]);
        assert_eq!(execute(&code,5),Returned(matrix(&[vec![1,8],vec![2],vec![1,5],vec![],vec![1,5]])));
    }
}

mod effects {
    use super::*;
    use ethabi::{Token,encode};
    use sha3::{Digest,Keccak256};

    guarded! {
        invalid_after_conditional_pop: "uint[] a=[4,5];if(callvalue()!=0){pop(a);}a[1]=7;halt a;",0 => words(&[4,7]),1;
        nested_helper_bounds: "fn remove(uint[] a)->uint[]{pop(a);return a;}uint[][] m=[[1,2]];
        m[0]=remove(m[0]);m[0][callvalue()]=8;halt m[0];",0 => words(&[8]),1;
        empty_after_pop_and_refill: "uint[] a=[7];pop(a);push(a,9);pop(a);
        if(callvalue()!=0){pop(a);}halt a;",0 => words(&[]),1;
        stale_capacity_is_not_length: "uint[] a=[1,2,3,4];pop(a);pop(a);push(a,8);halt a[callvalue()];",2 => word(8),3;
        empty_child_hidden_by_sibling: "uint[][] a=[[1],uint[]()];pop(a[callvalue()]);halt a[0];",0 => words(&[]),1;
        huge_inner_index: "uint[][] a=[[1]];a[0][callvalue()<<192]=7;halt a[0];",0 => words(&[7]),1;
        dead_overwrite_still_checks_bounds: "uint[] a=[9];a[callvalue()]=1;a=[2];halt a;",0 => words(&[2]),1;
        dead_pop_inside_helper: "fn clear(uint[] a){pop(a);}uint[] a=uint[]();
        if(callvalue()==0){push(a,3);}clear(a);halt 9;",0 => word(9),1;
        post_mutation_slice: "uint[] a=[0,1,2];pop(a);push(a,3);halt slice(a,1,callvalue());",2 => words(&[1,3]),3;
        post_mutation_width_guard: "uint[] a=[3];push(a,callvalue());halt (uint8[]).encode(a);",255 =>
            bytes(&encode(&[Token::Array(vec![Token::Uint(3.into()),Token::Uint(255.into())])])),256;
    }

    cases! {
        invalid_outer_path_skips_rhs: "fn fail()->uint{revert 'rhs';}uint[][] a=[[1]];a[callvalue()][0]=fail();halt a;",1 =>
            Reverted(vec![]);
        invalid_inner_path_skips_rhs: "fn fail()->uint{revert 'rhs';}uint[][] a=[[1]];a[0][callvalue()]=fail();halt a;",1 =>
            Reverted(vec![]);
        valid_path_bubbles_rhs: "fn fail()->uint{revert 'rhs';}uint[][] a=[[1]];a[0][callvalue()]=fail();halt a;",0 =>
            Reverted(bytes(b"rhs"));
        invalid_outer_skips_second_index: "fn bad()->uint{revert 'index';}uint[][] a=[[1]];
        a[callvalue()][bad()]=7;halt a;",1 => Reverted(vec![]);
        overwritten_write_effects: &counter("uint[] a=[0];a[tick()-1]=tick();a[0]=tick();push(a,tick());halt a;"),0 =>
            Returned(words(&[3,4]));
        discarded_child_effects: &counter("uint[][] a=[[1]];push(a[tick()-1],tick());pop(a);halt tick();"),0 =>
            Returned(word(3));
        effectful_nested_path: &counter("struct R {uint[] xs;}R[] a=[R([0,0])];
        a[tick()-1].xs[tick()-1]=tick();push(a[0].xs,tick());halt a[0].xs;"),0 =>
            Returned(words(&[0,3,4]));
        conditional_rhs_once: &counter("uint[] a=uint[]();uint i=0;while{if(i==5){break;}
        if(i%2==0){push(a,tick());}i=i+1;}push(a,tick());halt a;"),0 => Returned(words(&[1,2,3,4]));
        self_push_effect: &counter("uint[] a=[tick()];push(a,a[tick()-2]+tick());push(a,tick());halt a;"),0 =>
            Returned(words(&[1,4,4]));
        zero_trip_does_not_evaluate_rhs: &counter("uint[] a=uint[]();while{if(len(a)==callvalue()){break;}
        push(a,tick());}halt tick();"),0 => Returned(word(1));
        early_revert_preserves_old_snapshot: "uint[][] a=[[7],[8]];uint[][] old=a;
        push(a[0],9);pop(a[1]);revert old;",0 => Reverted(matrix(&[vec![7],vec![8]]));
        full_width_wrap_in_update: "uint[] a=[~callvalue()];a[0]=a[0]+1;push(a,a[0]);halt a;",0 => Returned(words(&[0,0]));
    }

    #[test]
    fn changing_the_array_after_encoding_preserves_call_and_revert_payloads() {
        let src=format!("uint[] a=[1,2];bytes old=(uint256[]).encode(a);pop(a);push(a,callvalue());
        (bool ok,bytes first)=call({},0,old);if(!ok){{revert;}}
        (bool sent,bytes last)=call({},0,(uint256[]).encode(a));if(sent){{revert;}}
        a[0]=99;halt concat(first,last);",literal(&runtime::ECHO),literal(&runtime::FAIL));
        let wire=|n:u128|encode(&[Token::Array(vec![Token::Uint(1.into()),Token::Uint(n.into())])]);
        run(&src,&[(7,Returned(bytes(&[wire(2),wire(7)].concat())))]);
    }

    #[test]
    fn decoded_response_source_and_extracted_child_stay_independent() {
        let wire=encode(&[Token::Array(vec![Token::Array(vec![Token::Uint(5.into())])])]);
        let src=format!("(bool ok,bytes raw)=call({},0,{});if(!ok){{revert;}}
        uint[][] a=(uint256[][]).decode(raw);uint[] old=a[0];push(a[0],7);a[0][0]=9;
        uint[][] b=(uint256[][]).decode(raw);push(b[0],8);halt concat(old,concat(a[0],b[0]));",
            literal(&runtime::ECHO),literal(&wire));
        run(&src,&[(0,Returned(words(&[5,9,7,5,8])))]);
    }

    #[test]
    fn hashing_observes_logical_bytes_only() {
        let src="bytes b='seed';uint i=0;while{if(i==callvalue()){break;}
        b=concat(b,bytes(i));if(i%2==0){b=slice(b,0,len(b)-31);}i=i+1;}halt keccak(b);";
        let cases=[0,1,2,7,16].map(|n|{
            let mut data=b"seed".to_vec();
            for i in 0..n {data.extend_from_slice(&word(i)[..if i%2==0 {1} else {32}]);}
            (n,Returned(bytes(&Keccak256::digest(data))))
        });
        run(src,&cases);
    }
}

mod properties {
    use super::*;
    use proptest::prelude::*;
    use std::fmt::Write;
    use ethabi::{Token,encode};
    use sha3::{Digest,Keccak256};

    fn data() -> impl Strategy<Value=Vec<u8>> {
        prop_oneof![
            0usize..97,
            prop::sample::select(vec![0usize,1,19,20,21,31,32,33,63,64,65,127,128,129]),
        ].prop_flat_map(|n|prop::collection::vec(any::<u8>(),n))
    }

    fn values() -> impl Strategy<Value=Vec<u128>> {
        prop::collection::vec(any::<u128>(),0..10)
    }

    fn tokens(xs: &[u128]) -> Token {
        Token::Array(xs.iter().map(|&v|Token::Uint(v.into())).collect())
    }

    fn history(ops: &[(usize,u8,usize,u16)]) -> (String,Vec<u8>) {
        let mut src=String::from("uint[][] rows=[[1,2],[3],uint[]()];uint[][] saved=rows;");
        let mut rows=vec![vec![1u128,2],vec![3],vec![]];
        let mut saved=rows.clone();
        for &(i,op,seed,x) in ops {
            let other=(i+1)%3;
            let len=rows[i].len();
            match op {
                0 if len>0 => {
                    writeln!(src,"pop(rows[{i}]);").unwrap();
                    rows[i].pop();
                }
                1 if len>0 => {
                    let k=seed%len;
                    writeln!(src,"rows[{i}][{k}]={x};").unwrap();
                    rows[i][k]=x.into();
                }
                2 => {
                    writeln!(src,"rows[{i}]=rows[{other}];").unwrap();
                    rows[i]=rows[other].clone();
                }
                3 => {
                    src.push_str("saved=rows;");
                    saved=rows.clone();
                }
                4 => {
                    writeln!(src,"rows[{i}]=saved[{other}];").unwrap();
                    rows[i]=saved[other].clone();
                }
                5 => {
                    let k=seed%(len+1);
                    writeln!(src,"rows[{i}]=slice(rows[{i}],{k},{});",len-k).unwrap();
                    rows[i]=rows[i][k..].to_vec();
                }
                _ => {
                    writeln!(src,"push(rows[{i}],{x});").unwrap();
                    rows[i].push(x.into());
                }
            }
        }
        src.push_str("halt concat(saved,rows);");
        saved.extend(rows);
        (src,matrix(&saved))
    }

    proptest! {
        #![proptest_config(ProptestConfig {cases:24,max_shrink_iters:24,failure_persistence:None,..Default::default()})]

        #[test]
        fn nested_mutation_history_matches_value_model(
            ops in prop::collection::vec((0usize..3,0u8..8,0usize..32,any::<u16>()),1..17)
        ) {
            let (src,expected)=history(&ops);
            run(&src,&[(0,Returned(expected))]);
        }

        #[test]
        fn runtime_dispatch_matches_stack_model(ops in prop::collection::vec(0u128..6,1..22)) {
            let src=format!("uint[] ops={};uint[] a=[7];uint[] old=a;uint i=0;
            while{{if(i==callvalue()){{break;}}uint op=ops[i];i=i+1;
            if(op==0){{old=a;continue;}}if(op==1){{a=old;continue;}}
            if(op==2&&len(a)>0){{pop(a);continue;}}
            if(op==3&&len(a)>0){{a[0]=i;continue;}}push(a,i);}}halt [old,a];",array(&ops));
            let mut a=vec![7];
            let mut old=a.clone();
            let mut cases=vec![(0,Returned(matrix(&[old.clone(),a.clone()])))];
            for (k,&op) in ops.iter().enumerate() {
                let i=k as u128+1;
                match op {
                    0=>old=a.clone(),
                    1=>a=old.clone(),
                    2 if !a.is_empty()=>{a.pop();},
                    3 if !a.is_empty()=>a[0]=i,
                    _=>a.push(i),
                }
                if k+1==ops.len() || k==ops.len()/2 {
                    cases.push((i,Returned(matrix(&[old.clone(),a.clone()]))));
                }
            }
            run(&src,&cases);
        }

        #[test]
        fn first_invalid_operation_reverts_even_if_output_discarded(ops in prop::collection::vec(any::<bool>(),1..20)) {
            let mut src=String::from("uint[] xs=[0];");
            let mut len=Some(1usize);
            for push in ops {
                if push {
                    src.push_str("push(xs,callvalue());");
                    len=len.map(|n|n+1);
                } else {
                    src.push_str("pop(xs);");
                    len=len.and_then(|n|n.checked_sub(1));
                }
            }
            src.push_str("halt 42;");
            run(&src,&[(7,if len.is_some() {Returned(word(42))} else {Reverted(vec![])})]);
        }

        #[test]
        fn filtered_helper_and_inline_forms_agree(n in 0u128..41) {
            for src in [FILTER,SKIP,HELPER] {run(src,&[(n,Returned(evens(n)))]);}
        }

        #[test]
        fn branch_selects_snapshot_before_independent_edits(a in values(), b in values(), x in any::<u128>()) {
            let src=format!("uint[] a={};uint[] b={};uint[] c=a;if(callvalue()!=0){{c=b;}}
            push(a,5);push(b,7);push(c,{x});halt [a,b,c];",array(&a),array(&b));
            let cases=[0,1].map(|n|{
                let mut c=if n==0 {a.clone()} else {b.clone()};
                c.push(x);
                (n,Returned(matrix(&[[a.clone(),vec![5]].concat(),[b.clone(),vec![7]].concat(),c])))
            });
            run(&src,&cases);
        }

        #[test]
        fn overlapping_children_after_slice_and_concat(xs in values(), seed in 0usize..64, x in any::<u128>()) {
            let k=seed%(xs.len()+1);
            let src=format!("uint[] a={};uint[] b=slice(a,callvalue(),len(a)-callvalue());
            uint[] c=concat(b,b);push(b,{x});push(a,4);push(c,5);halt [a,b,c];",array(&xs));
            let tail=xs[k..].to_vec();
            let result=matrix(&[[xs,vec![4]].concat(),[tail.clone(),vec![x]].concat(),[tail.clone(),tail,vec![5]].concat()]);
            run(&src,&[(k as u128,Returned(result))]);
        }

        #[test]
        fn changing_record_widths_preserves_original(tag in any::<u128>(), xs in values(), a in data(), b in data()) {
            let src=format!("struct Bucket {{uint tag;uint[] cells;bytes memo;}}
            Bucket r=Bucket({tag},{},{});Bucket[] out=[r,r];out[1].memo={};
            push(out[1].cells,callvalue());out[1].tag=8;halt out;",array(&xs),payload(&a),payload(&b));
            let old=bucket(tag,&xs,&a);
            let new=bucket(8,&[xs,vec![17]].concat(),&b);
            run(&src,&[(17,Returned(sequence(&[old,new])))]);
        }

        #[test]
        fn bytes_history_keeps_mixed_width_snapshots(parts in prop::collection::vec(data(),1..8)) {
            let mut src=String::from("bytes b=0x;bytes[] log=bytes[]();");
            let mut b=Vec::new();
            let mut expected=Vec::new();
            for part in parts {
                write!(src,"push(log,b);b=concat(b,{});",payload(&part)).unwrap();
                expected.push(bytes(&b));
                b.extend(part);
            }
            src.push_str("push(log,b);halt log;");
            expected.push(bytes(&b));
            run(&src,&[(0,Returned(sequence(&expected)))]);
        }

        #[test]
        fn replacing_array_fields_keeps_wire_snapshots(xs in values(), ys in values(), tag in any::<u128>()) {
            let src=format!("struct R {{uint n;uint[] values;}}R[] rows=[R({tag},{}),R(0,{})];
            bytes old=(R[]).encode(rows);rows[0].values=rows[1].values;
            push(rows[1].values,callvalue());halt concat(old,(R[]).encode(rows));",array(&xs),array(&ys));
            let wire=|left:&[u128],right:&[u128]|encode(&[Token::Array(vec![
                Token::Tuple(vec![Token::Uint(tag.into()),tokens(left)]),
                Token::Tuple(vec![Token::Uint(0.into()),tokens(right)])])]);
            let result=[wire(&xs,&ys),wire(&ys,&[ys.clone(),vec![9]].concat())].concat();
            run(&src,&[(9,Returned(bytes(&result)))]);
        }

        #[test]
        fn indexing_after_helper_checks_current_count(xs in values(), n in 0usize..14) {
            let src=format!("fn grow(uint[] a)->uint[]{{push(a,7);return a;}}
            uint[] a=grow({});pop(a);a[callvalue()]=8;halt a;",array(&xs));
            let expected=if n<xs.len() {
                let mut out=xs;
                out[n]=8;
                Returned(words(&out))
            } else {Reverted(vec![])};
            run(&src,&[(n as u128,expected)]);
        }

        #[test]
        fn simultaneous_accumulators_survive_unrelated_allocations(n in 0u128..21, divisor in 2u128..7) {
            let src=format!("uint[] a=uint[]();uint[] b=uint[]();uint i=0;while{{if(i==callvalue()){{break;}}
            bytes tmp=concat(bytes(i),'!');uint x=uint(slice(tmp,0,32));
            if(i%{divisor}==0){{push(a,x);}}else{{push(b,x);}}i=i+1;}}halt [a,b];");
            let (a,b):(Vec<_>,Vec<_>)=(0..n).partition(|i|*i%divisor==0);
            run(&src,&[(n,Returned(matrix(&[a,b])))]);
        }

        #[test]
        fn effect_count_tracks_taken_branch(n in 0u128..18, period in 2u128..6) {
            let src=counter(&format!("uint[] a=uint[]();uint i=0;while{{if(i==callvalue()){{break;}}
            if(i%{period}==0){{push(a,tick());}}i=i+1;}}push(a,tick());halt a;"));
            let count=(0..n).filter(|i|i%period==0).count() as u128;
            run(&src,&[(n,Returned(words(&(1..=count+1).collect::<Vec<_>>())))]);
        }

        #[test]
        fn shrink_regrow_hash_matches_logical_payload(data in data(), cut in 0usize..256, suffix in data()) {
            let k=cut%(data.len()+1);
            let src=format!("bytes b={};bytes saved=b;b=slice(b,0,callvalue());
            b=concat(b,{});halt concat(keccak(saved),keccak(b));",payload(&data),payload(&suffix));
            let next=[&data[..k],suffix.as_slice()].concat();
            let expected=[Keccak256::digest(&data).to_vec(),Keccak256::digest(next).to_vec()].concat();
            run(&src,&[(k as u128,Returned(bytes(&expected)))]);
        }
    }
}

mod performance {
    use super::*;
    use proptest::prelude::*;
    use crate::perf::{fixture, Case, Env, Cost, sample, workload};
    use sha3::{Digest, Keccak256};

    const IDENTITY: &str = "0x0000000000000000000000000000000000000004";

    fn check(name: &str, actual: Cost, limit: Cost) {
        let errors=actual.excess(limit);
        assert!(errors.is_empty(),"{name}: {}\nactual {actual:?}, limit {limit:?}",errors.join(", "));
    }

    fn relative(name: &str, actual: Cost, reference: Cost, delta: [u64;6]) {
        check(name,actual,Cost(std::array::from_fn(|i|reference.0[i]+delta[i])));
    }

    fn target(name: &str, gas: u64) {
        let cost=workload(name,None);
        assert!(cost.0[0]<=gas,"{name}: {} tx gas exceeds {gas}",cost.0[0]);
    }

    #[test]
    fn benchmark_growth_at_32() { target("grow/32",600_000); }

    #[test]
    fn benchmark_indexed_mutation_at_32() { target("array_update/32",700_000); }

    #[test]
    fn benchmark_append_at_32() { target("append_words/32",600_000); }

    #[test]
    fn earlier_financial_targets_remain_intact() {
        for (name,gas) in [("reads/16",500_000),("swap_v2",600_000),("swap_v3",300_000),("batch/8",1_500_000)] {
            target(name,gas);
        }
    }

    #[test]
    fn all_benchmark_mutation_sizes_match_both_references() {
        for family in ["grow","append_words","array_update","array_literal"] {
            for n in [0,1,4,16,32] {
                if n==0 && matches!(family,"array_update"|"array_literal") {continue;}
                workload(&format!("{family}/{n}"),None);
            }
        }
    }

    fn marginal(family: &str, gas: u64, literal: bool) {
        let mut previous=workload(&format!("{family}/1"),None);
        let mut old=1;
        for n in [4u64,16,32] {
            let current=workload(&format!("{family}/{n}"),None);
            let extra=n-old;
            let code=if literal {40*extra} else {0};
            let input=if literal {240*extra} else {0};
            relative(&format!("{family}/{old} to {n}"),current,previous,
                [gas*extra+input,gas*extra,code,input,gas*extra/3,128+96*extra]);
            previous=current;
            old=n;
        }
    }

    #[test]
    fn growth_marginal_execution() {marginal("grow",16_000,false);}

    #[test]
    fn byte_append_marginal_execution() {marginal("append_words",16_000,false);}

    #[test]
    fn indexed_write_marginal_execution() {marginal("array_update",19_000,true);}

    fn scale(src: &str, counts: &[u128], expected: impl Fn(u128)->Vec<u8>, gas: u64, live: u64) {
        let code=compile(src);
        let measure=|n:u128| {
            let case=Case {name:format!("mutation n={n}: {src}"),source:src.into(),value:n,
                expected:expected(n),calls:0,revert:false,hand:vec![],native:vec![]};
            Cost::read(&fixture().env.measure(&case,"Mul",Some(&code)).0)
        };
        let first=measure(counts[0]);
        let mut previous=first;
        for pair in counts.windows(2) {
            let n=pair[1];
            let current=measure(n);
            let steps=(n-pair[0]) as u64;
            let cost=gas*steps;
            let peak=first.0[5]+256+live*((n-counts[0]) as u64);
            check(&format!("{src}\n{} to {n} iterations",pair[0]),current,Cost([
                previous.0[0]+cost,previous.0[1]+cost,first.0[2],first.0[3],previous.0[4]+cost/3,peak
            ]));
            previous=current;
        }
    }

    const GROW: &str="uint[] a=uint[]();uint i=0;while{if(i==callvalue()){break;}push(a,i);i=i+1;}halt a;";
    const WRITE: &str="uint[] a=[0,0,0,0];uint i=0;while{if(i==callvalue()){break;}
    if(i%2==0){a[0]=i;}else{a[1]=i;}i=i+1;}halt a;";
    const CHURN: &str="uint[] a=[9];uint i=0;while{if(i==callvalue()){break;}push(a,i);
    if(i%2==0){a[0]=a[1];}pop(a);i=i+1;}halt a;";
    const SNAPSHOT: &str="uint[] a=[0,0];uint[] old=a;uint i=0;while{if(i==callvalue()){break;}
    if(i==3){old=a;}a[i%2]=i;i=i+1;}halt concat(old,a);";
    const NESTED: &str="struct Row {uint[] a;bytes tag;}Row[] rows=[Row([0,0],'a'),Row([0,0],'b')];
    uint i=0;while{if(i==callvalue()){break;}rows[i%2].a[0]=i;i=i+1;}
    halt concat(rows[0].a,rows[1].a);";
    const CYCLES: &[u128]=&[1,8,32,128,512];

    fn pair(n: u128) -> [u128;2] {
        let mut out=[0,0];
        for i in 0..n {out[(i%2) as usize]=i;}
        out
    }

    fn range(n: u128) -> Vec<u8> {words(&(0..n).collect::<Vec<_>>())}

    #[test]
    fn unbounded_growth_charges_only_live_output() {
        scale(GROW,CYCLES,range,18_000,112);
    }

    #[test]
    fn branch_growth_tracks_selected_elements() {
        scale(FILTER,CYCLES,evens,30_000,64);
    }

    #[test]
    fn continue_does_not_pin_discarded_iterations() {
        scale(SKIP,&[1,8,32,128],evens,35_000,64);
    }

    #[test]
    fn helper_growth_has_linear_space_and_time() {
        scale(HELPER,&[1,8,32,96],evens,90_000,96);
    }

    #[test]
    fn conditional_writes_have_fixed_workspace() {
        scale(WRITE,CYCLES,|n|{let [a,b]=pair(n);words(&[a,b,0,0])},46_000,0);
    }

    #[test]
    fn nested_record_updates_do_not_accumulate_old_parents() {
        scale(NESTED,&[1,8,32,96],|n|{let [a,b]=pair(n);words(&[a,0,b,0])},78_000,0);
    }

    #[test]
    fn push_pop_at_constant_length_reuses_space() {
        scale(CHURN,&[1,8,32,128],|n|words(&[pair(n)[0]]),80_000,0);
    }

    #[test]
    fn one_live_snapshot_costs_one_copy() {
        scale(SNAPSHOT,&[4,8,32,128],|n|words(&[pair(3),pair(n)].concat()),52_000,0);
    }

    #[test]
    fn changing_nested_payload_keeps_only_latest_child() {
        let src="struct R {bytes memo;}R[] a=[R(0x)];uint i=0;while{if(i==callvalue()){break;}
        a[0].memo=concat('!',bytes(i));i=i+1;}halt a[0].memo;";
        scale(src,&[1,8,32,128],|n|bytes(&[vec![33],word(n-1)].concat()),85_000,0);
    }

    #[test]
    fn nested_loop_append_linear_in_total_output() {
        let src="uint[] a=uint[]();uint i=0;while{if(i==callvalue()){break;}
        uint j=0;while{if(j==3){break;}push(a,3*i+j);j=j+1;}i=i+1;}halt a;";
        scale(src,&[1,4,16,32],|n|range(3*n),120_000,320);
    }

    #[test]
    fn independent_builders_share_no_mutable_payloads() {
        let src="uint[] a=uint[]();uint[] b=uint[]();uint i=0;while{if(i==callvalue()){break;}
        if(i%2==0){push(a,i);}else{push(b,i);}i=i+1;}halt concat(a,b);";
        scale(src,&[2,8,32,128],|n|{
            let (mut a,b):(Vec<_>,Vec<_>)=(0..n).partition(|i|*i%2==0);
            a.extend(b);
            words(&a)
        },50_000,192);
    }

    #[test]
    fn temporary_abi_frames_do_not_pin_array_history() {
        let src="uint[] a=uint[]();uint i=0;while{if(i==callvalue()){break;}
        bytes tmp=(uint256,bytes).encode(i,'x');(uint x,bytes tag)=(uint256,bytes).decode(tmp);
        if(len(tag)!=1){revert;}push(a,x);i=i+1;}halt a;";
        scale(src,&[1,8,32,64],range,80_000,128);
    }

    #[test]
    fn sparse_writes_do_not_reserve_space_for_untaken_branches() {
        let src="uint[] a=uint[]();uint i=0;while{if(i==callvalue()){break;}
        if(i<2){push(a,i);}i=i+1;}halt a;";
        scale(src,&[2,8,32,128,512],|_|words(&[0,1]),26_000,0);
    }

    #[test]
    fn runtime_record_growth_includes_readback_and_mutation() {
        let src="struct R {uint id;bytes tag;}R[] a=R[]();uint i=0;while{if(i==callvalue()){break;}
        push(a,R(i,'x'));if(i%2==0){a[i].id=i+1;}i=i+1;}halt a;";
        scale(src,&[1,8,16,32],|n|sequence(&(0..n).map(|i|
            bytes(&[word(i+u128::from(i%2==0)),bytes(b"x")].concat())).collect::<Vec<_>>()),225_000,448);
    }

    fn width_independence(len: usize, n: u128) {
        let measure=|width:usize| {
            let src=format!("uint[] a={};uint[] saved=a;uint i=0;while{{if(i==callvalue()){{break;}}
            if(i%2==0){{a[0]=i;}}else{{a[{}]=i;}}i=i+1;}}halt a[0]+a[{}]+saved[0];",
                array(&vec![0;width]),width-1,width-1);
            sample(&src,n,&word(pair(n).iter().sum()),0).0
        };
        let small=measure(2);
        let wide=measure(len);
        let extra=(len-2) as u64;
        relative("fixed number of writes with a retained snapshot",wide,small,
            [20_000+2200*extra,16_000+1800*extra,48*extra,400*extra,5000+540*extra,256+64*extra]);
    }

    #[test]
    fn writes_to_large_shared_array_do_not_copy_each_round() {
        width_independence(128,32);
    }

    fn equivalent(src: &str, control: &str, n: u128, expected: Vec<u8>, per_item: u64) {
        let (cost,effects)=sample(src,n,&expected,0);
        let (reference,other)=sample(control,n,&expected,0);
        assert_eq!(effects,other,"{src}");
        let extra=per_item*n as u64;
        relative(src,cost,reference,[80_000+extra,65_000+extra,1800,15_000,20_000+extra/3,512+32*n as u64]);
    }

    #[test]
    fn conditional_and_continue_have_comparable_cost() {
        equivalent(SKIP,FILTER,32,evens(32),9_000);
    }

    #[test]
    fn helper_and_inline_filter_have_comparable_cost() {
        equivalent(HELPER,FILTER,32,evens(32),45_000);
    }

    #[test]
    fn transfer_rolls_back_after_late_nested_bounds_error() {
        let prefix=fixture().cases["rollback"].source.strip_suffix("revert;").unwrap();
        let src=format!("{prefix}uint[][] a=[[1,2]];uint[] old=a[0];pop(a[0]);
        a[0][len(old)-1]=7;halt a;");
        workload("rollback",Some(&src));
    }

    #[test]
    fn transfer_rolls_back_after_empty_pop() {
        let case=&fixture().cases["rollback"];
        let prefix=case.source.strip_suffix("revert;").unwrap();
        let src=format!("{prefix}uint[] a=[1];pop(a);pop(a);halt a;");
        workload("rollback",Some(&src));
    }

    #[test]
    fn interleaved_calls_only_keep_selected_results() {
        let src=format!("bytes[] a=bytes[]();uint i=0;while{{if(i==callvalue()){{break;}}
        (bool ok,bytes reply)=call({IDENTITY},0,bytes(i));if(!ok){{revert;}}
        if(i%2==0){{push(a,reply);}}i=i+1;}}halt a;");
        for n in [1,8,32] {
            let expected=sequence(&(0..n).filter(|i|i%2==0).map(|i|bytes(&word(i))).collect::<Vec<_>>());
            let cost=sample(&src,n,&expected,n as usize).0;
            assert!(cost.0[5]<=2048+160*n as u64,"{n} calls: {cost:?}");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {cases:12,max_shrink_iters:12,failure_persistence:None,..Default::default()})]

        #[test]
        fn arbitrary_width_update_bound(width in 3usize..97, n in 8u128..49) {
            width_independence(width,n);
        }

        #[test]
        fn arbitrary_branch_and_continue_equivalence(n in 4u128..65) {
            equivalent(SKIP,FILTER,n,evens(n),9_000);
        }

        #[test]
        fn arbitrary_snapshot_lifetime(n in 5u128..81) {
            scale(SNAPSHOT,&[4,n],|k|words(&[pair(3),pair(k)].concat()),52_000,0);
        }

        #[test]
        fn arbitrary_pop_and_refill_cycles(n in 2u128..65) {
            scale(CHURN,&[1,n],|k|words(&[pair(k)[0]]),80_000,0);
        }

        #[test]
        fn arbitrary_density_and_offset(period in 2u128..8, offset in 0u128..8, rounds in 3u128..10) {
            let residue=offset%period;
            let src=format!("uint[] a=uint[]();uint i=0;while{{if(i==callvalue()){{break;}}
            if(i%{period}=={residue}){{push(a,i);}}i=i+1;}}halt a;");
            scale(&src,&[period,period*rounds],|n|words(&(0..n).filter(|i|i%period==residue).collect::<Vec<_>>()),
                32_000,112u64.div_ceil(period as u64));
        }

        #[test]
        fn arbitrary_append_widths(width in prop::sample::select(vec![1usize,19,20,31,32,33,64,65]), n in 4u128..49) {
            let part=(0..width).map(|i|(i*31+5) as u8).collect::<Vec<_>>();
            let src=format!("bytes b=0x;bytes part={};uint i=0;while{{if(i==callvalue()){{break;}}
            if(i%2==0){{b=concat(b,part);}}i=i+1;}}halt b;",payload(&part));
            scale(&src,&[2,n],|k|bytes(&part.repeat(k.div_ceil(2) as usize)),50_000,2*width as u64+16);
        }
    }

    fn workspace(src: &str, sizes: &[u128], expected: impl Fn(u128)->Vec<u8>, bytes_per_iteration: u64) {
        let code=compile(src);
        let peaks=sizes.iter().map(|&n|{
            let case=Case {name:format!("workspace at {n}: {src}"),source:src.into(),value:n,
                expected:expected(n),calls:0,revert:false,hand:vec![],native:vec![]};
            Cost::read(&fixture().env.measure(&case,"Mul",Some(&code)).0).0[5]
        }).collect::<Vec<_>>();
        for (&n,&peak) in sizes.iter().zip(&peaks) {
            let limit=peaks[0]+256+bytes_per_iteration*(n-sizes[0]) as u64;
            assert!(peak<=limit,"{n} iterations: {peak} B exceeds {limit} B; {sizes:?} -> {peaks:?} B\n{src}");
        }
    }

    #[test]
    fn memory_for_retained_snapshot_plateaus() {
        workspace(SNAPSHOT,&[4,8,32,128],|n|words(&[pair(3),pair(n)].concat()),0);
    }

    #[test]
    fn memory_for_nested_overwrites_plateaus() {
        workspace(NESTED,&[2,8,32,96],|n|{let [a,b]=pair(n);words(&[a,0,b,0])},0);
    }

    #[test]
    fn memory_for_alternating_growth_and_shrink_plateaus() {
        workspace(CHURN,&[2,8,32,128],|n|words(&[pair(n)[0]]),0);
    }

    #[test]
    fn memory_for_selected_values_tracks_live_count() {
        workspace(FILTER,&[2,8,32,128],evens,64);
    }

    #[test]
    fn repeated_hashing_keeps_one_current_buffer() {
        let src="bytes b=0x;bytes last=0x;uint i=0;while{if(i==callvalue()){break;}
        b=concat(b,bytes(i));last=keccak(b);i=i+1;}halt last;";
        workspace(src,&[1,8,32,128],|n|{
            let packed=(0..n).flat_map(word).collect::<Vec<_>>();
            bytes(&Keccak256::digest(packed))
        },96);
    }

    #[test]
    fn word_append_and_buffer_replacement_preserve_full_payload() {
        let src="bytes b=0x;uint i=0;while{if(i==callvalue()){break;}
        b=concat(b,bytes(i));i=i+1;}halt b;";
        scale(src,CYCLES,|n|bytes(&(0..n).flat_map(word).collect::<Vec<_>>()),18_000,112);
    }

    #[test]
    fn detached_argument_drives_exact_transfer_and_state_changes() {
        let case=&fixture().cases["transfer"];
        let (prefix,call)=case.source.split_once("(bool sent,bytes reply)").unwrap();
        let edited=call.replacen("encode(caller(),callvalue())","encode(caller(),saved[0])",1);
        assert_ne!(call,edited,"transfer fixture must consume the snapshot");
        let src=format!("{prefix}uint[] amounts=[callvalue()];uint[] saved=amounts;
        amounts[0]=0;push(amounts,9);(bool sent,bytes reply){edited}");
        workload("transfer",Some(&src));
    }

    #[test]
    fn mutated_record_drives_exact_transfer_and_state_changes() {
        let case=&fixture().cases["transfer"];
        let (prefix,call)=case.source.split_once("(bool sent,bytes reply)").unwrap();
        let edited=call.replacen("encode(caller(),callvalue())","encode(caller(),orders[0].amount)",1);
        assert_ne!(call,edited,"transfer fixture must consume the updated record");
        let src=format!("{prefix}struct Order {{uint amount;}}Order[] orders=[Order(0)];
        orders[0].amount=callvalue();(bool sent,bytes reply){edited}");
        workload("transfer",Some(&src));
    }

    mod budget_checks {
        include!("common/cost.rs");
    }
}

