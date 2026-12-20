use crate::daemon_wiring::{Ops, Wired};
use crate::layout::Layout;
use crate::update_asks::UpdateAsks;
use crate::update_ops::{pending, Shared, UpdateOps};

pub fn wire(ops: Ops, wired: &Wired, layout: &Layout) -> Ops {
    let install = wired.switches.install.clone();
    let asks = UpdateAsks::new(
        wired.consent.clone(),
        wired.versions.clone(),
        std::sync::Arc::new(move || install.is_on()),
    );
    let outbox = wired.outbox.clone();
    let held = std::sync::Arc::new(move || {
        let rows = outbox.store().list(None);
        rows.map(|rows| pending(rows.iter().map(|r| r.state)))
    });
    let updates = UpdateOps::for_daemon(&layout.data_dir, held);
    updates.set_consent(&wired.consent);
    ops.with_group(asks.clone())
        .with_cited(asks)
        .with_group(std::sync::Arc::new(Shared(updates)))
}
