use super::*;

macro_rules! programs {
    ($($name:ident: $source:expr, $value:expr => $expected:expr);+ $(;)?) => {
        $(
            #[test]
            fn $name() {
                check_program($source, $value, $expected);
            }
        )+
    };
}

programs! {
    empty_source: "", 0 => Returned(vec![]);
    whitespace_only: " \n\t\r\n", 0 => Returned(vec![]);
    comments_only: "// 🦀\n/**/", 0 => Returned(vec![]);
    declaration_only: "export fn f(){revert;}", 0 => Returned(vec![]);
    implicit_exit: "uint n=callvalue(); n=n+1;", 12 => Returned(vec![]);
    no_final_newline: "halt 42;", 0 => Returned(word(42));
    leading_bom: "\u{feff}halt 9;", 0 => Returned(word(9));
    embedded_bom_is_data: "halt 'x\u{feff}y';", 0 => Returned(bytes("x\u{feff}y".as_bytes()));
    utf8_text: "halt 'λ🦀';", 0 => Returned(bytes("λ🦀".as_bytes()));
    nul_in_payload: "halt 'a\0b';", 0 => Returned(bytes(b"a\0b"));
    raw_byte_payload: "halt 0x00ff80000a0d;", 0 => Returned(bytes(&[0,255,128,0,10,13]));
    boolean: "halt callvalue()>2;", 3 => Returned(vec![1]);
    signed: "halt -1;", 0 => Returned(vec![255;32]);
    max_uint: "halt 115792089237316195423570985008687907853269984665640564039457584007913129639935;", 0 => Returned(vec![255;32]);
    address: "halt caller();", 0 => Returned(runtime::USER.to_vec());
    empty_revert: "revert;", 0 => Reverted(vec![]);
    revert_reason: "revert 'stop';", 0 => Reverted(bytes(b"stop"));
    runtime_guard: "halt 1/callvalue();", 0 => Reverted(vec![]);
    short_circuit: "halt callvalue()==0 || 1/callvalue()==1;", 0 => Returned(vec![1]);
    precedence: "halt 2+callvalue()*3**2;", 5 => Returned(word(47));
    lexical_scopes: "uint x=3; { uint y=callvalue(); x=x*y; } halt x;", 7 => Returned(word(21));
    loop_and_branch: "uint x=0; while{if(x==callvalue()){break;} x=x+1;} halt x;", 6 => Returned(word(6));
    forward_reference: "halt f(callvalue()); fn f(uint x)->uint{return x+1;}", 7 => Returned(word(8));
    recursive_call: "fn f(uint n)->uint{if(n==0){return 1;} return n*f(n-1);} halt f(callvalue());", 5 => Returned(word(120));
    overload_resolution: "fn f(bool x)->uint{return 3;} fn f(uint x)->uint{return x;} halt f(true)+f(callvalue());", 5 => Returned(word(8));
    tuple_return: "fn f()->(bytes x,bool y){return ('yes',true);} (bytes b,bool ok)=f(); if(ok){halt b;} revert;", 0 => Returned(bytes(b"yes"));
    mutable_struct: "struct P {uint n;bytes b;} P p=P(1,'a'); p.b='xyz'; halt p.n+len(p.b);", 0 => Returned(word(4));
    nested_arrays: "uint[][] a=[[1],[2,3]]; push(a[0],7); halt a[0][1]+a[1][0];", 0 => Returned(word(9));
    dynamic_copy: "bytes x='abc'; bytes y=x; x=concat(x,'d'); halt y;", 0 => Returned(bytes(b"abc"));
    abi_roundtrip: "bytes raw=(uint256,bytes).encode(callvalue(),'abc'); (uint n,bytes b)=(uint256,bytes).decode(raw); halt n+len(b);", 8 => Returned(word(11));
    external_call: &format!("(bool ok,bytes b)=call(0x{},0,'msg'); if(!ok){{revert;}} halt b;",revm::primitives::hex::encode(runtime::ECHO)), 0 => Returned(bytes(b"msg"));
    external_revert: &format!("(bool ok,bytes b)=call(0x{},0,'bad'); if(!ok){{revert b;}} halt;",revm::primitives::hex::encode(runtime::FAIL)), 0 => Reverted(bytes(b"bad"));
    create_result: "(bool ok,address deployed)=create(0,0x60015ff3); if(!ok){revert;} halt extcodesize(deployed);", 0 => Returned(word(1));
}

