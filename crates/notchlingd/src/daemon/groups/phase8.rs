use super::Parts;
use crate::daemon_wiring::Ops;

pub(super) fn wire(ops: Ops, parts: &Parts) -> Ops {
    crate::daemon_wiring_phase8::wire(ops, parts.wired, parts.layout)
}
