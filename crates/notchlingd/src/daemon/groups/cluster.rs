use super::Parts;
use crate::daemon_wiring::Ops;

pub(super) fn wire(ops: Ops, parts: &Parts) -> Ops {
    let cluster = &parts.wired.cluster;
    ops.with_group(cluster.ops.clone())
        .with_group(cluster.follow.clone())
        .with_group(cluster.dispatch.clone())
        .with_group(cluster.returns.clone())
        .with_shells(cluster.shells.clone())
        .with_cluster(cluster.forward(), cluster.remote.clone())
        .with_move_gate(cluster.gate.clone())
        .with_remote_prompts(cluster.prompts.clone())
}
