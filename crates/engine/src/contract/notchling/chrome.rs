use crate::contract::chrome::{Adapter, Apply};
use crate::contract::Tool;

pub const fn adapter() -> Adapter {
    Adapter {
        tool: Tool::Notchling,
        setting: None,
        apply: Apply::Restart,
        next_turn_op: None,
        how: "not supported: the hosted agent has no Chrome adapter",
    }
}
