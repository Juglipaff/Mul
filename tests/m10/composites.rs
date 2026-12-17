use super::*;

pub(super) const NODE: &str = "struct Node {uint id; Node[] children;}";

pub(super) fn node(id: u128, children: &[Vec<u8>]) -> Vec<u8> {
    bytes(&[word(id), prefix(children.len(), &children.concat())].concat())
}

pub(super) fn tree(body: &str) -> Vec<u8> {
    child_compile(&format!("{NODE} {body}"))
}

#[test]
fn recursive_leaf_has_finite_serialization() {
    let code = tree("halt Node(callvalue(),Node[]());");
    assert_eq!(execute(&code, 9), Returned(node(9, &[])));
}

#[test]
fn recursive_tree_preserves_siblings_and_depth() {
    let code = tree("Node leaf=Node(3,Node[]()); Node branch=Node(2,[leaf]);
        halt Node(1,[branch,Node(4,Node[]())]);");
    let branch = node(2, &[node(3, &[])]);
    assert_eq!(execute(&code, 0), Returned(node(1, &[branch, node(4, &[])])));
}

#[test]
fn recursive_value_in_revert_uses_same_layout() {
    let code = tree("revert Node(1,[Node(2,Node[]())]);");
    assert_eq!(execute(&code, 0), Reverted(node(1, &[node(2, &[])])));
}

#[test]
fn recursive_equality_compares_all_descendants() {
    let code = tree("Node a=Node(1,[Node(2,Node[]())]);
        Node b=Node(1,[Node(callvalue(),Node[]())]); halt a==b;");
    assert_eq!(execute(&code, 2), Returned(vec![1]));
    assert_eq!(execute(&code, 3), Returned(vec![0]));
}

#[test]
fn recursive_equality_distinguishes_child_count() {
    let code = tree("Node a=Node(1,Node[]());Node b=a;push(b.children,a);halt a!=b;");
    assert_eq!(execute(&code, 0), Returned(vec![1]));
}

#[test]
fn recursive_copy_mutation_preserves_original_descendant() {
    let code = tree("Node a=Node(1,[Node(2,Node[]())]); Node b=a;
        b.children[0].id=9; push(b.children,Node(3,Node[]())); halt a;");
    assert_eq!(execute(&code, 0), Returned(node(1, &[node(2, &[])])));
}

#[test]
fn recursive_array_return_has_count_then_framed_elements() {
    let code = tree("Node[] xs=Node[]();push(xs,Node(5,Node[]()));halt xs;");
    assert_eq!(execute(&code, 0), Returned(prefix(1, &node(5, &[]))));
}

#[test]
fn mutually_recursive_field_layout_terminates_at_empty_sequence() {
    let code = child_compile("struct A {B b;} struct B {A[] back;} halt A(B(A[]()));");
    assert_eq!(execute(&code, 0), Returned(bytes(&bytes(&prefix(0, &[])))));
}

#[test]
fn recursive_functions_can_traverse_recursive_values() {
    let code = tree("fn sum(Node n)->uint{
        uint total=n.id; uint i=0;
        while{if(i==len(n.children)){break;} total=total+sum(n.children[i]); i=i+1;}
        return total;
    }
    Node x=Node(1,[Node(2,[Node(3,Node[]())]),Node(4,Node[]())]); halt sum(x);");
    assert_eq!(execute(&code, 0), Returned(word(10)));
}

#[test]
fn serialization_uses_runtime_depth() {
    let code = tree("Node root=Node(0,Node[]()); uint i=0;
        while{if(i==callvalue()){break;} i=i+1; root=Node(i,[root]);} halt root;");
    for depth in [0, 1, 4, 9] {
        let mut expected = node(0, &[]);
        for id in 1..=depth {
            expected = node(id, &[expected]);
        }
        assert_eq!(execute(&code, depth), Returned(expected));
    }
}

cases! {
    dynamic_locals_across_continue_and_break: "uint i=0; bytes out=0x;
        while{bytes part=concat('abc',out); if(i==callvalue()){break;}
        i=i+1; if(i%2==0){continue;} out=concat(out,slice(part,0,1));} halt out;", 7 => Returned(bytes(b"aaaa"));
    nested_return_preserves_dynamic_arguments: "fn f(bytes x,uint n)->bytes{
        if(n==0){return x;} bytes suffix=slice(x,0,1);
        return concat(f(concat(x,'b'),n-1),suffix);}
        halt f('a',callvalue());", 4 => Returned(bytes(b"abbbbaaaa"));
    fixed_array_of_dynamic_structs: "struct S {bytes b;} S[2] a=[S('a'),S('bc')]; halt a;", 0 =>
        Returned(bytes(&[bytes(&bytes(b"a")),bytes(&bytes(b"bc"))].concat()));
    independent_copies_after_nested_pop: "uint[][] a=[[1,2],[3]];uint[][] b=a;pop(b[0]);halt a[0][1];", 0 => Returned(word(2));
    array_update_reads_old_rhs: "bytes[] a=['a','bc'];a[0]=concat(a[1],a[0]);halt a[0];", 0 => Returned(bytes(b"bca"));
    dynamic_tuple_across_recursive_calls: "fn f(uint n,bytes b)->(uint k,bytes out){
        if(n==0){return (1,b);} (uint x,bytes y)=f(n-1,concat(b,'x'));return (x+1,y);}
        (uint steps,bytes data)=f(callvalue(),0x); halt steps*10+len(data);", 5 => Returned(word(65));
}
