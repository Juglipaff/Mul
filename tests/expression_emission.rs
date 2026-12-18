#[path = "common/runtime.rs"]
mod runtime;
#[path = "../benches/performance/engine.rs"]
mod engine;
#[path = "../benches/performance/hand.rs"]
mod hand;
#[path = "../benches/performance/workloads.rs"]
mod workloads;

use engine::Env;
use workloads::Case;
use ethabi::{Token, encode};
use revm::primitives::{Address, hex};
use serde_json::{Value, json};
use sha3::{Digest, Keccak256};
use std::collections::BTreeMap;
use runtime::{Outcome, Outcome::{Returned, Reverted}, execute};

const FUNDS: u128 = 100_001;
const RESERVE_IN: u128 = 1_000_000;
const RESERVE_OUT: u128 = 2_000_000;

fn num(n: u128) -> Token {
    Token::Uint(n.into())
}

fn word(n: u128) -> Vec<u8> {
    encode(&[num(n)])
}

fn address(a: Address) -> Token {
    Token::Address(ethabi::Address::from_slice(a.as_slice()))
}

fn selector(signature: &str) -> Vec<u8> {
    Keccak256::digest(signature.as_bytes())[..4].to_vec()
}

fn abi(signature: &str, args: &[Token]) -> Vec<u8> {
    [selector(signature),encode(args)].concat()
}

fn signed(n: i128) -> Vec<u8> {
    [vec![if n < 0 {255} else {0};16],n.to_be_bytes().to_vec()].concat()
}

fn bytes(data: &[u8]) -> Vec<u8> {
    [(data.len() as u32).to_le_bytes().to_vec(),data.to_vec()].concat()
}

fn hex_literal(data: &[u8]) -> String {
    format!("0x{}",hex::encode(data))
}

fn compile(source: &str) -> Vec<u8> {
    mulc::compile(source).unwrap_or_else(|e| panic!("rejected {source}: {e:#}"))
}

fn run(source: &str, cases: &[(u128,Outcome)]) {
    let code = compile(source);
    for (input,expected) in cases {
        assert_eq!(&execute(&code,*input),expected,"{source} with callvalue={input}");
    }
}

fn counter(body: &str) -> String {
    format!("fn tick()->uint{{
        (bool ok,bytes data)=call({},0,0x);
        if(!ok){{revert 'counter';}}
        return uint(data);
    }} {body}",hex_literal(&runtime::COUNTER))
}

macro_rules! examples {
    ($($name:ident: $source:expr, $input:expr => $result:expr;)+) => {$(
        #[test]
        fn $name() {
            run($source,&[($input,$result)]);
        }
    )+};
}

mod scalars {
    use super::*;

    examples! {
        bare_word: "halt callvalue();", u128::MAX => Returned(word(u128::MAX));
        bare_address: "halt caller();", 0 => Returned(runtime::USER.to_vec());
        address_equality: "halt self()==caller();", 0 => Returned(vec![0]);
        address_order: "halt self()<caller();", 0 => Returned(vec![1]);
        address_in_arithmetic: "halt balance(self())+balance(caller())*0;", 47 => Returned(word(47));
        address_word_round_trip: "halt address(bytes(caller()));", 0 => Returned(runtime::USER.to_vec());
        scalar_environment_leaves: "halt number()*chainid()+timestamp()-basefee();", 0 => Returned(word(1_731_336_993));
        context_and_literal: "halt callvalue()*3+7;", 17 => Returned(word(58));
        literal_minus_expression: "halt 50-(callvalue()*3+1);", 7 => Returned(word(28));
        expression_minus_literal: "halt (callvalue()*3+1)-5;", 7 => Returned(word(17));
        distinct_runtime_operands: "halt (number()-callvalue())/(gasprice()-basefee());", 20 => Returned(word(245));
        asymmetric_subtrees: "halt (callvalue()+3)*(50-(callvalue()+1)*2);", 5 => Returned(word(304));
        nested_division: "halt 120/(60/callvalue());", 5 => Returned(word(10));
        nested_modulus: "halt 97%(callvalue()%10+3);", 24 => Returned(word(6));
        nested_power: "halt callvalue()**2**3;", 2 => Returned(word(256));
        power_as_rhs: "halt 300-2**callvalue();", 8 => Returned(word(44));
        complement_of_word: "halt ~callvalue();", 0 => Returned(vec![255;32]);
        bitwise_precedence: "halt callvalue() & 15 ^ 5 | 32;", 26 => Returned(word(47));
        masked_shift_count: "halt (1<<callvalue())+1;", 264 => Returned(word(257));
        asymmetric_shifts: "halt (callvalue()<<5)>>(callvalue()-1);", 4 => Returned(word(16));
        signed_shift: "halt (-sint(callvalue())-1)>>sint(2);", 8 => Returned(signed(-3));
        signed_division: "halt sint(43)/(-sint(callvalue())-1);", 5 => Returned(signed(-7));
        signed_remainder: "halt (-sint(callvalue())-1)%sint(7);", 17 => Returned(signed(-4));
        signed_vs_unsigned: "halt (callvalue()-1>1) && (sint(callvalue()-1)<sint(0));", 0 => Returned(vec![1]);
        signed_negation: "halt -(-sint(callvalue())+sint(2));", 5 => Returned(signed(3));
        negative_as_uint: "halt uint(-sint(callvalue()));", 1 => Returned(vec![255;32]);
        all_bits_wrap: "halt (callvalue()-1)+1;", 0 => Returned(word(0));
        mixed_boolean_word_widths: "halt 10+uint(callvalue()<5)*7+uint(callvalue()==3);", 3 => Returned(word(18));
        bool_complement: "halt ~(callvalue()==9);", 7 => Returned(vec![1]);
        bitwise_bool: "halt ((callvalue()>1) & (callvalue()<5)) ^ (callvalue()==2);", 2 => Returned(vec![0]);
        logical_negation: "halt !((callvalue()==1) | (callvalue()==2));", 3 => Returned(vec![1]);
        bool_serialization: "halt bytes((callvalue()+1)>=10);", 9 => Returned(bytes(&[1]));
        boolean_branch_as_word: "halt 9-uint((callvalue()==1 || callvalue()==2) && callvalue()!=3);", 2 => Returned(word(8));
        parenthesized_fold: "halt (2+5)*(callvalue()+2**3);", 5 => Returned(word(91));
        computed_revert_word: "revert (callvalue()+2)*(callvalue()-1);", 5 => Reverted(word(28));
        computed_revert_bool: "revert (callvalue()&1)!=0;", 7 => Reverted(vec![1]);
        computed_revert_address: "revert address(bytes(self()));", 0 => Reverted(runtime::VM.to_vec());
        short_circuit_skips_division: "halt (callvalue()==0) || (8/callvalue()>1);", 0 => Returned(vec![1]);
        short_circuit_skips_modulo: "halt (callvalue()!=0) && (8%callvalue()==1);", 0 => Returned(vec![0]);
        eager_boolean_reverts: "halt true | (8/callvalue()==1);", 0 => Reverted(vec![]);
        zero_product_still_reverts: "halt 0*(7/callvalue());", 0 => Reverted(vec![]);
    }

