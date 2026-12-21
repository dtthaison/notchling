use super::{run, Run};

pub const RUNS: &[Run] = &[
    run("machines", crate::machines_cli::run),
    run("network", crate::network_cli::run),
];
