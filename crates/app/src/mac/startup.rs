pub fn mark(step: &str) {
    if std::env::var_os(super::render::BENCH_ENV).is_some() {
        println!("startup: {step} {}", super::render::launch_lag_ms());
    }
}
