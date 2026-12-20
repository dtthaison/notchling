use crate::contract::chrome::Adapter;
use crate::contract::Tool;

pub const fn adapter() -> Adapter {
    Adapter {
        tool: Tool::Codex,
        setting: Some("codexUseChrome"),
        how: "Each turn starts codex with a Chrome DevTools MCP server (-c mcp_servers.notchling_chrome, chrome-devtools-mcp@1.15.0); nothing is written to config.toml",
    }
}
