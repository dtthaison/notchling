use super::{run, Run};

pub const RUNS: &[Run] = &[
    run("delivery", crate::delivery_cli::run),
    run("release", crate::release_cli::run),
];
