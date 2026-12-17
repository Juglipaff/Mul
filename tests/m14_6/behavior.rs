use super::*;
use sha3::{Digest,Keccak256};

cases! {
    empty_growth: "uint[] a=uint[]();push(a,callvalue());push(a,0);halt a;", 7 => Returned(words(&[7,0]));
    pop_to_empty: "uint[] a=[1,2];pop(a);pop(a);halt a;", 0 => Returned(words(&[]));
    reuse_after_pop: "uint[] a=[1,2,3];pop(a);pop(a);push(a,callvalue());halt a;", 5 => Returned(words(&[1,5]));
    self_read_before_growth: "uint[] a=[7];push(a,a[len(a)-1]+len(a));push(a,a[0]+a[1]);halt a;", 0 => Returned(words(&[7,8,15]));
    indexed_read_modify_write: "uint[] a=[2,3,5];a[callvalue()]=a[0]+a[callvalue()];halt a;", 1 => Returned(words(&[2,5,5]));
    full_width_elements: "uint[] a=[0];a[0]=~callvalue();push(a,1<<255);halt a;", 0 =>
        Returned(sequence(&[vec![255;32],[vec![128],vec![0;31]].concat()]));
    signed_elements: "sint[] xs=[-1,-2];pop(xs);push(xs,-sint(callvalue()));halt xs;", 3 =>
        Returned(sequence(&[vec![255;32],[vec![255;31],vec![253]].concat()]));
    bool_elements: "bool[] a=[true,false];push(a,!a[0]);a[1]=true;halt a;", 0 =>
        Returned(sequence(&[vec![1],vec![1],vec![0]]));
    address_elements: "address[] a=[caller()];push(a,self());push(a,a[0]);pop(a);halt a;", 0 =>
        Returned(sequence(&[runtime::USER.to_vec(),runtime::VM.to_vec()]));
    mixed_dynamic_widths: "bytes[] a=['a',0x,'long'];a[0]='bigger';a[2]=0x;push(a,0x00ff);halt a;", 0 =>
        Returned(blobs(&[b"bigger",b"",b"",&[0,255]]));
    fixed_array_shrinking_fields: "bytes[3] a=['abc','def','ghi'];a[0]=0x;a[1]='longer';halt a;", 0 =>
        Returned(bytes(&[bytes(b""),bytes(b"longer"),bytes(b"ghi")].concat()));
    adjacent_values_survive_growth: "bytes pre='L';uint[] a=[3];bytes post='R';uint n=callvalue();
        push(a,n);push(a,7);pop(a);halt concat(pre,concat(bytes(a[1]),post));", 8 =>
        Returned(bytes(&[vec![76],word(8),vec![82]].concat()));
    independent_interleaved_arrays: "uint[] a=[2];uint[] b=[7];push(a,b[0]);push(b,a[0]);pop(a);push(a,b[1]);halt concat(a,b);", 0 =>
        Returned(words(&[2,2,7,2]));
    snapshot_before_append: "uint[] a=[1,2];uint[] old=a;push(a,3);old[1]=9;halt concat(old,a);", 0 => Returned(words(&[1,9,1,2,3]));
    snapshot_before_pop: "uint[] a=[3,5];uint[] old=a;pop(a);push(a,7);halt concat(a,old);", 0 => Returned(words(&[3,7,3,5]));
    snapshot_before_write: "uint[] a=[2,4];uint[] b=a;uint[] c=b;a[0]=1;b[1]=3;halt concat(concat(a,b),c);", 0 =>
        Returned(words(&[1,4,2,3,2,4]));
    reassignment_releases_only_new_owner: "uint[] a=[1,2];uint[] b=a;a=[9];push(b,a[0]);a[0]=8;halt concat(b,a);", 0 =>
        Returned(words(&[1,2,9,8]));
    repeated_inner_reference: "uint[] row=[1,2];uint[][] grid=[row,row];push(grid[0],3);grid[1][0]=7;halt grid;", 0 =>
        Returned(sequence(&[words(&[1,2,3]),words(&[7,2])]));
    nested_append_from_sibling: "uint[][] a=[[1],[2,3]];push(a,a[1]);pop(a[1]);push(a[2],4);halt a;", 0 =>
        Returned(sequence(&[words(&[1]),words(&[2]),words(&[2,3,4])]));
    nested_struct_snapshot: "struct Row {uint[] cells;bytes label;}Row x=Row([1],'x');Row[] a=[x,x];
        push(a[0].cells,7);a[1].label='yy';halt a;", 0 =>
        Returned(sequence(&[bytes(&[words(&[1,7]),bytes(b"x")].concat()),bytes(&[words(&[1]),bytes(b"yy")].concat())]));
    struct_field_replacement: "struct S {bytes[] values;uint tag;}S a=S(['x','y'],7);S b=a;
        pop(a.values);push(b.values,'z');a.values[0]='q';halt concat(a.values,b.values);", 0 =>
        Returned(blobs(&[b"q",b"x",b"y",b"z"]));
    self_concat_array: "uint[] a=[1,2];a=concat(a,a);a[1]=8;halt a;", 0 => Returned(words(&[1,8,1,2]));
    concat_empty_copy: "uint[] a=[5,6];uint[] b=concat(uint[](),a);b[0]=0;push(a,9);halt concat(a,b);", 0 =>
        Returned(words(&[5,6,9,0,6]));
    concat_nested_is_independent: "uint[][] a=[[3]];uint[][] b=concat(a,a);push(b[0],5);a[0][0]=9;halt concat(a,b);", 0 =>
        Returned(sequence(&[words(&[9]),words(&[3,5]),words(&[3])]));
    overlapping_slices: "uint[] a=[1,2,3,4];uint[] b=slice(a,0,3);uint[] c=slice(a,1,3);
        b[1]=0;c[0]=9;a[1]=7;halt concat(a,concat(b,c));", 0 => Returned(words(&[1,7,3,4,1,0,3,9,3,4]));
    full_slice_snapshot: "uint[] a=[3,4];uint[] b=slice(a,0,len(a));pop(b);a[0]=7;halt concat(a,b);", 0 =>
        Returned(words(&[7,4,3]));
    slice_to_self_then_append: "uint[] a=[1,2,3];a=slice(a,1,2);push(a,a[0]);halt a;", 0 => Returned(words(&[2,3,2]));
    fixed_slice_can_grow: "uint[3] a=[8,9,10];uint[] b=slice(a,1,2);push(b,11);a[1]=3;halt b;", 0 => Returned(words(&[9,10,11]));
    empty_slice_can_grow: "uint[] a=[2];uint[] b=slice(a,1,0);push(b,4);halt concat(a,b);", 0 => Returned(words(&[2,4]));
    nested_slice_copy: "uint[][] a=[[4],[5,6]];uint[][] b=slice(a,1,1);pop(b[0]);a[1][0]=8;halt concat(a,b);", 0 =>
        Returned(sequence(&[words(&[4]),words(&[8,6]),words(&[5])]));
    bytes_self_append: "bytes b=0x00ff;bytes old=b;b=concat(b,b);b=concat(b,old);halt b;", 0 => Returned(bytes(&[0,255,0,255,0,255]));
    bytes_prepend: "bytes b='cd';b=concat('ab',b);b=concat(0x,b);halt b;", 0 => Returned(bytes(b"abcd"));
    byte_slice_snapshot: "bytes b='abcde';bytes c=slice(b,1,3);b=concat(slice(b,3,2),b);halt concat(c,b);", 0 => Returned(bytes(b"bcddeabcde"));
    chained_slice: "halt slice(slice('abcdefgh',2,5),1,3);", 0 => Returned(bytes(b"def"));
    append_utf8_bytes: "bytes b='я';b=concat(b,'🦀');halt slice(b,1,3);", 0 => Returned(bytes(&[0x8f,0xf0,0x9f]));
    logical_equality_after_pop: "uint[] a=[1,2,3];pop(a);uint[] b=[1,2];halt a==b;", 0 => Returned(vec![1]);
    hash_only_live_payload: "bytes a='abcdef';a=slice(a,1,2);a=concat(a,'!');halt keccak(a);", 0 =>
        Returned(bytes(&Keccak256::digest(b"bc!")));
    abi_after_pop: "uint[] a=[7,8,9];pop(a);a[0]=callvalue();halt (uint256[]).encode(a);", 5 =>
        Returned(bytes(&ethabi::encode(&[ethabi::Token::Array(vec![ethabi::Token::Uint(5.into()),ethabi::Token::Uint(8.into())])])));
    composite_revert: "bytes[] xs=['x','y'];pop(xs);push(xs,'zz');revert xs;", 0 => Reverted(blobs(&[b"x",b"zz"]));
}

#[test]
fn prefix_and_payload_cross_word_and_byte_boundaries() {
    for n in [0usize,1,19,20,31,32,33,63,64,65,255,256,257,1024,4096] {
        let data: Vec<_> = (0..n).map(|i| (i*73+19) as u8).collect();
        let src = format!("bytes a={};bytes b=concat(0xff,a);b=concat(b,0x00);halt slice(b,1,callvalue());",literal(&data));
        run(&src,&[(n as u128,Returned(bytes(&data))),((n+1) as u128,Returned(bytes(&[data,vec![0]].concat())))]);
    }
}

#[test]
fn element_counts_cross_single_byte_boundary() {
    for n in [255usize,256,257] {
        let values: Vec<_> = (0..n as u128).collect();
        let src = format!("uint[] xs={};push(xs,999);pop(xs);halt xs;",array(&values));
        run(&src,&[(0,Returned(words(&values)))]);
    }
}
