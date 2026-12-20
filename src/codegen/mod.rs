use std::collections::{BTreeMap, HashMap};
use anyhow::{Result, Context, bail, ensure};
use crate::ir::{Block, Checks, Expr, Local, Program, Stmt, Target, Value};
use crate::lexer::Token;
use crate::sema::{Analysis, SemanticType as Ty};

mod abi;
mod abi_fold;
mod analysis;
mod asm;
mod buffers;
mod bytecode;
mod calls;
mod checks;
mod control;
mod dce;
mod exits;
mod expressions;
mod external;
mod frames;
mod heap;
mod inline;
mod mutation;
mod opcode;
mod responses;
mod stack;
mod validation;
mod values;

use asm::*;
use calls::SelectedReply;
use opcode::*;

struct Generator<'a> {
    a: Asm,
    plans: frames::Plans,
    functions: HashMap<crate::ir::FunctionId, Label>,
    fields: &'a HashMap<Ty, Vec<Ty>>,
}

#[derive(Clone, Default)]
struct Scope {
    vars: HashMap<Local, Reg>,
    nonempty_batch: Option<Local>,
    owned_records: HashMap<Local, (Reg, Reg)>,
    record_views: HashMap<Local, u32>,
    responses: std::rc::Rc<HashMap<Local, responses::Plan>>,
    selected: Option<std::rc::Rc<external::SelectedInput>>,
    jumps: Option<(Label, Label)>,
    frame: Option<Reg>,
    inline_exit: Option<(Reg, Label)>,
    reserved: std::collections::HashSet<Local>,
}

/// Generates Multicall4V1 bytecode from a complete entry analysis, leaving it reusable.
pub fn generate_typed(analysis: &Analysis) -> Result<Vec<u8>> {
    let input = analysis.ir.as_ref().context("code generation requires a complete analyzed program")?;
    generate_program(input).context("code generation failed")
}

fn generate_program(input: &Program) -> Result<Vec<u8>> {
    validation::validate(input).context("invalid input IR")?;
    let mut program = input.clone();
    optimize(&mut program);
    validation::validate(&program).context("invalid optimized IR")?;
    if let Some(code) = exits::literal(&program.body)? {
        return Ok(code);
    }
    emit(&mut program)
}

#[derive(Debug)]
struct EmissionSite(crate::ir::Origin);

impl std::fmt::Display for EmissionSite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let site = &self.0;
        let file = std::path::Path::new(&site.source.file);
        let diagnostic = crate::sema::diagnostic(file, &site.source.text, &site.span, "during bytecode emission");
        write!(f, "{diagnostic}")
    }
}

fn at_expression<T>(node: &Value, result: Result<T>) -> Result<T> {
    result.map_err(|error| {
        if let Some(origin) = &node.origin
            && !error.is::<EmissionSite>()
        {
            return error.context(EmissionSite(origin.clone()));
        }
        error
    })
}

fn optimize(program: &mut Program) {
    for function in &mut program.functions {
        dce::forward_returns(&mut function.body);
    }
    inline::expand(program);
    mutation::inline_builders(program);
    checks::eliminate(program);
    abi_fold::simplify(program);
    buffers::simplify(program);
    dce::eliminate(program);
}

fn emit(program: &mut Program) -> Result<Vec<u8>> {
    let a = Asm::default();
    let functions = program.functions.iter().map(|f| (f.id, a.label())).collect();
    let generator = Generator {
        a,
        functions,
        plans: frames::Plans::new(program),
        fields: &program.fields,
    };
    if program.functions.is_empty() && generator.direct_exit(&program.body)? {
        return generator.a.finish();
    }
    if generator.indexed_rows(&program.body)? || generator.paired_slices(&program.body) || generator.retained_digest(&program.body)?
        || generator.selected_entry(&program.body)?
        || generator.strided_rows(&program.body)?
    {
        return generator.a.finish();
    }
    let slots = program.functions.iter()
        .map(|f| f.params.len().max(f.results))
        .max().unwrap_or(0);
    generator.a.reserve_prefix(ARGS + 32 * slots as u32);
    if generator.terminal_loop(program)?
        || generator.deferred_word(&program.body)?
        || generator.guarded_batch_entry(&program.body)?
        || generator.single_tail_entry(&program.body)?
        || generator.range_digest(&program.body)?
    {
        return generator.a.finish();
    }
    let entry = Scope {
        responses: responses::analyze(&mut program.body),
        ..Scope::default()
    };
    generator.guarded_block(&entry, &program.body, abi_fold::empty_row_exit(&program.body))?;
    generator.a.pair(0, 0, RETURN);
    generator.a.reserve_prefix(generator.a.peak());
    for function in &mut program.functions {
        generator.emit_function(function)?;
    }
    generator.a.finish()
}
