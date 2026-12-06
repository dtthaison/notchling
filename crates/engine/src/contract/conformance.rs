use std::path::Path;

use super::{conformance_notchling, conformance_subagents, conformance_surfaces};
use super::{Capability, Registry, Tool};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checked {
    Passed,
    NotWritten,
}

pub fn check(registry: &Registry, tool: Tool, c: Capability, root: &Path) -> Checked {
    match c {
        Capability::SubagentList
        | Capability::SubagentStatus
        | Capability::SubagentGlance
        | Capability::SubagentOpen => conformance_subagents::check(registry, tool, c, root),
        Capability::SessionList
        | Capability::SessionStatus
        | Capability::ConversationRead
        | Capability::ConversationFollow
        | Capability::ConversationContext => conformance_notchling::check(tool, c, root),
        Capability::PhoneReply => conformance_surfaces::phone_reply(registry, tool),
        _ => Checked::NotWritten,
    }
}
