use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use crate::ast::{Binding, Block, Expr, Item, Program, Returns, Stmt, Type, Value};
use crate::lexer::{Span, Spanned, Token, lex};
use crate::parser::parse;

mod abi;
mod calls;
pub(crate) use calls::signature as builtin_signature;
mod constants;
mod expressions;
mod lower;
use crate::ir;
mod statements;

use ErrorKind::*;
use SemanticType as Ty;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    UnknownName, UnknownType, UnknownField, DuplicateName, Shadowing, ReservedName,
    TypeMismatch, InvalidCast, LiteralOutOfRange, RecursiveType, NotCallable,
    InvalidStatement, InvalidControlFlow, MissingReturn, ArityMismatch,
    NoMatchingOverload, AmbiguousOverload, InvalidImport, MissingImport,
    PrivateItem, ImportCycle, InvalidAbi, InvalidAbiType, InvalidAbiItem,
}

#[derive(Debug, Clone)]
pub struct SemanticError {
    pub file: String,
    pub span: Span,
    pub kind: ErrorKind,
    pub message: String,
}

impl fmt::Display for SemanticError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}..{}: {:?}: {}", self.file, self.span.start, self.span.end, self.kind, self.message)
    }
}

impl std::error::Error for SemanticError {}

pub(crate) fn diagnostic(file: &std::path::Path, source: &str, span: &Span, message: impl std::fmt::Display) -> anyhow::Error {
    let before = &source[..span.start];
    let line = before.bytes().filter(|&b| b == b'\n').count() + 1;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    let text = source[start..].split('\n').next().unwrap_or_default().trim_end_matches('\r');
    let indent: String = before[start..].chars().map(|c| if c == '\t' { '\t' } else { ' ' }).collect();
    let column = indent.len() + 1;
    let width = source[span.clone()].chars().take_while(|&c| c != '\n').count().max(1);
    anyhow::anyhow!("{}:{line}:{column}: {message}\n{text}\n{indent}{}", file.display(), "^".repeat(width))
}

type Result<T> = std::result::Result<T, SemanticError>;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SemanticType {
    Uint, Sint, Bool, Address, Bytes, Void,
    Array(Box<SemanticType>, Option<usize>),
    Struct { module: String, name: String },
    Tuple(Vec<SemanticType>),
}

#[derive(Debug, Clone)]
struct Fact {
    ty: Ty,
    constant: Option<Vec<u8>>,
}

impl Fact {
    fn runtime(ty: Ty) -> Self {
        Self { ty, constant: None }
    }

    fn known(ty: Ty, bytes: Vec<u8>) -> Self {
        Self { ty, constant: Some(bytes) }
    }
}

#[derive(Debug, Default)]
pub struct Analysis {
    pub(crate) ir: Option<ir::Program>,
    facts: HashMap<Span, Fact>,
    pub imports: BTreeMap<String, Analysis>,
}

impl Analysis {
    pub fn constant_bytes(&self, span: Span) -> Option<&[u8]> {
        self.facts.get(&span)?.constant.as_deref()
    }

    pub fn type_at(&self, span: Span) -> Option<&SemanticType> {
        self.facts.get(&span).map(|f| &f.ty)
    }
}

#[derive(Clone)]
struct Function {
    id: ir::FunctionId,
    exported: bool,
    params: Vec<Ty>,
    result: Ty,
}

#[derive(Default)]
struct Module {
    imports: HashMap<String, String>,
    structs: HashMap<String, bool>,
    functions: HashMap<String, Vec<Function>>,
}

#[derive(Default)]
struct World {
    next_function: usize,
    functions: Vec<ir::Function>,
    modules: HashMap<String, Module>,
    fields: HashMap<Ty, Vec<(String, Ty)>>,
    abis: HashMap<String, Vec<abi::Entry>>,
    layouts: abi::Layouts,
    results: BTreeMap<String, Analysis>,
}

struct Checker<'a> {
    file: &'a str,
    source: Option<std::sync::Arc<ir::Source>>,
    world: &'a mut World,
    scopes: Vec<HashMap<String, (ir::Local, Ty)>>,
    declarations: HashMap<usize, Function>,
    locals: HashMap<Span, ir::Local>,
    fields: HashMap<Span, usize>,
    targets: HashMap<Span, ir::Target>,
    abi_sites: HashMap<Span, abi::Entry>,
    returns: Option<Ty>,
    loops: usize,
    analysis: Analysis,
}