    #[test]
    fn comparisons_consume_both_trees_and_return_exactly_one_byte() {
        for op in ["<","<=",">",">=","==","!="] {
            let unsigned = compile(&format!("halt (callvalue()*2+1) {op} (10-callvalue());"));
            let signed_code = compile(&format!("halt (-sint(callvalue())+sint(1)) {op} -2;"));
            for x in [1u128,3,5] {
                let compare = |a:i128,b:i128| match op {
                    "<" => a<b, "<=" => a<=b, ">" => a>b, ">=" => a>=b, "==" => a==b, _ => a!=b,
                };
                let n = x as i128;
                assert_eq!(execute(&unsigned,x),Returned(vec![compare(n*2+1,10-n) as u8]),"{op} {x}");
                assert_eq!(execute(&signed_code,x),Returned(vec![compare(1-n,-2) as u8]),"{op} {x}");
            }
        }
    }

    #[test]
    fn zero_checks_apply_to_final_divisor_with_live_left_operand() {
        for (op,result) in [("/",5),("%",1)] {
            let source = format!("halt 100-((callvalue()+14) {op} (callvalue()-3));");
            run(&source,&[(3,Reverted(vec![])),(7,Returned(word(100-result)))]);
        }
    }

    #[test]
    fn signed_minimum_uses_wrapping_semantics() {
        let mut min = word(0);
        min[0] = 0x80;
        run("halt sint(1<<callvalue())/-1;",&[(255,Returned(min.clone()))]);
        run("halt -sint(1<<callvalue());",&[(255,Returned(min))]);
    }

    #[test]
    fn left_and_right_heavy_trees_preserve_associativity() {
        for depth in [1,4,8,16,24] {
            let mut left = "callvalue()".to_owned();
            let mut right = left.clone();
            let (mut x,mut y) = (800u128,800u128);
            for i in 1..=depth {
                left = format!("({left}-{i})");
                right = format!("({}+callvalue()-{right})",100+i);
                x -= i;
                y = 100+i+800-y;
            }
            run(&format!("halt {left};"),&[(800,Returned(word(x)))]);
            run(&format!("halt {right};"),&[(800,Returned(word(y)))]);
        }
    }
}

mod boundaries {
    use super::*;

