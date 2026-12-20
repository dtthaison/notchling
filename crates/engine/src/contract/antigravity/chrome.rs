use crate::contract::chrome::{Adapter, Apply};
use crate::contract::Tool;

pub const fn adapter() -> Adapter {
    Adapter {
        tool: Tool::Antigravity,
        setting: None,
        apply: Apply::Restart,
        next_turn_op: None,
        how: "not supported: agy has no flag for an MCP server on one session; agy mcp add writes its settings for every session",
    }
}
