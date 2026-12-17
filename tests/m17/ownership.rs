use super::*;

fn array(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = (items.len() as u32).to_le_bytes().to_vec();
    for item in items { out.extend(framed(item)); }
    out
}

#[test]
fn returned_siblings_and_input_have_independent_storage() {
    campaign("m17-siblings", (prop::collection::vec(any::<u8>(), 0..65),
        prop::collection::vec(any::<u8>(), 0..65)).prop_map(|(a, b)| {
        let src = format!("fn pair(bytes[] arg)->(bytes[] x,bytes[] y){{return (arg,arg);}}
            bytes[] original=[{}];(bytes[] left,bytes[] right)=pair(original);
            left[0]={};push(right,left[0]);left[0]='end';
            halt concat(original,concat(left,right));", literal(&a), literal(&b));
        example(src, 0, false, array(&[a.clone(), b"end".to_vec(), a, b]))
    }));
}

#[test]
fn branch_selected_nested_aliases_keep_prior_versions() {
    campaign("m17-records", (0u64..2, prop::collection::vec(any::<u8>(), 0..68))
        .prop_map(|(side, bytes)| {
            let src = format!("struct Pair {{bytes[] left;bytes[] right;}}
                bytes[] a=['a','b'];Pair p=Pair(a,a);bytes[] snap=p.left;
                if(callvalue()==1){{p.right[0]='r';snap=p.right;}}
                p.right[0]={};p.left[1]='l';a[0]='x';
                halt concat(concat(snap,p.left),concat(p.right,a));", literal(&bytes));
            let first = if side == 0 { b'a' } else { b'r' };
            example(src, side, false, array(&[vec![first], vec![98], vec![97], vec![108],
                bytes, vec![98], vec![120], vec![98]]))
        }));
}

#[test]
fn snapshots_escape_iteration_scratch_storage() {
    campaign("m17-snapshots", (0u64..10, 1usize..18).prop_map(|(n, width)| {
        let suffix = vec![0xff; width];
        let src = format!("bytes current=0x;bytes[] saved=bytes[]();uint i=0;
            while{{if(i==callvalue()){{break;}}current=concat(current,{});
                push(saved,current);i=i+1;if(i%2==0){{continue;}}
                current=concat(current,'x');}}halt saved;", literal(&suffix));
        let mut cur = Vec::new();
        let mut saved = Vec::new();
        for i in 1..=n {
            cur.extend_from_slice(&suffix);
            saved.push(cur.clone());
            if i % 2 == 1 { cur.push(b'x'); }
        }
        example(src, n, false, array(&saved))
    }));
}

#[test]
fn generated_copy_overwrite_and_rebind_sequences() {
    let edit = (0usize..3, 0usize..3, 0u8..4, any::<u8>());
    campaign("m17-rebind", prop::collection::vec(edit, 1..12).prop_map(|edits| {
        let mut src = String::from("uint[] a=[1];uint[] b=a;uint[] c=b;");
        let mut model = [vec![1u128], vec![1], vec![1]];
        let names = ["a", "b", "c"];
        for (dst, from, op, n) in edits {
            let (x, y) = (names[dst], names[from]);
            match op {
                0 => {
                    src.push_str(&format!("{x}={y};"));
                    model[dst] = model[from].clone();
                }
                1 => {
                    src.push_str(&format!("push({x},{y}[0]);"));
                    let item = model[from][0];
                    model[dst].push(item);
                }
                2 if model[dst].len() > 1 => {
                    src.push_str(&format!("pop({x});"));
                    model[dst].pop();
                }
                _ => {
                    src.push_str(&format!("{x}[0]={y}[0]+{n};"));
                    model[dst][0] = model[from][0] + n as u128;
                }
            }
        }
        src.push_str("halt concat(a,concat(b,c));");
        let values = model.concat();
        let mut payload = (values.len() as u32).to_le_bytes().to_vec();
        payload.extend(values.into_iter().flat_map(word));
        example(src, 0, false, payload)
    }));
}

#[test]
fn bounds_fact_cannot_follow_rebinding_or_shrink() {
    for change in ["pop(a);", "a=[7];", "if(callvalue()>0){pop(a);}"] {
        let src = format!("uint[] a=[1,2];uint i=callvalue();if(i>=len(a)){{halt 0;}}
            uint saved=a[i];{change}halt saved+a[i];");
        check(&example(src, 1, true, vec![]));
    }
}

#[test]
fn denominator_fact_expires_after_assignment() {
    check(&example("uint x=callvalue();if(x==0){halt 0;}uint n=10/x;
        x=x-1;halt n+10/x;", 1, true, vec![]));
}
