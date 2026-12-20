use crate::contract::chrome::{Adapter, Apply};
use crate::contract::Tool;

pub const fn adapter() -> Adapter {
    Adapter {
        tool: Tool::Claude,
        setting: Some("claudeUseChrome"),
        apply: Apply::Restart,
        next_turn_op: None,
        how: "Claude in Chrome: the session starts with --chrome, and /chrome restarts it with it on or off",
    }
}
