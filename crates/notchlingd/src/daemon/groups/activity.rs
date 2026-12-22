use super::Parts;
use crate::activity_ops::{self, ActivityOps};
use crate::daemon_wiring::Ops;
use std::sync::Arc;

pub(super) fn wire(ops: Ops, parts: &Parts) -> Ops {
    let wired = parts.wired;
    match wired.log.get() {
        Some((db, log)) => ops
            .with_group(Arc::new(activity_ops::for_log(
                db,
                parts.sessions,
                &wired.salt,
            )))
            .with_group(log.clone()),
        None => ops.with_group(Arc::new(ActivityOps::for_daemon(parts.layout))),
    }
}
