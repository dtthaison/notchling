use crate::bots_ops::BotsOps;
use crate::daemon_wiring::{Ops, Wired};
use crate::layout::Layout;
use notchling_engine::bots::BotStore;
use std::sync::Arc;

pub fn wire(ops: Ops, wired: &Wired, layout: &Layout) -> Ops {
    let Ok(store) = BotStore::open(&layout.data_dir) else {
        return ops;
    };
    let group = BotsOps::new(
        Arc::new(store),
        wired.consent.clone(),
        wired.switches.bots.clone(),
        Arc::new(crate::acting_ops::now_ms),
    );
    ops.with_group(group.clone()).with_cited(group)
}
