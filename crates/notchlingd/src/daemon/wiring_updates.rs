use crate::daemon_wiring::{Ops, Wired};
use crate::delegate_claude_pids::RealPids;
use crate::layout::Layout;
use crate::update_asks::UpdateAsks;
use crate::update_ops::{pending, Running, Shared, UpdateOps};
use notchling_engine::delegate::claude_jobs;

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
    let turns = wired.turns.clone();
    let jobs = claude_jobs::path(&layout.data_dir);
    let shells = wired.cluster.shells.clone();
    updates.set_runs(std::sync::Arc::new(move || {
        let scan = claude_jobs::Scan::new(&RealPids);
        let live = |job: &claude_jobs::Job| !job.finished && job.live_in(&scan);
        Running {
            pauses: turns.working(),
            jobs: claude_jobs::load(&jobs).into_iter().filter(live).count(),
            shells: shells.open_rows(),
        }
    }));
    ops.with_group(asks.clone())
        .with_cited(asks)
        .with_group(std::sync::Arc::new(Shared(updates)))
}
