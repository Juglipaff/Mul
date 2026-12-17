use super::*;

cases! {
    live_operands_on_both_sides: &format!("{SUM}uint x=callvalue();
        halt (x+3)*sum(x)+sum(x+1)*(x+1);"),4 => Returned(word(7*10+15*5));
    child_used_as_next_argument: &format!("{SUM}halt sum(sum(callvalue()))+sum(2);"),3 => Returned(word(24));
    noncommutative_unwind: "fn walk(uint n)->uint{if(n==0){return 7;}
        uint left=n*100;uint child=walk(n-1);return left-child;}halt walk(callvalue());",4 => Returned(word(207));
    nested_locals_and_pending_values: &format!("{NESTED}fn combine(uint n)->uint{{
        uint a=outer(n);uint b=outer(n+1);return 100*a+b+n;}}halt combine(4);"),0 =>
        Returned(word(21*100+25+4));
    deep_tail_rotation: "fn rotate(uint n,uint x,uint y,uint z)->uint{
        if(n==0){return x*100+y*10+z;}return rotate(n-1,y,z,x);}halt rotate(callvalue(),1,2,3);",31 =>
        Returned(word(231));
    same_actual_in_multiple_slots: "fn swap(uint n,uint a,uint b)->uint{
        if(n==0){return 100*a+b;}a=a+1;return swap(n-1,b,a);}halt swap(3,callvalue(),callvalue());",7 =>
        Returned(word(809));
    tail_and_non_tail_together: &format!("{TAIL}fn walk(uint n)->uint{{
        if(n==0){{return 0;}}uint x=fold(n,0);return x+walk(n-1);}}halt walk(callvalue());"),5 =>
        Returned(word(35));
    mutual_unwind_preserves_locals: "fn a(uint n)->uint{if(n==0){return 1;}uint x=10*n;return x+b(n-1);}
        fn b(uint n)->uint{if(n==0){return 2;}uint y=n;return y+a(n-1);}halt a(4);",0 => Returned(word(65));
    mutual_different_arities: "fn a(uint n,uint x)->uint{if(n==0){return x;}return b(n-1,x,2);}
        fn b(uint n,uint x,uint k)->uint{if(n==0){return x+k;}return a(n-1,x*k);}
        halt a(callvalue(),5);",5 => Returned(word(22));
    changing_return_widths: "fn choose(uint n)->address{if(n==0){return caller();}if(flag(n-1)){return self();}return caller();}
        fn flag(uint n)->bool{if(n==0){return true;}return choose(n-1)==caller();}
        address a=choose(1);bool b=flag(2);halt concat(bytes(a),bytes(b));",0 =>
        Returned(bytes(&[runtime::VM.to_vec(),vec![0]].concat()));
    wrapping_full_word: "fn f(uint n,uint x)->uint{if(n==0){return x;}return f(n-1,x+1);}
        halt f(3,~callvalue());",0 => Returned(word(2));
    signed_unwind: "fn f(uint n,sint x)->sint{if(n==0){return x;}return f(n-1,x-sint(1))+sint(n);}
        halt f(3,-5);",0 => Returned([vec![255;31],vec![254]].concat());
    zero_argument_nested: &format!("{SUM}fn read()->uint{{uint x=callvalue();return sum(x)+x;}}
        halt read()*10+read();"),4 => Returned(word(154));
    early_return_inside_loop: "fn seek(uint n)->uint{uint i=0;while{if(i==n){return i;}
        if(i==3){return 10+seek(n-3);}i=i+1;}}halt seek(callvalue())+seek(2);",8 => Returned(word(24));
    explicit_and_implicit_void: "fn check(uint n){if(n==0){return;}check(n-1);if(n%2==0){return;}}
        fn parent(uint n)->uint{uint x=n+7;check(n);return x;}halt parent(9);",0 => Returned(word(16));
    recursive_tuple_unpack: "fn pair(uint n)->(uint x,uint y){if(n==0){return (1,2);}
        (uint a,uint b)=pair(n-1);return (b,a+b);} (uint l,uint r)=pair(5);halt l*100+r;",0 =>
        Returned(word(1321));
    multiple_tuple_calls_keep_first_results: "fn split(uint n)->(uint x,uint y,bool odd){
        if(n==0){return (0,0,false);}(uint a,uint b,bool bit)=split(n-1);
        return (a+n,b+1,!bit);} (uint x,uint y,bool p)=split(4);(uint z,uint w,bool q)=split(3);
        if(p||!q){revert;}halt [x,y,z,w];",0 => Returned(words(&[10,4,6,3]));
    tuple_reordering_and_parameter_overwrite: "fn cycle(uint n,uint x,uint y)->(uint p,uint q){
        if(n==0){return (x,y);}(uint a,uint b)=cycle(n-1,y,x+1);return (b,a);}
        (uint u,uint v)=cycle(3,5,9);halt [u,v];",0 => Returned(words(&[7,10]));
    active_outer_loop_survives_reentry: &format!("{SUM}uint i=0;uint total=0;while{{if(i==7){{break;}}
        i=i+1;if(i%2==0){{continue;}}total=total+sum(i);if(i==5){{break;}}}}halt total;"),0 => Returned(word(22));
}

#[test]
fn base_case_and_recursive_paths_share_one_binary() {
    let cases=[0,1,2,3,8,16,32,64].map(|n|(n,Returned(word(triangle(n)))));
    run(&format!("{SUM}halt sum(callvalue());"),&cases);
    run(&format!("{TAIL}halt fold(callvalue(),0);"),&cases);
}

#[test]
fn odd_even_cycles_enter_from_both_sides() {
    let cases=[0,1,2,7,8,31,32].map(|n|(n,Returned(bytes(&[(n%2==0) as u8,(n%2==1) as u8]))));
    run(&format!("{MUTUAL}halt concat(bytes(even(callvalue())),bytes(odd(callvalue())));"),&cases);
}

#[test]
fn siblings_resume_the_right_continuation() {
    let cases=(0..=5).map(|n|(n,Returned(word((1u128<<(n+1))-1)))).collect::<Vec<_>>();
    run(&format!("{TREE}halt tree(callvalue());"),&cases);
}

#[test]
fn imported_recursive_helper_resumes_local_caller() {
    let src="import m from 'sum.mul';fn twice(uint x)->uint{
        uint left=m.sum(x);uint right=m.sum(x+1);return left*100+right;}halt twice(callvalue());";
    let code=linked(src,&[("sum.mul",&format!("export {SUM}"))]);
    assert_eq!(execute(&code,5),Returned(word(1521)));
}
