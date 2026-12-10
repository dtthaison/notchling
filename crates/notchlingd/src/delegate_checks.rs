use crate::checks_gate::project_of;
use notchling_engine::checks::gate::summary;
use notchling_engine::checks::runner::{RunResult, Verdict};
use notchling_engine::delegate::deps::{EndChecks, Ended};
use notchling_local_api::{ops, Client, ClientKind};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub const FULL_SET: &str = "full";
pub const FULL_WAIT: Duration = Duration::from_secs(2 * 60 * 60 + 60);

pub fn ended_of(reply: &Value) -> Option<Ended> {
    let result = reply.get("run")?.get("result")?.clone();
    let result: RunResult = serde_json::from_value(result).ok()?;
    Some(match result.verdict {
        Verdict::Pass | Verdict::Skipped => Ended::Green,
        _ => Ended::Failed(summary(&result)),
    })
}

pub fn run_full(socket: &Path, folder: &Path) -> Option<Ended> {
    let root = project_of(folder)?;
    let mut client = Client::connect(socket, ClientKind::Cli, env!("CARGO_PKG_VERSION")).ok()?;
    client.set_timeout(FULL_WAIT);
    let reply = client
        .call(
            ops::CHECKS_RUN,
            json!({"path": root.display().to_string(), "set": FULL_SET}),
        )
        .ok()?;
    ended_of(&reply)
}

pub fn end_checks(socket: PathBuf) -> EndChecks {
    Arc::new(move |folder: &Path| run_full(&socket, folder))
}

#[cfg(test)]
#[path = "delegate_checks_tests.rs"]
mod delegate_checks_tests;
