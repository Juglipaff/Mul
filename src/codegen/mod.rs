use std::collections::{BTreeMap, HashMap};
use anyhow::{Result, Context, bail, ensure};
use crate::ir::{Block, Checks, Expr, Local, Program, Stmt, Target, Value};
use crate::lexer::Token;
use crate::sema::{Analysis, SemanticType as Ty};

mod analysis;
mod validation;
mod asm;
mod dce;
mod inline;
mod checks;
mod values;
mod abi;
mod abi_fold;
mod buffers;
mod mutation;
mod expressions;
mod calls;
mod external;
mod responses;
mod heap;
mod frames;
use asm::*;

struct Generator<'a> {
    a: Asm,
    plans: frames::Plans,
    functions: HashMap<crate::ir::FunctionId,Label>,
    fields: &'a HashMap<Ty, Vec<Ty>>,
}

#[derive(Clone, Default)]
struct Scope {
    vars: HashMap<Local, Reg>,
    responses: std::rc::Rc<HashMap<Local, responses::Plan>>,
    jumps: Option<(Label,Label)>,
    frame: Option<Reg>,
    inline_exit: Option<(Reg,Label)>,
    reserved: std::collections::HashSet<Local>,
}

fn literal_exit(body: &Block) -> Option<Vec<u8>> {
    let (op, value) = match body.as_slice() {
        [] => (2, None),
        [Stmt::Halt(value)] => (2, value.as_ref()),
        [Stmt::Revert(value)] => (3, value.as_ref()),
        _ => return None,
    };
    let mut out = Vec::new();
    let mut size = 0u32;
    if let Some(node) = value {
        let Expr::Constant(payload) = &node.value else { return None };
        let n = u32::try_from(payload.len()).ok()?;
        let prefixed = node.ty == Ty::Bytes;
        size = if prefixed { n.checked_add(4)? } else { n };
        out.push(0);
        out.extend(size.to_be_bytes());
        if prefixed {
            out.extend(n.to_le_bytes());
        }
        out.extend(payload);
    }
    out.extend([0, 0, 0, 0, 8]);
    out.extend(0u32.to_be_bytes());
    out.extend(size.to_be_bytes());
    out.push(op);
    Some(out)
}

pub fn generate_typed(analysis: &Analysis) -> Result<Vec<u8>> {
    let program = analysis.ir.as_ref().context("expected a complete analyzed program")?;
    validation::validate(program).context("invalid input IR")?;
    let mut program = program.clone();
    inline::expand(&mut program);
    mutation::inline_builders(&mut program);
    checks::eliminate(&mut program);
    abi_fold::simplify(&mut program);
    buffers::simplify(&mut program);
    dce::eliminate(&mut program);
    validation::validate(&program).context("invalid optimized IR")?;
    if let Some(code) = literal_exit(&program.body) {
        asm::validate(&code)?;
        return Ok(code);
    }
    emit(&mut program)
}

fn emit(program: &mut Program) -> Result<Vec<u8>> {
    let asm = Asm::default();
    let functions = program.functions.iter().map(|f| (f.id,asm.label())).collect();
    let genr = Generator { a: asm, functions, plans: frames::Plans::new(program), fields: &program.fields };
    if program.functions.is_empty() {
        if let [stmt @ (Stmt::Halt(Some(value)) | Stmt::Revert(Some(value)))] = program.body.as_slice() {
            if genr.encoded_exit(value,if matches!(stmt,Stmt::Halt(_)) {2} else {3})? {
                return genr.a.finish();
            }
            if expressions::stackable(value) {
                genr.statement(&mut Scope::default(),stmt)?;
                return genr.a.finish();
            }
        }
    }
    let slots = program.functions.iter().map(|f| f.params.len().max(f.results)).max().unwrap_or(0);
    let a = &genr.a;
    a.reserve_prefix(ARGS + 32*slots as u32);
    let entry = Scope { responses: responses::analyze(&mut program.body), ..Scope::default() };
    genr.block(&entry, &program.body)?;
    a.pair(0,0,2);
    a.reserve_prefix(a.peak());
    for function in &mut program.functions {
        let mark = a.checkpoint();
        a.mark(genr.functions[&function.id]);
        if genr.plans.inline.contains_key(&function.id) { continue; }
        if let Some(plan) = genr.plans.loops.get(&function.id) {
            genr.scalar_loop(function,plan)?;
            continue;
        }
        let mut scope = Scope {
            frame: Some(a.copy(LINK)),
            responses: responses::analyze(&mut function.body),
            ..Scope::default()
        };
        a.copy(FRAME);
        for (i,param) in function.params.iter().enumerate() {
            scope.vars.insert(*param,a.copy(ARGS+i as u32*32));
        }
        genr.block(&scope,&function.body)?;
        genr.ret(&scope,&[])?;
        a.release(mark,&[]);
    }
    genr.a.finish()
}

