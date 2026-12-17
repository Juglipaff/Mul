use super::*;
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

    fn compatible(&self, ty: &Ty, world: &World) -> bool {
        match (self, ty) {
            (Self::Tuple(slots), Ty::Struct { .. }) => {
                let fields = &world.fields[ty];
                slots.len() == fields.len() && slots.iter().zip(fields)
                    .all(|(slot, (_, field))| slot.compatible(field, world))
            }
            (Self::Array(slot, len), Ty::Array(inner, n)) => len == n && slot.compatible(inner, world),
            _ => self.suggested().as_ref() == Some(ty),
        }
    }
}

#[derive(Clone)]
pub(super) struct Entry {
    kind: String,
    name: String,
    inputs: Vec<Slot>,
    outputs: Vec<Slot>,
}

const MAX_ABI_DEPTH: usize = 64;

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
            "tuple" => Slot::Tuple(parameters(param.get("components")?, level + 1)?),
            name => Slot::scalar(name)?,
        };
        for suffix in chunks {
            let digits = suffix.strip_suffix(']')?;
            let size = if digits.is_empty() { None } else { Some(digits.parse().ok()?) };
            slot = Slot::Array(Box::new(slot), size);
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
        let inputs = match kind {
            "fallback" | "receive" => Vec::new(),
            _ => parameters(item.get("inputs")?, 0)?,
        };
        let outputs = match kind {
            "function" => parameters(item.get("outputs")?, 0)?,
            "error" => inputs.clone(),
            _ => Vec::new(),
        };
        Some(Entry { name: name.into(), kind: kind.into(), inputs, outputs })
    }).collect()
}

impl Checker<'_> {
    fn expand(&self, ty: &Ty, active: &mut HashSet<Ty>, span: &Span, remaining: &mut usize, depth: usize) -> Result<Slot> {
        if depth > MAX_ABI_DEPTH || *remaining == 0 {
            return Err(self.error(InvalidAbiType, span, "ABI type expansion limit exceeded"));
        }
        *remaining -= 1;
        Ok(match ty {
            Ty::Uint => Slot::Uint(256),
            Ty::Sint => Slot::Int(256),
            Ty::Bool => Slot::Bool,
            Ty::Address => Slot::Address,
            Ty::Bytes => Slot::Bytes,
            Ty::Array(inner, size) => Slot::Array(Box::new(self.expand(inner, active, span, remaining, depth + 1)?), *size),
            Ty::Struct { .. } => {
                if !active.insert(ty.clone()) {
                    return Err(self.error(InvalidAbiType, span, "recursive ABI tuple"));
                }
                let slots = self.world.fields[ty].iter().map(|(_, t)| self.expand(t, active, span, remaining, depth + 1))
                    .collect::<Result<_>>()?;
                active.remove(ty);
                Slot::Tuple(slots)
            }
            _ => return Err(self.error(InvalidAbiType, span, "not an ABI slot")),
        })
    }

    fn slot(&self, input: &Spanned<Type>, remaining: &mut usize, depth: usize) -> Result<Slot> {
        if depth > MAX_ABI_DEPTH || *remaining == 0 {
            return Err(self.error(InvalidAbiType, &input.span, "ABI type expansion limit exceeded"));
        }
        *remaining -= 1;
        match &input.value {
            Type::Array { element, length } => {
                let size = length.as_ref().map(|n| n.parse()).transpose()
                    .map_err(|_| self.error(InvalidAbiType, &input.span, "invalid array size"))?;
                Ok(Slot::Array(Box::new(self.slot(element, remaining, depth + 1)?), size))
            }
            Type::Tuple(parts) => Ok(Slot::Tuple(parts.iter().map(|p| self.slot(p, remaining, depth + 1)).collect::<Result<_>>()?)),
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
                self.expand(&ty, &mut HashSet::new(), &input.span, remaining, depth)
            }
        }
    }

    fn entry(&self, base: &Value) -> Result<Entry> {
        let Expr::Signature { callee, inputs } = &base.value else {
            return Err(self.error(InvalidAbiItem, &base.span, "expected signature"));
        };
        let mut remaining = 16_384;
        let slots = inputs.iter().map(|t| self.slot(t, &mut remaining, 0)).collect::<Result<Vec<_>>>()?;
        let Some(callee) = callee else {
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
        let mut matching = named.iter().copied().filter(|e| e.inputs == slots);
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
        Ok(entry.clone())
    }

    pub(super) fn abi_method(&mut self, base: &Value, method: &str, args: Option<&[Value]>, hint: Option<&Ty>, span: &Span) -> Result<Fact> {
        let entry = self.entry(base)?;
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
                for (arg, slot) in args.iter().zip(&entry.inputs) {
                    let actual = self.single(arg, slot.suggested().as_ref())?;
                    if !slot.compatible(&actual.ty, self.world) {
                        return Err(self.error(TypeMismatch, &arg.span, format!("expected ABI {}", slot.name())));
                    }
                }
                self.targets.insert(span.clone(), ir::Target::Encode { slots: entry.inputs, selector });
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
                    if !slot.compatible(ty, self.world) {
                        return Err(self.error(TypeMismatch, span, format!("cannot decode {} as {ty:?}", slot.name())));
                    }
                }
                let ty = match destinations.as_slice() {
                    [] => Ty::Void,
                    [ty] if !matches!(hint, Some(Ty::Tuple(_))) => ty.clone(),
                    _ => Ty::Tuple(destinations),
                };
                let selector = if entry.kind == "error" { selector } else { None };
                self.targets.insert(span.clone(), ir::Target::Decode { slots: entry.outputs, selector });
                Ok(Fact::runtime(ty))
            }
            _ => Err(self.error(InvalidAbiItem, span, method)),
        }
    }
}
