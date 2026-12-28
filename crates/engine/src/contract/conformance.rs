use std::path::Path;

use super::{
    conformance_commands, conformance_delegate, conformance_held, conformance_notchling,
    conformance_notchling_drive, conformance_notchling_options, conformance_session_actions,
    conformance_session_start, conformance_subagents, conformance_surfaces, conformance_visualize,
};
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
        | Capability::FolderTrust
        | Capability::CatalogModels
        | Capability::ConversationRead
        | Capability::ConversationFollow
        | Capability::ConversationContext => conformance_notchling::check(tool, c, root),
        Capability::SessionStop | Capability::SessionRemove | Capability::TurnInterrupt => {
            if tool == Tool::Notchling {
                conformance_notchling_drive::check(tool, c, root)
            } else {
                conformance_session_actions::check(tool, c, root)
            }
        }
        Capability::TurnTakeBack if tool != Tool::Notchling => conformance_held::take_back(tool),
        Capability::SessionNew
        | Capability::SignalTurnFinished
        | Capability::TurnSend
        | Capability::TurnHold
        | Capability::TurnTakeBack
        | Capability::PromptPermission
        | Capability::PromptQuestion
        | Capability::SignalNeedsYou => conformance_notchling_drive::check(tool, c, root),
        Capability::TurnOptions => conformance_notchling_options::check(tool, c, root),
        Capability::ConversationVisualize => conformance_visualize::check(tool, root),
        Capability::SessionNewAgent => conformance_session_start::check(tool),
        Capability::PhoneReply => conformance_surfaces::phone_reply(registry, tool),
        Capability::CommandSlash => conformance_commands::check(tool, root),
        Capability::DelegateTarget => conformance_delegate::check(tool, root),
        Capability::DelegateCaller => conformance_delegate::caller(registry, tool),
        _ => Checked::NotWritten,
    }
}

#[cfg(test)]
#[path = "conformance_tests.rs"]
mod tests;