impl Generator<'_> {
    fn block(&self, parent: &Scope, body: &Block) -> Result<()> {
        let mark = self.a.checkpoint();
        let mut scope = parent.clone();
        let mut consumed=0;
        for (i,stmt) in body.iter().enumerate() {
            if i<consumed {continue;}
            if let Some(count) = self.replacements(&mut scope,&body[i..])? {
                consumed=i+count;
                continue;
            }
            if self.range_builder(&mut scope,&body[i..])? {
                consumed=i+3;
                continue;
            }
            if let Stmt::TupleDecl {bindings,value} = stmt
                && let [status,data] = bindings.as_slice()
                && let Some(&plan) = scope.responses.get(data)
            {
                self.project_call(&mut scope,value,*status,*data,plan)?;
                continue;
            }
            if self.call_exit(&scope,&body[i..])? { break; }
            if let Stmt::While(loop_body) = stmt {
                if self.pack_loop(&scope,&body[..i],loop_body,&body[i+1..])? { break; }
                if self.mutation_loop(&scope,&body[..i],loop_body)? { continue; }
                if self.buffer_loop(&scope,&body[..i],loop_body)? { continue; }
            }
            self.statement(&mut scope,stmt)?;
        }
        self.a.release(mark,&[]);
        Ok(())
    }

    fn statement(&self, scope: &mut Scope, stmt: &Stmt) -> Result<()> {
        let a = &self.a;
        let mark = a.checkpoint();
        match stmt {
            Stmt::Reserve(binding) => {
                scope.reserved.insert(*binding);
                scope.vars.insert(*binding,a.reg());
                return Ok(());
            }
            Stmt::Decl { binding,value } => {
                let r = self.expr(scope,value)?;
                scope.vars.insert(*binding,r);
                return Ok(());
            }
            Stmt::TupleDecl { bindings,value } => {
                let results = self.invoke(scope,value)?;
                ensure!(results.len()==bindings.len(),"tuple arity");
                a.release(mark,&results);
                for (b,r) in bindings.iter().zip(results) {
                    scope.vars.insert(*b,r);
                }
                return Ok(());
            }
            Stmt::Assign { target,value } => {
                let place = self.place(scope,target)?;
                if place.path.is_empty() && expressions::stackable(value) {
                    self.stack(scope,value,32,0)?;
                    a.store(place.root);
                } else {
                    let r = self.expr(scope,value)?;
                    self.replace(place,r);
                }
            }
            Stmt::Expr(value) => {
                if let Expr::Call {target:Target::Builtin(crate::ir::Builtin::Call),args,..} = &value.value {
                    self.discard_call(scope,args)?;
                } else if !matches!(value.value, Expr::Constant(_)) {
                    self.invoke(scope,value)?;
                }
            }
            Stmt::Block(body) => self.scoped_block(scope,body)?,
            Stmt::If { condition,then_body,else_branch } => {
                if else_branch.is_none() && let Some((index,sequence)) = buffers::length_guard(condition) {
                    let end = a.label();
                    self.stack(scope,index,32,0)?;
                    a.load_word(scope.vars[&sequence]);
                    a.op(LT);
                    a.branch_top(end);
                    self.block(scope,then_body)?;
                    a.mark(end);
                    return Ok(());
                }
                let then_label = a.label();
                let end = a.label();
                if expressions::stackable(condition) {
                    self.stack(scope,condition,1,0)?;
                    a.branch_top(then_label);
                } else {
                    a.branch(self.expr(scope,condition)?,then_label);
                }
                a.release(mark,&[]);
                if let Some(other) = else_branch {
                    self.statement(&mut scope.clone(),other)?;
                    a.release(mark,&[]);
                }
                a.jump(end);
                a.mark(then_label);
                if frames::local_results(then_body) {
                    self.scoped_block(scope,then_body)?;
                } else {
                    self.block(scope,then_body)?;
                }
                a.mark(end);
            }
            Stmt::While(body) => self.emit_loop(scope,body)?,
            Stmt::Continue => a.jump(scope.jumps.context("continue outside loop")?.0),
            Stmt::Break => a.jump(scope.jumps.context("break outside loop")?.1),
            Stmt::Return(values) if scope.inline_exit.is_some() => {
                let (output,end) = scope.inline_exit.unwrap();
                self.stack(scope,&values[0],32,0)?;
                a.store(output);
                a.jump(end);
            }
            Stmt::Return(values) if self.tail_call(scope,values)? => (),
            Stmt::Return(values) if values.len()==1 && expressions::stackable(&values[0]) => {
                self.stack(scope,&values[0],32,0)?;
                a.store(ARGS);
                self.ret(scope,&[])?;
            }
            Stmt::Return(values) => {
                let regs = self.args(scope,values)?;
                self.ret(scope,&regs)?;
            }
            Stmt::Halt(value) | Stmt::Revert(value) => {
                let op = if matches!(stmt,Stmt::Halt(_)) { 2 } else { 3 };
                if let Some(value) = value {
                    if let Some(width) = values::width(&value.ty) {
                        if expressions::stackable(value) {
                            self.stack(scope,value,width,0)?;
                            if a.top()==0 {
                                a.pair(0,width,op);
                            } else {
                                a.dup(HP,4);
                                a.push(&width.to_be_bytes());
                                a.op(op);
                            }
                        } else {
                            let reg = self.expr(scope,value)?;
                            a.pair(reg+32-width,width,op);
                        }
                        a.release(mark,&[]);
                        return Ok(());
                    }
                    let r = self.expr(scope,value)?;
                    let flat_array=matches!(&value.ty,Ty::Array(inner,None) if values::width(inner)==Some(32));
                    if value.ty==Ty::Bytes || flat_array {
                        let n=a.length(r);
                        let ptr=a.add(r,28);
                        for i in 0..4 { a.pair(n+31-i,1,8); }
                        a.dup(ptr,4);
                        a.push(&4u32.to_be_bytes());
                        a.op(9);
                        a.pop_top(4);
                        let size=a.add(a.scale(n,flat_array),4);
                        a.dup(ptr,4);
                        a.dup(size,4);
                        a.op(op);
                        a.release(mark,&[]);
                        return Ok(());
                    }
                    let ptr = a.copy(HP);
                    self.serialize(r,&value.ty)?;
                    let len = a.bin(HP,SUB,ptr);
                    a.dup(ptr,4);
                    a.dup(len,4);
                    a.op(op);
                } else {
                    a.pair(0,0,op);
                }
            }
        }
        a.release(mark,&[]);
        Ok(())
    }

    fn ret(&self, scope: &Scope, regs: &[Reg]) -> Result<()> {
        let a = &self.a;
        let frame = scope.frame.context("return outside function")?;
        for (i,r) in regs.iter().enumerate() {
            a.set(ARGS+i as u32*32,*r);
        }
        a.set(FRAME,frame+32);
        a.push(&[1]);
        a.dup(frame,4);
        a.op(1);
        Ok(())
    }
}
