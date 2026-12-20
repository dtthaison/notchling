use crate::contract::chrome::Adapter;
use crate::contract::Tool;

pub const fn adapter() -> Adapter {
    Adapter {
        tool: Tool::Notchling,
        setting: None,
        how: "not supported: the hosted agent has no Chrome adapter",
    }
}
