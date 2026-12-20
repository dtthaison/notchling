use crate::contract::chrome::{Adapter, Apply};
use crate::contract::Tool;

pub const fn adapter() -> Adapter {
    Adapter {
        tool: Tool::Codex,
        setting: Some("codexUseChrome"),
        apply: Apply::NextTurn,
        next_turn_op: Some("codex.chrome"),
        how: "Each turn starts codex with a Chrome DevTools MCP server (-c mcp_servers.notchling_chrome, chrome-devtools-mcp@1.15.0); nothing is written to config.toml; a change for one session applies from its next turn",
    }
}
