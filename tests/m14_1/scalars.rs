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
