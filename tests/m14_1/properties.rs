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
