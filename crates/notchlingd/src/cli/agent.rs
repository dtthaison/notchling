use super::{run, Run};

pub const RUNS: &[Run] = &[
    run("agent", crate::agent_cli::run),
    run("delegate", crate::delegate_cli::run),
    run("delegate-models", crate::delegate_cli::models),
    run("models", crate::models_cli::run),
    run("mcp", crate::claude_mcp_cli::run),
];
