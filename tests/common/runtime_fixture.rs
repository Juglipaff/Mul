mod metrics {
    include!("metrics.rs");
}

fn fixture() -> &'static (Env, BTreeMap<String, String>) {
    static FIXTURE: OnceLock<(Env, BTreeMap<String, String>)> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let (env, imports, _) = Env::fixture();
        (env, imports)
    })
}
