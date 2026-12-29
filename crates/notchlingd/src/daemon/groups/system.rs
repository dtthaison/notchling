use super::Parts;
use crate::capabilities_ops;
use crate::daemon_wiring::Ops;
use crate::daemon_wiring_setup::shells_ops;
use crate::late_emit::Events;
use crate::switches::SwitchOps;
use std::sync::Arc;

pub(super) fn wire(ops: Ops, parts: &Parts) -> Ops {
    let wired = parts.wired;
    ops.with_group(Arc::new(
        SwitchOps::new(wired.switches.clone(), wired.acting.room.clone())
            .with_events(Events::new(wired.events.clone(), wired.salt.clone())),
    ))
    .with_group(Arc::new(capabilities_ops::CapabilitiesOps::wired(wired)))
    .with_group(shells_ops(
        parts.layout,
        parts.identity.clone(),
        wired.shells_watch.progress(),
        wired.shells_watch.open_shells_reader(),
    ))
}
