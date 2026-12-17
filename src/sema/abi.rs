use super::*;
use std::sync::Arc;
use serde_json::Value as Json;
use sha3::{Digest, Keccak256};

use crate::abi::{canonical, Slot};

impl Slot {
    pub(crate) fn suggested(&self) -> Option<Ty> {
        match self {
            Self::Bool => Some(Ty::Bool),
            Self::Address => Some(Ty::Address),
            Self::Uint(_) => Some(Ty::Uint),
            Self::Int(_) => Some(Ty::Sint),
            Self::Bytes | Self::FixedBytes(_) | Self::String => Some(Ty::Bytes),
            Self::Array(elem, size) => Some(Ty::Array(Box::new(elem.suggested()?), *size)),
            Self::Tuple(_) => None,
        }
    }

    pub(crate) fn compatible<T>(&self, ty: &Ty, fields: &HashMap<Ty, Vec<T>>, field_type: fn(&T) -> &Ty) -> bool {
        self.matches_type(ty, fields, field_type, &mut HashSet::new())
    }

    fn matches_type<'a, T>(
        &self, ty: &'a Ty, fields: &'a HashMap<Ty, Vec<T>>, field_type: fn(&T) -> &Ty,
        seen: &mut HashSet<(*const Slot, &'a Ty)>,
    ) -> bool {
        match (self, ty) {
            (Self::Tuple(slots), Ty::Struct { .. }) => {
                let Some(members) = fields.get(ty) else { return false };
                slots.len() == members.len() && (!seen.insert((slots.as_ptr(), ty))
                    || slots.iter().zip(members).all(|(s, member)|
                        s.matches_type(field_type(member), fields, field_type, seen)))
            }
            (Self::Array(slot, len), Ty::Array(inner, n)) =>
                len == n && slot.matches_type(inner, fields, field_type, seen),
            (Self::Uint(n) | Self::Int(n), _) if !(8..=256).contains(n) || n%8 != 0 => false,
            (Self::FixedBytes(n), _) if !(1..=32).contains(n) => false,
            _ => self.suggested().as_ref() == Some(ty),
        }
    }

    fn nodes(&self) -> usize {
        1 + match self {
            Self::Tuple(fields) => fields.iter().map(Self::nodes).sum(),
            Self::Array(child, _) => child.nodes(),
            _ => 0,
        }
    }
}

#[derive(Clone)]
pub(super) struct Entry {
    kind: String,
    name: String,
    inputs: Arc<[Slot]>,
    outputs: Arc<[Slot]>,
}

impl Entry {
    pub(super) fn nodes(&self) -> usize {
        let inputs: usize = self.inputs.iter().map(Slot::nodes).sum();
        if self.kind == "function" {
            inputs + self.outputs.iter().map(Slot::nodes).sum::<usize>()
        } else {
            inputs
        }
    }
}

const MAX_ABI_DEPTH: usize = 64;
const SIGNATURE_NODES: usize = 16_384;
const COMPILATION_NODES: usize = 524_288;
const EXPANSION_LIMIT: &str = "ABI type expansion limit exceeded";

#[derive(Clone)]
struct Expanded {
    slot: Slot,
    nodes: usize,
    depth: usize,
}

#[derive(Default)]
pub(super) struct Layouts {
    used: usize,
    records: HashMap<Ty, Expanded>,
    composites: HashSet<Slot>,
}

impl Layouts {
    fn intern(&mut self, slot: Slot) -> Slot {
        if let Some(existing) = self.composites.get(&slot) {
            return existing.clone();
        }
        self.composites.insert(slot.clone());
        slot
    }

    fn expand(
        &mut self, fields: &HashMap<Ty, Vec<(String, Ty)>>, ty: &Ty, active: &mut HashSet<Ty>,
        remaining: &mut usize, depth: usize,
    ) -> std::result::Result<Expanded, &'static str> {
        if depth > MAX_ABI_DEPTH || *remaining == 0 { return Err(EXPANSION_LIMIT); }
        if let Ty::Struct { .. } = ty && let Some(record) = self.records.get(ty) {
            if depth + record.depth > MAX_ABI_DEPTH { return Err(EXPANSION_LIMIT); }
            *remaining = remaining.checked_sub(record.nodes).ok_or(EXPANSION_LIMIT)?;
            return Ok(record.clone());
        }
        let before = *remaining;
        *remaining -= 1;
        let mut nested = 0;
        let slot = match ty {
            Ty::Uint => Slot::Uint(256),
            Ty::Sint => Slot::Int(256),
            Ty::Bool => Slot::Bool,
            Ty::Address => Slot::Address,
            Ty::Bytes => Slot::Bytes,
            Ty::Array(inner, size) => {
                let child = self.expand(fields, inner, active, remaining, depth + 1)?;
                nested = child.depth + 1;
                Slot::Array(Arc::new(child.slot), *size)
            }
            Ty::Struct { .. } => {
                if !active.insert(ty.clone()) { return Err("recursive ABI tuple"); }
                let mut slots = Vec::new();
                for (_, field) in &fields[ty] {
                    let child = self.expand(fields, field, active, remaining, depth + 1)?;
                    nested = nested.max(child.depth + 1);
                    slots.push(child.slot);
                }
                active.remove(ty);
                Slot::Tuple(slots.into())
            }
            _ => return Err("not an ABI slot"),
        };
        let result = Expanded { slot, nodes: before - *remaining, depth: nested };
        if matches!(ty, Ty::Struct { .. }) {
            self.records.insert(ty.clone(), result.clone());
        }
        Ok(result)
    }
}

