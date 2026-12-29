use super::commands::Commands;
use super::subagents::Subagents;
use super::{Capability, Provider, Removal, Support, Tool};

pub mod caller;
pub mod chrome;
pub mod commands;
pub mod start;
pub mod subagents;
pub mod support;

#[cfg(test)]
mod subagents_tests;

pub struct AntigravityProvider;

impl AntigravityProvider {
    pub const WIRED: &'static [Capability] = &[
        Capability::SessionNewAgent,
        Capability::SessionStop,
        Capability::SessionRemove,
        Capability::SessionResume,
        Capability::TurnTakeBack,
        Capability::TurnInterrupt,
        Capability::SessionCopyId,
        Capability::SessionClose,
        Capability::SessionCloseAll,
        Capability::SessionOpenFolder,
        Capability::SessionReveal,
        Capability::SubagentList,
        Capability::SubagentStatus,
        Capability::SubagentGlance,
        Capability::SubagentOpen,
        Capability::PhoneReply,
        Capability::DelegateCaller,
        Capability::ConversationVisualize,
        Capability::CommandSlash,
    ];
}

impl Provider for AntigravityProvider {
    fn tool(&self) -> Tool {
        Tool::Antigravity
    }

    fn support(&self, c: Capability) -> Support {
        support::support(c)
    }

    fn commands(&self) -> &'static dyn Commands {
        &commands::AntigravityCommands
    }

    fn wired(&self) -> &'static [Capability] {
        AntigravityProvider::WIRED
    }

    fn removal(&self) -> Removal {
        Removal::KeepsConversation
    }

    fn subagents(&self) -> &dyn Subagents {
        &subagents::AntigravitySubagents
    }
}
