pub fn mark(step: &str) {
    if std::env::var_os(super::render::BENCH_ENV).is_some() {
        eprintln!("startup: {step} {}", super::render::launch_lag_ms());
    }
}