fn parameters(value: &Json, depth: usize) -> Option<Vec<Slot>> {
    value.as_array()?.iter().map(|param| {
        if param.get("name").is_some_and(|name| !name.is_string()) {
            return None;
        }
        let mut chunks = param.get("type")?.as_str()?.split('[');
        let name = chunks.next()?;
        let level = depth + chunks.clone().count();
        if level > MAX_ABI_DEPTH { return None; }
        let mut slot = match name {
            "tuple" => Slot::Tuple(parameters(param.get("components")?, level + 1)?.into()),
            name => Slot::scalar(name)?,
        };
        for suffix in chunks {
            let digits = suffix.strip_suffix(']')?;
            let size = if digits.is_empty() { None } else { Some(digits.parse().ok()?) };
            slot = Slot::Array(Arc::new(slot), size);
        }
        Some(slot)
    }).collect()
}

pub(super) fn read(source: &str) -> Option<Vec<Entry>> {
    let json: Json = serde_json::from_str(source).ok()?;
    json.as_array()?.iter().map(|item| {
        let kind = item.get("type")?.as_str()?;
        let mutability = item.get("stateMutability").and_then(Json::as_str);
        match (kind, mutability) {
            ("function", Some("view" | "pure"))
            | ("function" | "constructor" | "fallback", Some("payable" | "nonpayable"))
            | ("receive", Some("payable")) | ("error", None) => (),
            ("event", None) => {
                item.get("anonymous")?.as_bool()?;
                for input in item.get("inputs")?.as_array()? {
                    input.get("indexed")?.as_bool()?;
                }
            }
            _ => return None,
        }
        let name = match kind {
            "function" | "event" | "error" => item.get("name")?.as_str().filter(|s| !s.is_empty())?,
            "constructor" | "fallback" | "receive" => kind,
            _ => return None,
        };
        let inputs: Arc<[Slot]> = match kind {
            "fallback" | "receive" => Vec::new(),
            _ => parameters(item.get("inputs")?, 0)?,
        }.into();
        let outputs = match kind {
            "function" => parameters(item.get("outputs")?, 0)?.into(),
            "error" => inputs.clone(),
            _ => Arc::default(),
        };
        Some(Entry { name: name.into(), kind: kind.into(), inputs, outputs })
    }).collect()
}

