use super::{run, Run};

pub const RUNS: &[Run] = &[
    run("checks", crate::checks_cli::run),
    run("file", crate::file_cli::run),
];
