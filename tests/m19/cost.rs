include!("budgets.rs");

fn violations(input: &Value, caps: [u64;6]) -> String {
    super::Cost::read(input).excess(super::Cost(caps)).join(", ")
}