    examples! {
        reread_after_assignment: "uint x=callvalue();uint saved=x;x=(x+1)*(x+2);halt saved*100+x;", 4 => Returned(word(430));
        self_assignment_uses_old_value: "uint x=callvalue();x=x*(x+1)-x;halt x;", 9 => Returned(word(81));
        locals_across_block: "uint x=callvalue();{uint y=x*3;x=(y+1)*(x-1);}halt x+2;", 4 => Returned(word(41));
        boolean_and_word_across_call: "fn f(uint x)->uint{return x*3;}bool b=callvalue()>0;uint x=callvalue()+1;halt x+f(x-1)+uint(b);", 5 => Returned(word(22));
        mixed_argument_widths: "fn check(bool b,address a,uint x)->uint{if(b && a==caller()){return x;}revert;}
        halt callvalue()+check(callvalue()>1,caller(),callvalue()*2);", 3 => Returned(word(9));
        pending_value_across_function: "fn f(uint n)->uint{return n*n+1;}halt (callvalue()+5)*f(callvalue()-1);", 4 => Returned(word(90));
        pending_value_across_recursive_call: "fn f(uint n)->uint{if(n==0){return 1;}return (n+1)*f(n-1);}halt 2+f(callvalue());", 5 => Returned(word(722));
        pending_value_across_multiple_calls: "fn f(uint x)->uint{return x+1;}halt (f(1)+f(2))*(f(3)-f(1));", 0 => Returned(word(10));
        tuple_return_widths: "fn f(uint n)->(uint x,bool b,address a){return (n*3,n>5,caller());}
        (uint x,bool ok,address who)=f(callvalue()+1);halt x+uint(ok)+uint(who==caller());", 5 => Returned(word(20));
        discarded_results: "fn f(uint n)->(uint a,bool b){return (n+1,n>2);}uint x=callvalue()+3;f(x*2);halt x;", 5 => Returned(word(8));
        void_call_frame: "fn requireOk(bool ok){if(!ok){revert;}}uint n=callvalue()+1;requireOk(n>1);halt n*2;", 4 => Returned(word(10));
        recursive_dynamic_argument: "fn f(bytes b,uint n)->uint{if(n==0){return len(b);}return len(b)+f(concat(b,'x'),n-1);}
        halt (callvalue()+2)*f('a',callvalue());", 3 => Returned(word(50));
        word_with_live_blob: "bytes b=concat('abc',bytes(callvalue()));uint x=callvalue()+1;
        halt concat(slice(b,0,3),bytes(uint(slice(b,3,32))+x));", 4 => Returned(bytes(&[b"abc".to_vec(),word(9)].concat()));
        bool_and_address_in_struct: "struct S {bool b;address a;uint n;}halt S(callvalue()>1,caller(),callvalue()*3);", 2 =>
            Returned([vec![1],runtime::USER.to_vec(),word(6)].concat());
        nested_field_mutation: "struct S {uint n;bytes b;}S s=S(callvalue(),'abc');S t=s;
        t.n=s.n*len(s.b)+1;halt t.n*10+s.n;", 4 => Returned(word(134));
        array_element_operand: "uint[] xs=[callvalue()+1,callvalue()*2];halt (xs[1]-xs[0])*xs[0];", 4 => Returned(word(15));
        old_rhs_after_index_expression: "uint[] xs=[3,7,11];xs[callvalue()-1]=xs[0]*xs[1]+xs[2];halt xs[1];", 2 => Returned(word(32));
        nested_dynamic_mutation: "uint[][] xs=[[1],[3]];push(xs[callvalue()-1],xs[0][0]+xs[1][0]);halt xs[1][1];", 2 => Returned(word(4));
        comparison_with_dynamic_operands: "bytes b=concat('abc',bytes(callvalue()));halt 5+uint(b==concat('abc',bytes(uint(8))));", 8 => Returned(word(6));
        signed_cast_in_branch: "sint n=sint(callvalue())-sint(8);if(n< -1){halt -n;}halt n;", 3 => Returned(word(5));
        pending_value_across_abi_decode: "uint n=callvalue()+1;bytes data=(uint8,bool).encode(n*3,n>1);
        (uint x,bool ok)=(uint8,bool).decode(data);halt n+x+uint(ok);", 3 => Returned(word(17));
        abi_mixed_width_arguments: "halt (bool,address,uint256).encode(callvalue()>1,caller(),callvalue()*9);", 3 =>
            Returned(bytes(&encode(&[Token::Bool(true),Token::Address(runtime::USER.into()),num(27)])));
        external_call_inputs: &format!("uint x=callvalue()+2;(bool ok,bytes out)=call({},x-2,bytes(x*x));
        if(!ok){{revert;}}halt x+uint(out)+balance(self());",hex_literal(&runtime::ECHO)), 4 => Returned(word(42));
        failed_external_result: &format!("uint x=callvalue()+1;(bool ok,bytes out)=call({},0,bytes(x+2));
        if(ok){{revert;}}halt x*uint(out);",hex_literal(&runtime::FAIL)), 2 => Returned(word(15));
        create_arguments_and_status: "uint n=callvalue()+1;(bool ok,address a)=create(n-1,0x60015ff3);
        if(!ok){revert;}halt n+balance(a)+extcodesize(a);", 4 => Returned(word(10));
        address_and_boolean_survive_loop: "address a=caller();bool b=callvalue()>1;uint i=0;
        while{if(i==callvalue()){break;}i=i+1;if(i%2==0){continue;}b=!b;}halt (a==caller()) && b;", 8 => Returned(vec![1]);
        early_return_from_loop: "fn f(uint n)->uint{uint i=0;while{if(i==n){return (n+1)*i;}i=i+1;}}
        halt 5+f(callvalue());", 5 => Returned(word(35));
        halt_abandons_pending_value: "fn stop()->uint{halt caller();}halt (callvalue()+7)*stop();", 8 => Returned(runtime::USER.to_vec());
        revert_abandons_pending_value: "fn stop()->uint{revert 'stop';}halt (callvalue()+7)*stop();", 8 => Reverted(bytes(b"stop"));
    }

    examples! {
        binary_order: &counter("halt tick()*100+tick()*10+tick();"), 0 => Returned(word(123));
        no_heavier_subtree_first: &counter("halt tick()*1000+(tick()*100+(tick()*10+tick()));"), 0 => Returned(word(1234));
        live_left_during_checked_divide: &counter("halt (tick()*100+tick())/(tick()-1)+tick();"), 0 => Returned(word(55));
        noncommutative_pair: &counter("halt (tick()+9)-tick()*2;"), 0 => Returned(word(6));
        shift_count_evaluated_once: &counter("halt (tick()<<tick())+tick();"), 0 => Returned(word(7));
        arguments_before_body: &counter("fn f(uint a,uint b)->uint{return a*100+b*10+tick();}halt f(tick(),tick());"), 0 => Returned(word(123));
        index_before_rhs: &counter("uint[] a=[0,0];a[tick()-1]=tick()*10+tick();halt a[0]*10+tick();"), 0 => Returned(word(234));
        no_duplicate_subexpression: &counter("uint a=tick()+1;halt a*a*10+tick();"), 0 => Returned(word(42));
        required_zero_product: &counter("uint x=0*tick();halt x+tick();"), 0 => Returned(word(2));
        eager_bitwise: &counter("bool b=(tick()==0) & (tick()==2);halt uint(b)+tick();"), 0 => Returned(word(3));
        earlier_trap_wins: "fn first()->uint{revert 'first';}halt first()+(1/callvalue());", 0 => Reverted(bytes(b"first"));
        earlier_guard_wins: "fn later()->uint{revert 'second';}halt (1/callvalue())+later();", 0 => Reverted(vec![]);
    }

    #[test]
    fn branches_and_joins_keep_only_the_chosen_result() {
        run("uint x=callvalue()+3;bytes data='hi';
        if(x==3){x=x*3;}else if(x==4){data=concat(data,'!');x=x+len(data);}else{x=x-1;}
        halt x*10+len(data);",&[(0,Returned(word(92))),(1,Returned(word(73))),(5,Returned(word(72)))]);
    }

    #[test]
    fn short_circuit_merges_preserve_pending_stack_values() {
        run(&counter("halt (tick()+10)*10+uint((callvalue()==0 && tick()>1) || tick()==3)+tick();"),
            &[(0,Returned(word(114))),(1,Returned(word(113)))]);
    }

    #[test]
    fn loop_break_continue_and_reentry_do_not_leak_operands() {
        let code = compile("uint i=0;uint s=0;while{if(i>=callvalue()){break;}i=i+1;
        if(i%3==0){continue;}uint x=i*2+1;s=s+x*(i+1);}halt s;");
        for n in [0u128,1,2,3,8,17,32] {
            let expected = (1..=n).filter(|i| i%3!=0).map(|i| (i*2+1)*(i+1)).sum();
            assert_eq!(execute(&code,n),Returned(word(expected)),"n={n}");
        }
    }

    #[test]
    fn runtime_failures_discard_live_values_without_interpreter_errors() {
        for source in [
            "uint[] a=[7];halt (callvalue()+3)*a[callvalue()];",
            "halt (callvalue()+3)+uint(slice('hi',0,callvalue()));",
            "halt (callvalue()+3)+len((uint8).encode(callvalue()+255));",
            "uint x=callvalue()+3;bool b=(bool).decode(bytes(x));halt x+uint(b);",
            "uint[] a=uint[]();uint x=callvalue()+3;pop(a);halt x;",
            "halt (callvalue()+3)/(callvalue()-1);",
        ] {
            run(source,&[(1,Reverted(vec![]))]);
        }
    }
}

mod properties {
    use super::*;
    use ethabi::Uint;
    use proptest::prelude::*;

    #[derive(Clone,Debug)]
    pub(super) enum Tree {
        Input,
        Constant(u16),
        Not(Box<Tree>),
        Binary(Op,Box<Tree>,Box<Tree>),
    }

    #[derive(Clone,Copy,Debug)]
    pub(super) enum Op {
        Add, Sub, Mul, And, Or, Xor,
    }

    impl Op {
        fn symbol(self) -> &'static str {
            match self {
                Self::Add => "+", Self::Sub => "-", Self::Mul => "*",
                Self::And => "&", Self::Or => "|", Self::Xor => "^",
            }
        }

        fn v1(self) -> u8 {
            match self {
                Self::Add => 0x1e, Self::Sub => 0x1f, Self::Mul => 0x20,
                Self::And => 0x2e, Self::Or => 0x2f, Self::Xor => 0x30,
            }
        }

        fn eval(self, a: Uint, b: Uint) -> Uint {
            match self {
                Self::Add => a.overflowing_add(b).0,
                Self::Sub => a.overflowing_sub(b).0,
                Self::Mul => a.overflowing_mul(b).0,
                Self::And => a & b, Self::Or => a | b, Self::Xor => a ^ b,
            }
        }
    }

    impl Tree {
        pub(super) fn render(&self, leaf: &str) -> String {
            match self {
                Self::Input => leaf.to_owned(),
                Self::Constant(n) => n.to_string(),
                Self::Not(a) => format!("(~{})",a.render(leaf)),
                Self::Binary(op,a,b) => format!("({} {} {})",a.render(leaf),op.symbol(),b.render(leaf)),
            }
        }

        fn evaluate(&self, next: &mut impl FnMut()->Uint) -> Uint {
            match self {
                Self::Input => next(),
                Self::Constant(n) => Uint::from(*n),
                Self::Not(a) => !a.evaluate(next),
                Self::Binary(op,a,b) => op.eval(a.evaluate(next),b.evaluate(next)),
            }
        }

        pub(super) fn expected(&self, value: u128) -> Vec<u8> {
            encode(&[Token::Uint(self.evaluate(&mut || Uint::from(value)))])
        }

        fn append(&self, program: &mut Vec<u8>) {
            match self {
                Self::Input => program.push(22),
                Self::Constant(n) => {
                    program.extend([0,0,0,0,32]);
                    program.extend(word((*n).into()));
                }
                Self::Not(a) => {
                    a.append(program);
                    program.push(0x2d);
                }
                Self::Binary(op,a,b) => {
                    a.append(program);
                    b.append(program);
                    program.push(op.v1());
                }
            }
        }

        pub(super) fn reference(&self) -> Vec<u8> {
            let mut program = Vec::new();
            self.append(&mut program);
            program.extend([0,0,0,0,8,0,0,0,0,0,0,0,32,2]);
            program
        }
    }

    pub(super) fn trees() -> impl Strategy<Value=Tree> {
        let op = prop::sample::select(vec![Op::Add,Op::Sub,Op::Mul,Op::And,Op::Or,Op::Xor]);
        Just(Tree::Input).prop_recursive(4,24,2,move |child| {
            prop_oneof![
                1 => child.clone().prop_map(|a| Tree::Not(Box::new(a))),
                3 => (op.clone(),child.clone(),child.clone()).prop_map(|(op,a,b)| {
                    Tree::Binary(op,Box::new(a),Box::new(b))
                }),
                3 => (op.clone(),child,any::<u16>(),any::<bool>()).prop_map(|(op,a,n,left)| {
                    let b = Box::new(Tree::Constant(n));
                    if left { Tree::Binary(op,b,Box::new(a)) } else { Tree::Binary(op,Box::new(a),b) }
                }),
            ]
        })
    }

    fn edges() -> impl Strategy<Value=u128> {
        prop_oneof![any::<u128>(),prop::sample::select(vec![0,1,2,31,32,255,256,1u128<<127,u128::MAX])]
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..Default::default() })]

