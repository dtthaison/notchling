use super::{run, Run};

pub const RUNS: &[Run] = &[
    run("bot", crate::bots_cli::run),
    run("work", crate::work_cli::run),
    run("project", crate::project_cli::run),
    run("outputs", crate::outputs_cli::run_list),
    run("output", crate::outputs_cli::run),
];
