use super::Parts;
use crate::daemon_wiring::Ops;

pub(super) fn wire(ops: Ops, parts: &Parts) -> Ops {
    let wired = parts.wired;
    ops.with_group(wired.settings.clone())
        .with_group(wired.versions.clone())
}
