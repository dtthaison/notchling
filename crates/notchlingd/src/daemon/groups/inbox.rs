use super::Parts;
use crate::daemon_wiring::Ops;
use std::sync::Arc;

pub(super) fn wire(ops: Ops, parts: &Parts) -> Ops {
    let wired = parts.wired;
    ops.with_group(wired.inbox.clone())
        .with_group(Arc::new(crate::chat_ops::ChatOps::new(
            wired.acting.room.clone(),
        )))
        .with_group(wired.outbox.clone())
        .with_group(wired.ask.clone())
        .with_group(wired.vault.clone())
        .with_group(wired.consent.clone())
}
