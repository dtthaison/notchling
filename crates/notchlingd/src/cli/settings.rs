use super::{run, Run};

pub const RUNS: &[Run] = &[
    run("switch", crate::switch_cli::run),
    run("settings", crate::settings_cli::run),
];
