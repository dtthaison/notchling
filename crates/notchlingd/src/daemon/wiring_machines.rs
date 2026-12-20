use crate::daemon_wiring::{Ops, Wired};
use crate::layout::Layout;

#[path = "../machine_asks.rs"]
pub mod machine_asks;
#[path = "../machine_asks_live.rs"]
pub mod machine_asks_live;
#[path = "../machine_asks_plans.rs"]
pub mod machine_asks_plans;
#[path = "../machines_ops.rs"]
pub mod machines_ops;

#[path = "../machine_cluster_add.rs"]
mod machine_cluster_add;
#[path = "../machine_cluster_late.rs"]
mod machine_cluster_late;
#[path = "../machine_update_runs.rs"]
mod machine_update_runs;
#[path = "../machine_updates.rs"]
mod machine_updates;

pub fn wire(ops: Ops, wired: &Wired, layout: &Layout) -> Ops {
    let machines = machine_asks_live::build(wired, layout);
    let asks = machine_asks::MachineAsks::with_inbox(machines.clone(), wired.inbox.clone());
    ops.with_group(std::sync::Arc::new(machines_ops::Reads(machines)))
        .with_group(asks.clone())
        .with_cited(asks)
}

#[cfg(test)]
#[path = "../machine_asks_live_tests.rs"]
mod machine_asks_live_tests;
#[cfg(test)]
#[path = "../machine_asks_rig.rs"]
pub mod machine_asks_rig;
#[cfg(test)]
#[path = "../machine_asks_tests.rs"]
mod machine_asks_tests;

#[cfg(test)]
#[path = "../machine_asks_failure_tests.rs"]
mod machine_asks_failure_tests;
#[cfg(test)]
#[path = "../machines_ops_tests.rs"]
mod machines_ops_tests;

#[cfg(test)]
#[path = "../machine_cluster_add_tests.rs"]
mod machine_cluster_add_tests;

#[cfg(test)]
#[path = "../machine_updates_tests.rs"]
mod machine_updates_tests;
