use crate::agent_endpoints::Endpoints;
use crate::agent_mcp_ops::McpOps;
use crate::daemon_wiring::{Ops, Wired};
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
    ops.with_group(endpoints.clone())
        .with_cited(endpoints)
        .with_group(mcp.clone())
        .with_cited(mcp)
}
