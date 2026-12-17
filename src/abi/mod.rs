use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Slot {
    Uint(u32),
    Int(u32),
    Bool,
    Address,
    Bytes,
    String,
    FixedBytes(u32),
    Tuple(Arc<[Slot]>),
    Array(Arc<Slot>, Option<usize>),
}

impl Slot {
    pub(crate) fn scalar(name: &str) -> Option<Self> {
        match name {
            "uint" => Some(Self::Uint(256)),
            "int" => Some(Self::Int(256)),
            "bool" => Some(Self::Bool),
            "address" => Some(Self::Address),
            "bytes" => Some(Self::Bytes),
            "string" => Some(Self::String),
            _ => {
                let (prefix, digits) = name.split_at(name.find(|c: char| c.is_ascii_digit())?);
                let n = digits.parse::<u32>().ok()?;
                if digits != n.to_string() {
                    return None;
                }
                match prefix {
                    "uint" if (8..=256).contains(&n) && n%8 == 0 => Some(Self::Uint(n)),
                    "int" if (8..=256).contains(&n) && n%8 == 0 => Some(Self::Int(n)),
                    "bytes" if (1..=32).contains(&n) => Some(Self::FixedBytes(n)),
                    _ => None,
                }
            }
        }
    }

    pub(crate) fn name(&self) -> String {
        match self {
            Self::Uint(n) => format!("uint{n}"),
            Self::Int(n) => format!("int{n}"),
            Self::Bool => "bool".into(),
            Self::Address => "address".into(),
            Self::Bytes => "bytes".into(),
            Self::String => "string".into(),
            Self::FixedBytes(n) => format!("bytes{n}"),
            Self::Tuple(fields) => canonical(fields),
            Self::Array(elem, size) => format!("{}[{}]", elem.name(), size.map(|n| n.to_string()).unwrap_or_default()),
        }
    }
}

pub(crate) fn canonical(slots: &[Slot]) -> String {
    format!("({})", slots.iter().map(Slot::name).collect::<Vec<_>>().join(","))
}