pub fn analyze(program: &Program, entry: &str, files: &BTreeMap<String, String>) -> Result<Analysis> {
    analyze_with_source(program, entry, None, files)
}

pub(crate) fn analyze_with_source(
    program: &Program, entry: &str, source: Option<&str>, files: &BTreeMap<String, String>,
) -> Result<Analysis> {
    let mut world = World::default();
    let body = world.module(entry, program, source, files)?;
    let mut root = world.results.remove(entry).unwrap();
    root.imports = world.results;
    let fields = world.fields.into_iter().map(|(ty, fields)| {
        (ty, fields.into_iter().map(|(_, ty)| ty).collect())
    }).collect();
    root.ir = Some(ir::Program { body, functions: world.functions, fields });
    Ok(root)
}

pub(crate) const MAX_IMPORT_DEPTH: usize = 64;

pub(crate) fn relative(file: &str, path: &str) -> Option<String> {
    if path.starts_with('/') || path.contains('\\') || !path.ends_with(".mul") && !path.ends_with(".json") {
        return None;
    }
    let mut parts: Vec<_> = file.split('/').collect();
    parts.pop();
    for part in path.split('/') {
        match part {
            "" | "." => (),
            ".." if parts.last().is_some_and(|s| *s != "..") => { parts.pop(); }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

impl World {
    fn module(&mut self, file: &str, program: &Program, source: Option<&str>, files: &BTreeMap<String, String>) -> Result<ir::Block> {
        let is_entry = self.modules.is_empty();
        self.modules.insert(file.into(), Module::default());
        let mut checker = Checker {
            source: source.map(|text| std::sync::Arc::new(ir::Source {
                file: file.to_owned(), text: text.to_owned(),
            })),
            file, world: self, scopes: vec![HashMap::new()], returns: None,
            loops: 0, analysis: Analysis::default(),
            declarations: HashMap::new(), locals: HashMap::new(),
            fields: HashMap::new(), targets: HashMap::new(), abi_sites: HashMap::new(),
        };
        checker.declare(program, files)?;
        checker.bodies(program)?;
        let body = checker.lower(program, is_entry)?;
        checker.world.results.insert(file.into(), checker.analysis);
        Ok(body)
    }

    fn recursive(&self, ty: &Ty, active: &mut HashSet<Ty>, done: &mut HashSet<Ty>) -> bool {
        match ty {
            Ty::Array(inner, Some(_)) => self.recursive(inner, active, done),
            Ty::Struct { .. } if !done.contains(ty) => {
                if !active.insert(ty.clone()) {
                    return true;
                }
                if self.fields[ty].iter().any(|(_, field)| self.recursive(field, active, done)) {
                    return true;
                }
                active.remove(ty);
                done.insert(ty.clone());
                false
            }
            _ => false,
        }
    }
}

impl Checker<'_> {
    fn error(&self, kind: ErrorKind, span: &Span, message: impl Into<String>) -> SemanticError {
        SemanticError { kind, file: self.file.into(), span: span.clone(), message: message.into() }
    }

    fn module(&self) -> &Module {
        &self.world.modules[self.file]
    }

    fn import(&mut self, path: &str, span: &Span, files: &BTreeMap<String, String>) -> Result<String> {
        let key = relative(self.file, path).ok_or_else(|| self.error(InvalidImport, span, path))?;
        if self.world.results.contains_key(&key) || self.world.abis.contains_key(&key) {
            return Ok(key);
        }
        if self.world.modules.contains_key(&key) {
            return Err(self.error(ImportCycle, span, key));
        }
        let source = files.get(&key).ok_or_else(|| self.error(MissingImport, span, &key))?;
        if key.ends_with(".json") {
            let entries = abi::read(source).ok_or_else(|| self.error(InvalidAbi, span, &key))?;
            self.charge_abi(entries.iter().map(abi::Entry::nodes).sum(), span)?;
            self.world.abis.insert(key.clone(), entries);
        } else {
            let active = self.world.modules.len() - self.world.results.len();
            if active > MAX_IMPORT_DEPTH {
                return Err(self.error(InvalidImport, span, "import depth limit exceeded"));
            }
            let tokens = lex(source).map_err(|e| self.error(InvalidImport, span, format!("{key}: {e}")))?;
            let program = parse(&tokens, source.len()).map_err(|e| SemanticError {
                file: key.clone(), span: e.span.clone(), kind: InvalidImport, message: e.to_string(),
            })?;
            self.world.module(&key, &program, Some(source), files)?;
        }
        Ok(key)
    }

    fn declare(&mut self, program: &Program, files: &BTreeMap<String, String>) -> Result<()> {
        let mut names = HashMap::new();
        for item in &program.items {
            let (name, function) = match &item.value {
                Item::Import { name, .. } | Item::Struct { name, .. } => (name, false),
                Item::Function { name, .. } => (name, true),
                Item::Statement(_) => continue,
            };
            self.available(name, &item.span)?;
            if let Some(previous) = names.insert(name, function)
                && !(previous && function)
            {
                return Err(self.error(DuplicateName, &item.span, name));
            }
            match &item.value {
                Item::Import { path, .. } => {
                    let key = self.import(path, &item.span, files)?;
                    self.world.modules.get_mut(self.file).unwrap().imports.insert(name.clone(), key);
                }
                Item::Struct { exported, .. } => {
                    self.world.modules.get_mut(self.file).unwrap().structs.insert(name.clone(), *exported);
                }
                _ => (),
            }
        }
        for item in &program.items {
            match &item.value {
                Item::Struct { name, fields, .. } => {
                    let types = self.bindings(fields)?;
                    let members = fields.iter().map(|b| b.name.clone()).zip(types).collect();
                    self.world.fields.insert(self.local_struct(name), members);
                }
                Item::Function { name, exported, params, returns, .. } => {
                    let params = self.bindings(params)?;
                    let result = match returns {
                        Returns::Void => Ty::Void,
                        Returns::Single(ty) => self.resolve(ty)?,
                        Returns::Named(values) => Ty::Tuple(self.bindings(values)?),
                    };
                    let overloads = self.world.modules.get_mut(self.file).unwrap()
                        .functions.entry(name.clone()).or_default();
                    if overloads.iter().any(|f| f.params == params) {
                        return Err(self.error(DuplicateName, &item.span, name));
                    }
                    let id = self.world.next_function;
                    self.world.next_function += 1;
                    let function = Function { id, exported: *exported, params, result };
                    self.declarations.insert(item.span.start, function.clone());
                    overloads.push(function);
                }
                _ => (),
            }
        }
        let mut done = HashSet::new();
        for item in &program.items {
            if let Item::Struct { name, .. } = &item.value
                && self.world.recursive(&self.local_struct(name), &mut HashSet::new(), &mut done)
            {
                return Err(self.error(RecursiveType, &item.span, name));
            }
        }
        Ok(())
    }

    fn local_struct(&self, name: &str) -> Ty {
        Ty::Struct { module: self.file.into(), name: name.into() }
    }

    fn bindings(&self, bindings: &[Binding]) -> Result<Vec<Ty>> {
        let mut seen = HashSet::new();
        bindings.iter().map(|b| {
            if !seen.insert(&b.name) {
                return Err(self.error(DuplicateName, &b.span, &b.name));
            }
            self.resolve(&b.ty)
        }).collect()
    }

    fn resolve(&self, node: &Spanned<Type>) -> Result<Ty> {
        let span = &node.span;
        Ok(match &node.value {
            Type::Scalar(Token::Uint) => Ty::Uint,
            Type::Scalar(Token::Sint) => Ty::Sint,
            Type::Scalar(Token::Bool) => Ty::Bool,
            Type::Scalar(Token::Address) => Ty::Address,
            Type::Scalar(Token::Bytes) => Ty::Bytes,
            Type::Array { element, length } => {
                let len = length.as_ref().map(|n| n.parse::<usize>())
                    .transpose().map_err(|_| self.error(LiteralOutOfRange, span, "array length"))?;
                Ty::Array(Box::new(self.resolve(element)?), len)
            }
            Type::Named(path) => {
                let (file, name) = match path.as_slice() {
                    [name] => (self.file, name),
                    [ns, name] => (self.namespace(ns, span)?, name),
                    _ => return Err(self.error(UnknownType, span, path.join("."))),
                };
                let exported = self.world.modules.get(file).and_then(|m| m.structs.get(name))
                    .ok_or_else(|| self.error(UnknownType, span, path.join(".")))?;
                if file != self.file && !exported {
                    return Err(self.error(PrivateItem, span, name));
                }
                Ty::Struct { module: file.into(), name: name.clone() }
            }
            _ => return Err(self.error(UnknownType, span, "expected Mul type")),
        })
    }

    fn namespace(&self, ns: &str, span: &Span) -> Result<&str> {
        self.module().imports.get(ns).map(String::as_str)
            .ok_or_else(|| self.error(UnknownName, span, ns))
    }
}
