use super::Parts;
use crate::daemon_wiring::Ops;
use crate::daemon_wiring_setup::{job_asks, session_asks};
use crate::git_ops::GitOps;
use notchling_engine::control::launcher::claude_path;
use notchling_engine::control::session::home_of;
use notchling_engine::control::RealLauncher;
use notchling_engine::git::SandboxedLauncher;
use std::path::Path;
use std::sync::Arc;

pub(super) fn wire(ops: Ops, parts: &Parts) -> Ops {
    let Parts {
        wired,
        layout,
        sessions,
        reads,
        folders,
        ..
    } = *parts;
    let claude = claude_path(Path::new(&home_of(&layout.roots())));
    let git = GitOps::new(
        Arc::new(SandboxedLauncher::new(Arc::new(RealLauncher::with_claude(
            claude,
        )))),
        folders.clone(),
    );
    let asks = wired
        .session_asks
        .get_or_init(|| session_asks(wired, layout, sessions, reads.clone()))
        .clone();
    wired.bridge.set_session_asks(asks.clone());
    ops.with_group(Arc::new(git))
        .with_reads(reads.clone())
        .with_session_asks(asks)
        .with_group(job_asks(wired, layout, sessions))
        .with_group(crate::session_asks::names::ops(layout))
        .with_cluster_asks(wired.cluster_asks_for(layout))
        .with_account_asks(wired.account_asks_for(layout))
}
