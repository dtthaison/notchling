use crate::contract::chrome::Adapter;
use crate::contract::Tool;

pub const fn adapter() -> Adapter {
    Adapter {
        tool: Tool::Antigravity,
        setting: None,
        how: "not supported: agy takes no MCP server for one session",
    }
}
