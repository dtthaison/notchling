use crate::contract::chrome::Adapter;
use crate::contract::Tool;

pub const fn adapter() -> Adapter {
    Adapter {
        tool: Tool::Claude,
        setting: Some("claudeUseChrome"),
        how: "Claude in Chrome: the session starts with --chrome, and /chrome restarts it with it on or off",
    }
}
