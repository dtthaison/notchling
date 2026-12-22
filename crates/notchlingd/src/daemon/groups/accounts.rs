use super::Parts;
use crate::daemon_wiring::Ops;

pub(super) fn wire(ops: Ops, parts: &Parts) -> Ops {
    let wired = parts.wired;
    ops.with_group(wired.accounts.clone())
        .with_group(wired.install.clone())
        .with_group(wired.models.clone())
        .with_group(wired.cost_profile.clone())
        .with_group(wired.sidecar.clone())
        .with_group(wired.providers.clone())
        .with_group(wired.limits.clone())
        .with_group(crate::cost_report_ops::shared(
            wired.limits.cost(),
            &parts.layout.data_dir,
        ))
        .with_group(wired.catalog.clone())
}
