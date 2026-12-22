use super::{run, Run};

pub const RUNS: &[Run] = &[
    run("disk", crate::disk::cli::run),
    run("diagnostics", crate::diagnostics::cli::run),
    run("perf", crate::diagnostics::perf_cli::run),
];