        #[test]
        fn trees_match_uint256_and_independent_program(tree in trees(), x in edges()) {
            let source = format!("halt {};",tree.render("callvalue()"));
            let reference = tree.reference();
            let code = compile(&source);
            for input in [0,x,u128::MAX] {
                let expected = Returned(tree.expected(input));
                assert_eq!(execute(&reference,input),expected,"hand reference {source}");
                assert_eq!(execute(&code,input),expected,"{source} input={input}");
            }
        }

        #[test]
        fn direct_local_and_function_forms_preserve_value(tree in trees(), x in edges()) {
            let expr = tree.render("x");
            let expected = tree.expected(x);
            for source in [
                format!("halt {};",tree.render("callvalue()")),
                format!("uint x=callvalue();uint y={expr};halt y;"),
                format!("fn f(uint x)->uint{{return {expr};}}halt f(callvalue());"),
            ] {
                run(&source,&[(x,Returned(expected.clone()))]);
            }
        }

        #[test]
        fn tree_effects_follow_source_order_and_execute_once(tree in trees()) {
            let mut count = 0u128;
            let value = tree.evaluate(&mut || { count+=1; Uint::from(count) });
            let source = counter(&format!("uint x={};halt concat(bytes(x),bytes(tick()));",tree.render("tick()")));
            let expected = encode(&[Token::Uint(value),num(count+1)]);
            run(&source,&[(0,Returned(bytes(&expected)))]);
        }

