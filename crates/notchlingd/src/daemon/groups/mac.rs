use super::Parts;
use crate::awake_ops::AwakeOps;
use crate::daemon_wiring::Ops;
use crate::organizations_ops::OrganizationsOps;
use crate::tailscale_ops::TailscaleOps;
use std::sync::Arc;

pub(super) fn wire(ops: Ops, parts: &Parts) -> Ops {
    let Parts {
        wired,
        layout,
        folders,
        ..
    } = *parts;
    ops.with_group(Arc::new(AwakeOps::new(wired.awake.clone())))
        .with_group(crate::chrome_ops::chrome_status::ops(&layout.data_dir))
        .with_group(Arc::new(OrganizationsOps::for_daemon(
            layout,
            folders.clone(),
        )))
        .with_group(Arc::new(TailscaleOps::for_layout(layout)))
        .with_group(wired.codex_children.clone())
}