#[test]
fn emitted_file_is_reusable_without_source_or_compiler_state() {
    let code = binary("if(callvalue()==0){revert 'empty';} halt callvalue()*2;");
    for n in [1, 13, 0, 500, 1] {
        let expected = if n == 0 { Reverted(bytes(b"empty")) } else { Returned(word(n*2)) };
        assert_eq!(execute(&code,n),expected);
    }
}

#[test]
fn library_and_cli_share_existing_binary_snapshots() {
    for (source,expected) in [("halt;",EMPTY_RETURN),("revert;",EMPTY_REVERT),("halt 42;",RETURN_42)] {
        assert_eq!(library(source),expected,"{source}");
    }
}

#[test]
fn all_byte_values_survive_file_output() {
    let payload: Vec<u8> = (0..=255).collect();
    let source = format!("halt 0x{};",revm::primitives::hex::encode(&payload));
    check_program(&source,0,Returned(bytes(&payload)));
}

#[test]
fn large_source_does_not_embed_comments_in_binary() {
    let source = format!("{}halt 42;", "/* λ abc */\r\n".repeat(100_000));
    assert_eq!(binary(&source),library("halt 42;"));
}

#[test]
fn trivia_does_not_change_branch_destinations_or_emitted_bytes() {
    let plain = "fn f(uint x)->uint{if(x==0){return 1;}return x*2;} halt f(callvalue());";
    let decorated = "// entry\r\nfn f (uint x) -> uint {\n if (x == 0) {return 1;} /*λ*/ return x * 2; }\nhalt f(callvalue());";
    let code = library(plain);
    assert_eq!(binary(decorated),code);
    assert_eq!(execute(&code,0),Returned(word(1)));
    assert_eq!(execute(&code,9),Returned(word(18)));
}

#[test]
fn library_recovers_after_error_and_keeps_results_independent() {
    let first = library("uint n=1; halt n;");
    assert!(mulc::compile("halt n;").is_err());
    let second = library("uint n=2; halt n;");
    assert_eq!(execute(&first,0),Returned(word(1)));
    assert_eq!(execute(&second,0),Returned(word(2)));
    assert_eq!(library("uint n=1; halt n;"),first);
}

#[test]
fn simultaneous_library_calls_keep_symbol_tables_separate() {
    let tasks: Vec<_> = (1u128..=8).map(|n| std::thread::spawn(move || {
        let code = library(&format!("fn f()->uint{{return {n};}} halt f();"));
        (n,code)
    })).collect();
    for task in tasks {
        let (n,code) = task.join().unwrap();
        assert_eq!(execute(&code,0),Returned(word(n)));
    }
}

#[test]
fn recompile_success_failure_success_preserves_last_good_program() {
    let dir = Workspace::new();
    write(&dir,"in.mul","halt 'a long original value';");
    let old = compile_file(&dir,"in.mul","out.bin");
    assert_eq!(execute(&old,0),Returned(bytes(b"a long original value")));
    write(&dir,"in.mul","halt missing;");
    failure(&dir,"in.mul","out.bin");
    assert_eq!(fs::read(dir.0.join("out.bin")).unwrap(),old);
    write(&dir,"in.mul","halt;");
    let new = compile_file(&dir,"in.mul","out.bin");
    assert_eq!(new,library("halt;"));
    assert_eq!(execute(&new,0),Returned(vec![]));
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(),2);
}
