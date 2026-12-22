use super::{run, Run};

pub const RUNS: &[Run] = &[run("github", crate::github_cli::run)];
