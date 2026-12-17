include!("budgets.rs");

fn violations(input: &Value, caps: [u64;6]) -> String {
    let cost = super::Cost::read(input);
    match std::panic::catch_unwind(|| cost.bound("M19",caps)) {
        Ok(()) => String::new(),
        Err(err) => {
            let message = err.downcast_ref::<String>().expect("budget diagnostic");
            assert!(message.contains("M19"));
            message.clone()
        }
    }
}
