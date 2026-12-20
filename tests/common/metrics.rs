use serde_json::Value;
use std::collections::BTreeMap;

pub const FIELDS: [&str; 6] = [
    "transaction gas", "execution gas", "program bytes",
    "calldata gas", "EVM steps", "peak frame bytes",
];

pub fn metric(row: &Value, key: &str) -> u64 {
    measured("benchmark", row, key)
}

pub fn signed(row: &Value, key: &str) -> i64 {
    i64::try_from(metric(row, key)).unwrap_or_else(|_| panic!("{key} exceeds i64"))
}

pub fn measured(label: &str, row: &Value, key: &str) -> u64 {
    let value = match key {
        "program.bytes" => &row["program"]["bytes"],
        _ => &row[key],
    };
    value.as_u64().unwrap_or_else(|| {
        panic!("{label}: expected unsigned integer for {key}, got {value}")
    })
}

pub fn difference(actual: &Value, base: &Value, key: &str) -> i128 {
    i128::from(measured("candidate", actual, key)) - i128::from(measured("control", base, key))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost(pub [u64; 6]);

impl Cost {
    pub fn checked_program(row: &Value, code: &[u8], input: &[u8]) -> Self {
        use sha3::{Digest, Keccak256};

        let cost = Self::read(row);
        let [tx, gas, size, calldata, steps, peak] = cost.0;
        let zeroes = input.iter().filter(|&&byte| byte == 0).count();
        assert_eq!(row["program"]["keccak"], revm::primitives::hex::encode(Keccak256::digest(code)));
        assert_eq!(size, code.len() as u64);
        assert_eq!(metric(row, "calldata_bytes"), input.len() as u64);
        assert_eq!(row["zero_bytes"], zeroes);
        assert_eq!(calldata, (16 * input.len() - 12 * zeroes) as u64);
        assert_eq!(tx + metric(row, "refund"), 21_000 + calldata + gas);
        assert!(steps > 0 && peak > 0 && peak % 32 == 0);
        cost
    }

    pub fn read(row: &Value) -> Self {
        Self(["tx_gas", "execution_gas", "program.bytes", "calldata_gas", "steps", "peak_frame_bytes"]
            .map(|key| metric(row, key)))
    }

    pub fn excess(self, limit: Self) -> Vec<String> {
        FIELDS.iter().zip(self.0).zip(limit.0).filter_map(|((field, value), cap)| {
            (value > cap).then(|| format!("{field} {value} exceeds {cap}"))
        }).collect()
    }

    pub fn bound(self, name: &str, caps: [u64; 6]) {
        let errors = self.excess(Self(caps));
        assert!(errors.is_empty(), "{name}: {}", errors.join(", "));
    }

    pub fn peak(self) -> u64 {
        self.0[5]
    }
}

pub fn references<const N: usize>(text: &str, header: &str) -> BTreeMap<String, [u64; N]> {
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some(header), "unexpected performance reference header");
    let mut rows = BTreeMap::new();
    for line in lines {
        let mut parts = line.split_whitespace();
        let name = parts.next().expect("empty performance reference row");
        let values = std::array::from_fn(|i| {
            let column = header.split_whitespace().nth(i + 1).unwrap();
            parts.next().and_then(|s| s.parse::<u64>().ok()).filter(|&v| v > 0)
                .unwrap_or_else(|| panic!("{name}: missing or invalid {column}"))
        });
        assert!(parts.next().is_none(), "{name}: extra columns");
        assert!(rows.insert(name.to_owned(), values).is_none(), "duplicate reference {name}");
    }
    assert!(!rows.is_empty(), "empty performance reference");
    rows
}