        #[test]
        fn generated_revert_payloads_are_exact(tree in trees(), x in edges()) {
            let source = format!("revert {};",tree.render("callvalue()"));
            run(&source,&[(x,Reverted(tree.expected(x)))]);
        }

        #[test]
        fn full_width_masked_shifts_keep_live_operands(raw in any::<[u8;32]>(), amount in edges()) {
            let x = Uint::from_big_endian(&raw);
            let shift = (amount & 255) as usize;
            let expected = ((x << shift) ^ (x >> shift)).overflowing_add(Uint::from(amount)).0;
            let source = format!("uint x={x};halt callvalue()+((x<<callvalue())^(x>>callvalue()));");
            run(&source,&[(amount,Returned(encode(&[Token::Uint(expected)])))]);
        }

        #[test]
        fn signed_comparisons_and_arithmetic_shifts(x in any::<i64>(), shift in any::<u16>()) {
            let n = i128::from(x);
            let bits = u32::from(shift%256);
            let result = n >> bits.min(127);
            let source = format!("sint x=sint({x})+sint(callvalue())-sint({shift});
            sint y=x>>sint(callvalue());halt concat(bytes(y),bytes(y<x));");
            let expected = [signed(result),vec![(result<n) as u8]].concat();
            run(&source,&[(shift.into(),Returned(bytes(&expected)))]);
        }

        #[test]
        fn mixed_width_results_pack_correctly(x in edges(), limit in edges()) {
            let source = format!("struct R {{bool b;uint n;address a;bool c;}}
            halt R(callvalue()<{limit},callvalue()^{limit},caller(),callvalue()=={limit});");
            let expected = [vec![(x<limit) as u8],word(x^limit),runtime::USER.to_vec(),vec![(x==limit) as u8]].concat();
            run(&source,&[(x,Returned(expected))]);
        }

        #[test]
        fn nested_divisor_checks_skip_only_unreachable_branches(d in 1u32..100000, x in any::<u32>()) {
            let source = format!("if(callvalue()=={d} || 900/(callvalue()-{d})>0){{halt 1;}}halt 0;");
            let input = u128::from(x);
            let pass = x==d || (x>d && x-d<=900);
            run(&source,&[(input,Returned(word(u128::from(pass)))),(d.into(),Returned(word(1)))]);
            let required = format!("halt (callvalue()+7)%(callvalue()-{d});");
            run(&required,&[(d.into(),Reverted(vec![]))]);
        }

        #[test]
        fn reactive_boolean_chain_preserves_effect_count(flags in prop::collection::vec(any::<bool>(),1..9)) {
            let mut source = String::from("uint n=0;");
            let mut calls = 0u128;
            for (i,flag) in flags.into_iter().enumerate() {
                source.push_str(&format!("bool b{i}=({flag} && tick()>0) || (!{flag} && false);n=n+uint(b{i});"));
                calls+=u128::from(flag);
            }
            source.push_str("halt n*100+tick();");
            run(&counter(&source),&[(0,Returned(word(calls*100+calls+1)))]);
        }

        #[test]
        fn dynamic_splice_keeps_prior_scalar_and_later_expression(
            payload in prop::collection::vec(any::<u8>(),0..65), x in any::<u32>()
        ) {
            let source = format!("bytes data={};uint saved=callvalue()+3;
            data=concat(data,bytes(saved*2));halt saved+uint(slice(data,len(data)-32,32));",hex_literal(&payload));
            run(&source,&[(x.into(),Returned(word((u128::from(x)+3)*3)))]);
        }

        #[test]
        fn generated_loop_assignments_match_repeated_uint256_evaluation(
            tree in trees(), seed in edges(), iterations in 0u128..9
        ) {
            let mut expected = Uint::from(seed);
            for _ in 0..iterations {
                let old = expected;
                expected = tree.evaluate(&mut || old);
            }
            let source = format!("uint x={seed};uint i=0;while{{if(i==callvalue()){{break;}}x={};i=i+1;}}halt x;",tree.render("x"));
            run(&source,&[(iterations,Returned(encode(&[Token::Uint(expected)])))]);
        }
    }
}

mod performance {
    use super::*;
    use super::properties::{Op,Tree,trees};
    use proptest::prelude::*;
    use std::sync::OnceLock;

    const FIELDS: [&str;6] = ["transaction gas","execution gas","program bytes","calldata gas","EVM steps","peak frame bytes"];
    type Cost = [u64;6];

    fn cost(m: &Value) -> Cost {
        [&m["tx_gas"],&m["execution_gas"],&m["program"]["bytes"],&m["calldata_gas"],&m["steps"],&m["peak_frame_bytes"]]
            .map(|v| v.as_u64().expect("benchmark metric"))
    }

    struct Fixture {
        env: Env,
        imports: BTreeMap<String,String>,
        workloads: BTreeMap<String,Case>,
        baseline: BTreeMap<String,Cost>,
        samples: BTreeMap<String,OnceLock<Sample>>,
    }

    struct Sample {
        current: Cost,
        hand: Cost,
        baseline: Cost,
    }

    fn fixture() -> &'static Fixture {
        static ONCE: OnceLock<Fixture> = OnceLock::new();
        ONCE.get_or_init(|| {
            let (env, imports) = Env::fixture();
            let workloads: BTreeMap<_,_> = workloads::all(&env).into_iter()
                .map(|case| (case.name.clone(),case)).collect();
            let mut baseline = BTreeMap::new();
            for line in include_str!("fixtures/benchmark_baseline.txt").lines().skip(1) {
                let mut columns = line.split_ascii_whitespace();
                let name = columns.next().unwrap();
                let values: Cost = std::array::from_fn(|_| columns.next().unwrap().parse().unwrap());
                assert!(columns.next().is_none());
                assert!(baseline.insert(name.to_owned(),values).is_none(),"duplicate {name}");
            }
            assert_eq!(baseline.len(),88);
            assert!(baseline.keys().eq(workloads.keys()),"benchmark workload manifest changed");
            let samples = workloads.keys().map(|name| (name.clone(),OnceLock::new())).collect();
            Fixture {env,imports,workloads,baseline,samples}
        })
    }

    fn sample(name: &str) -> &'static Sample {
        use mulc::{lexer::lex,parser::parse,sema::analyze,codegen::generate_typed};
        let f = fixture();
        f.samples[name].get_or_init(|| {
            let case = &f.workloads[name];
            let ast = parse(&lex(&case.source).unwrap(),case.source.len()).unwrap();
            let ir = analyze(&ast,"main.mul",&f.imports).unwrap_or_else(|e| panic!("{name}: {e}"));
            let code = generate_typed(&ir).unwrap_or_else(|e| panic!("{name}: {e:#}"));
            let (_,expected) = f.env.measure(case,"Solidity",None);
            let (manual,reference) = f.env.measure(case,"handwritten",Some(&case.hand));
            let (actual,effects) = f.env.measure(case,"Mul",Some(&code));
            assert_eq!(reference,expected,"{name}: handwritten effects");
            assert_eq!(effects,expected,"{name}: Mul effects");
            Sample {current:cost(&actual),hand:cost(&manual),baseline:f.baseline[name]}
        })
    }

