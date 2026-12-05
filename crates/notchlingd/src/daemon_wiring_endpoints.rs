use crate::agent_endpoints::Endpoints;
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
    ops.with_group(endpoints.clone()).with_cited(endpoints)
}
