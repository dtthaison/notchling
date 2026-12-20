use crate::contract::chrome::{Adapter, Apply};
use crate::contract::Tool;

pub const fn adapter() -> Adapter {
    Adapter {
        tool: Tool::Notchling,
        setting: None,
        apply: Apply::Restart,
        how: "not supported: the hosted agent has no Chrome adapter",
    }
}
