use crate::agent_endpoints::Endpoints;
use crate::agent_mcp_ops::McpOps;
use crate::agent_review_ops::ReviewOps;
use crate::claude_mcp_ops::{ClaudeMcp, SystemOpen, VaultSecrets};
use crate::daemon_wiring::{Ops, Wired};
use crate::late_emit::Events;
use crate::layout::Layout;
use notchling_engine::providers::http_stream::TlsStream;
use std::sync::Arc;

pub fn wire(ops: Ops, wired: &Wired, layout: &Layout) -> Ops {
    let endpoints = Endpoints::new(
        wired.consent.clone(),
        wired.vault.clone(),
        layout.data_dir.clone(),
        Arc::new(TlsStream),
    );
    let mcp = McpOps::new(wired.consent.clone(), layout.data_dir.join("agent"));
    let claude = ClaudeMcp::new(
        wired.consent.clone(),
        Arc::new(VaultSecrets(wired.vault.clone())),
        Arc::new(SystemOpen),
        layout
            .claude_dir
            .parent()
            .unwrap_or(&layout.claude_dir)
            .to_path_buf(),
        None,
    );
    let reviewed = ReviewOps::new(Events::new(wired.events.clone(), wired.salt.clone()));
    ops.with_group(Arc::new(reviewed))
        .with_group(endpoints.clone())
        .with_cited(endpoints)
        .with_group(mcp.clone())
        .with_cited(mcp)
        .with_group(claude.clone())
        .with_cited(claude)
}
