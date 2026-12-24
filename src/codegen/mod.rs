use std::collections::{BTreeMap, HashMap};
use anyhow::{Result, Context, bail, ensure};
use crate::ir::{Block, Checks, Expr, Local, Program, Stmt, Target, Value};
use crate::lexer::Token;
use crate::sema::{Analysis, SemanticType as Ty};

mod abi;
mod abi_fold;
mod analysis;
mod asm;
mod bindings;
mod buffers;
mod bytecode;
mod calls;
mod checks;
mod control;
mod dce;
mod demand;
mod exits;
mod expressions;
mod external;
mod facts;
mod flow;
mod frames;
mod heap;
mod inline;
mod invariants;
mod mutation;
mod opcode;
mod progressions;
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
    lazy_scalars: HashMap<Local, (Reg, Reg)>,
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
    flow::normalize_guards(&mut program.body);
    for function in &mut program.functions {
        flow::normalize_guards(&mut function.body);
        dce::forward_returns(&mut function.body);
    }
    inline::expand(program);
    mutation::inline_builders(program);
    facts::simplify(program);
    demand::simplify(program);
    invariants::simplify(program);
    checks::eliminate(program);
    progressions::simplify(program);
    abi_fold::simplify(program);
    buffers::simplify(program);
    dce::eliminate(program);
}

impl Generator<'_> {
    fn planned_entry(&mut self, program: &Program) -> Result<bool> {
        let body = &program.body;
        if self.versioned_exit(program)? || self.fold_history(body)?
            || (program.functions.is_empty() && self.direct_exit(body)?)
            || self.indexed_rows(body)? || self.paired_slices(body) || self.retained_digest(body)?
            || self.selected_entry(body)? || self.filtered_builder(program)? || self.strided_rows(body)?
            || (program.functions.is_empty() && self.fixed_byte_loop(body))
        {
            return Ok(true);
        }
        let slots = program.functions.iter()
            .map(|f| f.params.len().max(f.results))
            .max().unwrap_or(0);
        self.a.reserve_prefix(ARGS + 32 * slots as u32);
        Ok(self.terminal_loop(program)? || self.checked_calls(body)?
            || self.single_tail_entry(body)? || self.range_digest(body)?)
    }
}

fn emit(program: &mut Program) -> Result<Vec<u8>> {
    let plans = frames::Plans::new(program);
    let create = |plans| {
        let a = Asm::default();
        let functions = program.functions.iter().map(|f| (f.id, a.label())).collect();
        Generator { a, functions, plans, fields: &program.fields }
    };
    let mut generator = create(plans);
    if generator.planned_entry(program)? {
        return generator.a.finish();
    }
    if let Some(mut view) = bindings::resolved(program) {
        validation::validate(&view).context("invalid resolved IR")?;
        let mut candidate = create(frames::Plans::new(&mut view));
        if candidate.planned_entry(&view)? || candidate.fixed_record_loop(&Scope::default(), &view.body)? {
            return candidate.a.finish();
        }
    }
    let mut entry = Scope {
        responses: responses::analyze(&mut program.body),
        ..Scope::default()
    };
    let guard = abi_fold::empty_row_exit(&program.body);
    if guard.is_none() {
        entry.nonempty_batch = generator.empty_packed_batch(&entry, &program.body);
    }
    generator.guarded_block(&entry, &program.body, guard)?;
    generator.a.pair(0, 0, RETURN);
    generator.a.reserve_prefix(generator.a.peak());
    for function in &mut program.functions {
        generator.emit_function(function)?;
    }
    generator.a.finish()
}