    fn budgets(name: &str, current: Cost, ceilings: Cost) -> Vec<String> {
        FIELDS.iter().enumerate().filter_map(|(i,field)| {
            (current[i]>ceilings[i]).then(|| format!("{name}: {field} {} exceeds {}",current[i],ceilings[i]))
        }).collect()
    }

    fn close_gap(name: &str, percent: u64) {
        let s = sample(name);
        let mut limits = s.baseline;
        for (i,limit) in limits.iter_mut().enumerate() {
            if i==5 { continue; }
            *limit -= (s.baseline[i].saturating_sub(s.hand[i])*percent).div_ceil(100);
        }
        let misses = budgets(name,s.current,limits);
        assert!(misses.is_empty(),"close {percent}% of benchmark gap to handwritten V1\n{}\nbaseline {:?}\nhandwritten {:?}",
            misses.join("\n"),s.baseline,s.hand);
    }

    macro_rules! targets {
        ($($test:ident: $case:literal, $percent:literal;)+) => {$(
            #[test]
            fn $test() {
                close_gap($case,$percent);
            }
        )+};
    }

    targets! {
        direct_input: "identity",50;
        affine_arithmetic: "affine",50;
        affine_with_constant_subtrees: "affine_folded",50;
        checked_division: "divide",50;
        checked_division_failure: "divide_zero",50;
        explicit_locals: "affine_locals",25;
        function_body: "affine_function",25;
        conversion_boundary: "affine_guarded",25;
        loop_body: "sum/32",25;
        loop_with_live_locals: "fibonacci/32",25;
        repeated_function_arguments: "sum_calls/32",25;
        recursive_return_expression: "recursive/32",25;
    }