impl Checker<'_> {
    pub(super) fn charge_abi(&mut self, nodes: usize, span: &Span) -> Result<()> {
        let layouts = &mut self.world.layouts;
        if nodes > COMPILATION_NODES - layouts.used {
            return Err(self.error(InvalidAbiType, span,
                format!("compilation-wide ABI expansion budget exceeded ({COMPILATION_NODES} nodes)")));
        }
        layouts.used += nodes;
        Ok(())
    }

    fn slot(&mut self, input: &Spanned<Type>, remaining: &mut usize, depth: usize) -> Result<Slot> {
        if depth > MAX_ABI_DEPTH || *remaining == 0 {
            return Err(self.error(InvalidAbiType, &input.span, "ABI type expansion limit exceeded"));
        }
        *remaining -= 1;
        match &input.value {
            Type::Array { element, length } => {
                let size = length.as_ref().map(|n| n.parse()).transpose()
                    .map_err(|_| self.error(InvalidAbiType, &input.span, "invalid array size"))?;
                let child = self.slot(element, remaining, depth + 1)?;
                Ok(self.world.layouts.intern(Slot::Array(Arc::new(child), size)))
            }
            Type::Tuple(parts) => {
                let fields = parts.iter().map(|p| self.slot(p, remaining, depth + 1)).collect::<Result<Vec<_>>>()?;
                Ok(self.world.layouts.intern(Slot::Tuple(fields.into())))
            }
            Type::Named(names) if names.len() == 1 && Slot::scalar(&names[0]).is_some() => {
                Ok(Slot::scalar(&names[0]).unwrap())
            }
            _ => {
                let ty = self.resolve(input).map_err(|mut e| {
                    if e.kind == UnknownType {
                        e.kind = InvalidAbiType;
                    }
                    e
                })?;
                *remaining += 1;
                self.world.layouts.expand(&self.world.fields, &ty, &mut HashSet::new(), remaining, depth)
                    .map(|layout| layout.slot)
                    .map_err(|reason| self.error(InvalidAbiType, &input.span, reason))
            }
        }
    }

    fn entry(&mut self, base: &Value, method: &str) -> Result<Entry> {
        let Expr::Signature { callee, inputs } = &base.value else {
            return Err(self.error(InvalidAbiItem, &base.span, "expected signature"));
        };
        let mut remaining = SIGNATURE_NODES;
        let slots = inputs.iter().map(|t| self.slot(t, &mut remaining, 0)).collect::<Result<Vec<_>>>()?;
        self.charge_abi(SIGNATURE_NODES - remaining, &base.span)?;
        let Some(callee) = callee else {
            let slots: Arc<[Slot]> = slots.into();
            return Ok(Entry { kind: "tuple".into(), name: String::new(), inputs: slots.clone(), outputs: slots });
        };
        let Expr::Field { base: ns, name } = &callee.value else {
            return Err(self.error(InvalidAbiItem, &callee.span, "expected qualified item"));
        };
        let Expr::Ident(alias) = &ns.value else {
            return Err(self.error(InvalidAbiItem, &ns.span, "expected ABI namespace"));
        };
        let path = self.namespace(alias, &ns.span)?;
        let entries = self.world.abis.get(path).ok_or_else(|| self.error(InvalidAbiItem, &ns.span, alias))?;
        let named: Vec<_> = entries.iter().filter(|e| e.name == *name).collect();
        if named.is_empty() {
            return Err(self.error(UnknownName, &base.span, name));
        }
        let mut matching = named.iter().copied().filter(|e| e.inputs.as_ref() == slots.as_slice());
        let entry = matching.next().ok_or_else(|| {
            let options = named.iter().map(|e| format!("{name}{}", canonical(&e.inputs))).collect::<Vec<_>>();
            self.error(NoMatchingOverload, &base.span, format!("available: {}", options.join(", ")))
        })?;
        if matching.next().is_some() {
            return Err(self.error(AmbiguousOverload, &base.span, name));
        }
        if !matches!(entry.kind.as_str(), "function" | "error" | "constructor") {
            return Err(self.error(InvalidAbiItem, &base.span, name));
        }
        let entry = entry.clone();
        if method == "decode" && entry.kind == "function" {
            self.charge_abi(entry.outputs.iter().map(Slot::nodes).sum(), &base.span)?;
        }
        Ok(entry)
    }

    pub(super) fn abi_method(&mut self, base: &Value, method: &str, args: Option<&[Value]>, hint: Option<&Ty>, span: &Span) -> Result<Fact> {
        let entry = if let Some(known) = self.abi_sites.get(&base.span) {
            known.clone()
        } else {
            let resolved = self.entry(base, method)?;
            self.abi_sites.insert(base.span.clone(), resolved.clone());
            resolved
        };
        let selector = matches!(entry.kind.as_str(), "function" | "error").then(|| {
            let signature = format!("{}{}", entry.name, canonical(&entry.inputs));
            let hash = Keccak256::digest(signature.as_bytes());
            [hash[0], hash[1], hash[2], hash[3]]
        });
        match (method, args) {
            ("selector", Some(_)) => Err(self.error(NotCallable, span, "selector is a property")),
            ("selector", None) if matches!(entry.kind.as_str(), "function" | "error") => {
                Ok(Fact::known(Ty::Bytes, selector.unwrap().to_vec()))
            }
            ("encode", Some(args)) => {
                self.arity(args.len(), entry.inputs.len(), span)?;
                for (arg, slot) in args.iter().zip(entry.inputs.iter()) {
                    let actual = self.single(arg, slot.suggested().as_ref())?;
                    if !slot.compatible(&actual.ty, &self.world.fields, |(_, t)| t) {
                        return Err(self.error(TypeMismatch, &arg.span, format!("expected ABI {}", slot.name())));
                    }
                }
                self.targets.insert(span.clone(), ir::Target::Encode { slots: entry.inputs.to_vec(), selector });
                Ok(Fact::runtime(Ty::Bytes))
            }
            ("decode", Some(args)) if entry.kind != "constructor" => {
                self.arguments(args, &[Ty::Bytes], span)?;
                let destinations = match hint {
                    Some(Ty::Tuple(types)) => types.clone(),
                    Some(ty) => vec![ty.clone()],
                    None => entry.outputs.iter().map(|s| s.suggested()
                        .ok_or_else(|| self.error(TypeMismatch, span, "tuple needs a destination type")))
                        .collect::<Result<Vec<_>>>()?,
                };
                self.arity(destinations.len(), entry.outputs.len(), span)?;
                for (slot, ty) in entry.outputs.iter().zip(&destinations) {
                    if !slot.compatible(ty, &self.world.fields, |(_, t)| t) {
                        return Err(self.error(TypeMismatch, span, format!("cannot decode {} as {ty:?}", slot.name())));
                    }
                }
                let ty = match destinations.as_slice() {
                    [] => Ty::Void,
                    [ty] if !matches!(hint, Some(Ty::Tuple(_))) => ty.clone(),
                    _ => Ty::Tuple(destinations),
                };
                let selector = if entry.kind == "error" { selector } else { None };
                self.targets.insert(span.clone(), ir::Target::Decode { slots: entry.outputs.to_vec(), selector });
                Ok(Fact::runtime(ty))
            }
            _ => Err(self.error(InvalidAbiItem, span, method)),
        }
    }
}
