use std::path::Path;

use super::{
    conformance_notchling, conformance_notchling_drive, conformance_notchling_options,
    conformance_subagents, conformance_surfaces,
};
use super::{Capability, Registry, Tool};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checked {
    Passed,
    CoveredBy(&'static str),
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
        Capability::SessionNew
        | Capability::SessionStop
        | Capability::SessionRemove
        | Capability::TurnInterrupt
        | Capability::SignalTurnFinished
        | Capability::TurnSend
        | Capability::TurnHold
        | Capability::TurnTakeBack
        | Capability::PromptPermission
        | Capability::PromptQuestion
        | Capability::SignalNeedsYou => conformance_notchling_drive::check(tool, c, root),
        Capability::TurnOptions => conformance_notchling_options::check(tool, c, root),
        Capability::PhoneReply => conformance_surfaces::phone_reply(registry, tool),
        Capability::AccountManage
        | Capability::SessionRowAccount
        | Capability::SessionNewApp
        | Capability::SessionNewAgent => conformance_surfaces::covered_by(tool, c),
        _ => Checked::NotWritten,
    }
}

#[cfg(test)]
#[path = "conformance_tests.rs"]
mod tests;