    #[test]
    fn all_benchmark_workloads_preserve_results_and_stay_within_regression_limits() {
        let mut issues = Vec::new();
        for name in fixture().baseline.keys() {
            let s = sample(name);
            let mut limits = s.baseline;
            for (i,v) in limits.iter_mut().enumerate() {
                let slack = (*v*3).div_ceil(100);
                *v += match i {
                    2 => slack.max(8),
                    3 => slack.max(128),
                    5 => slack.max(64),
                    _ => slack,
                };
            }
            issues.extend(budgets(name,s.current,limits));
        }
        assert!(issues.is_empty(),"benchmark regressions:\n{}",issues.join("\n"));
    }

    #[test]
    fn folded_scalars_remain_as_cheap_as_their_literal_equivalents() {
        for (expr,literal,value) in [
            ("(2+3)*4","20",word(20)),
            ("(1<<255)>>255","1",word(1)),
            ("1+2<4","true",vec![1]),
            ("~uint(0)","-1",vec![255;32]),
        ] {
            let source = format!("halt {expr};");
            let reference = compile(&format!("halt {literal};"));
            let (actual,expected) = compare(&source,0,value,reference);
            let misses = budgets(&source,actual,expected);
            assert!(misses.is_empty(),"{}",misses.join("\n"));
        }
    }

    #[test]
    fn loop_execution_cost_improves_after_removing_fixed_entry_cost() {
        for family in ["sum","fibonacci","sum_calls","recursive"] {
            let small = sample(&format!("{family}/0"));
            let large = sample(&format!("{family}/32"));
            let baseline = large.baseline[1]-small.baseline[1];
            let reference = large.hand[1]-small.hand[1];
            let current = large.current[1].saturating_sub(small.current[1]);
            let limit = baseline-(baseline-reference)/4;
            assert!(current<=limit,"{family}: 32-iteration execution delta {current}, ceiling {limit}, benchmark {baseline}");
        }
    }

