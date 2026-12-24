#[allow(dead_code)]
mod suite {
    include!("cliff_cases.rs");
}

fn main() {
    suite::run_cliffs();
}