    fn compare(source: &str, input: u128, expected: Vec<u8>, hand: Vec<u8>) -> (Cost,Cost) {
        let env = &fixture().env;
        let case = Case {
            name:source.to_string(),source:source.to_string(),value:input,expected,hand,
            native:vec![],revert:false,calls:0,
        };
        let code = compile(source);
        let (reference,effects) = env.measure(&case,"reference",Some(&case.hand));
        let (actual,observed) = env.measure(&case,"Mul",Some(&code));
        assert_eq!(observed,effects,"{source}");
        (cost(&actual),cost(&reference))
    }

    fn tree_costs(tree: &Tree, input: u128) -> (Cost,Cost) {
        let source = format!("halt {};",tree.render("callvalue()"));
        compare(&source,input,tree.expected(input),tree.reference())
    }

    fn relative_budget(tree: &Tree, input: u128) {
        check_relative(&tree.render("callvalue()"),tree_costs(tree,input));
    }

    fn check_relative(source: &str, (actual,hand): (Cost,Cost)) {
        let limits = [
            21_000+3*(hand[0]-21_000)+10_000,
            3*hand[1]+8_000,
            3*hand[2]+128,
            3*hand[3]+2_000,
            3*hand[4]+2_500,
            hand[5]+512,
        ];
        let failures = budgets(source,actual,limits);
        assert!(failures.is_empty(),"{}\nhandwritten {hand:?}",failures.join("\n"));
    }

    fn direct(source: &str, operations: &[u8], payload: Vec<u8>) {
        let mut hand = operations.to_vec();
        hand.extend([0,0,0,0,8,0,0,0,0]);
        hand.extend((payload.len() as u32).to_be_bytes());
        hand.push(2);
        check_relative(source,compare(source,17,payload,hand));
    }

    #[test]
    fn address_result_stays_near_direct_v1() {
        direct("halt caller();",&[21],vec![0x22;20]);
    }

    #[test]
    fn comparison_result_stays_near_direct_v1() {
        direct("halt callvalue()<chainid();",&[22,15,0x2b],vec![1]);
    }

    #[test]
    fn signed_difference_stays_near_direct_v1() {
        direct("halt sint(callvalue())-sint(chainid());",&[22,15,0x1f],signed(17-31337));
    }

    #[test]
    fn distinct_environment_reads_stay_near_direct_v1() {
        direct("halt (timestamp()-chainid())*callvalue();",&[18,15,0x1f,22,0x20],word((1_700_000_000-31337)*17));
    }

    fn chain(n: usize, right: bool) -> Tree {
        (0..n).fold(Tree::Input,|node,i| {
            let other = Box::new(Tree::Constant((i+1) as u16));
            if right { Tree::Binary(Op::Sub,other,Box::new(node)) }
            else { Tree::Binary(Op::Sub,Box::new(node),other) }
        })
    }

    #[test]
    fn marginal_expression_cost_scales_with_useful_work() {
        for right in [false,true] {
            let (short,small_ref) = tree_costs(&chain(2,right),123);
            let (long,large_ref) = tree_costs(&chain(18,right),123);
            for i in [1,2,4] {
                let extra = long[i].saturating_sub(short[i]);
                let reference = large_ref[i]-small_ref[i];
                assert!(extra<=3*reference,"right={right} marginal {} {extra}, hand {reference}",FIELDS[i]);
            }
            assert!(long[5]<=large_ref[5]+512,"right={right} peak {} vs hand {}",long[5],large_ref[5]);
        }
    }

    #[test]
    fn balanced_trees_keep_both_operands_live_at_reasonable_cost() {
        let mut tree = Tree::Input;
        for op in [Op::Add,Op::Mul,Op::Sub,Op::Xor,Op::Or] {
            tree = Tree::Binary(op,Box::new(tree.clone()),Box::new(tree));
            relative_budget(&tree,17);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases:32, max_shrink_iters:32, failure_persistence:None, ..Default::default() })]

        #[test]
        fn generated_scalar_programs_stay_near_direct_v1(tree in trees(), input in any::<u64>()) {
            relative_budget(&tree,input.into());
        }

        #[test]
        fn generated_noncommutative_chains_have_bounded_cost(
            n in 3usize..19, right in any::<bool>(), input in any::<u64>()
        ) {
            relative_budget(&chain(n,right),input.into());
        }
    }

    mod budget_checks {
        include!("common/budgets.rs");

        fn violations(input: &Value, caps: [u64;6]) -> String {
            super::budgets("sample", super::cost(input), caps).join(", ")
        }

        #[test]
        fn cached_sample_retains_independent_baseline_and_reference() {
            let sample = super::sample("identity");
            let original = include_str!("fixtures/benchmark_baseline.txt").lines()
                .find(|line| line.starts_with("identity ")).unwrap();
            let values: Vec<u64> = original.split_whitespace().skip(1).map(|s| s.parse().unwrap()).collect();
            assert_eq!(sample.baseline.as_slice(), values);
            let before = (sample.current, sample.baseline, sample.hand);
            let _ = super::sample("rollback");
            let after = super::sample("identity");
            assert_eq!(before, (after.current, after.baseline, after.hand));
        }
    }
}

