use super::subagents::Subagents;
use super::{Capability, Provider, Removal, SessionAction, Support, Tool};
use crate::control::slash::{self, SlashCommand};
use std::path::Path;

pub mod chrome;
pub mod job_command;
pub mod start;
pub mod subagents;
pub mod support;

pub struct ClaudeProvider;

impl ClaudeProvider {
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
        Capability::SessionReload,
        Capability::SessionChrome,
        Capability::SessionRename,
        Capability::SessionFork,
        Capability::SessionContinue,
        Capability::SessionMcpAdd,
        Capability::SubagentList,
        Capability::SubagentStatus,
        Capability::SubagentGlance,
        Capability::SubagentOpen,
        Capability::PhoneReply,
        Capability::ClusterLogin,
        Capability::DelegateCaller,
    ];
}

impl Provider for ClaudeProvider {
    fn tool(&self) -> Tool {
        Tool::Claude
    }

    fn support(&self, c: Capability) -> Support {
        support::support(c)
    }

    fn wired(&self) -> &'static [Capability] {
        ClaudeProvider::WIRED
    }

    fn removal(&self) -> Removal {
        Removal::KeepsConversation
    }

    fn subagents(&self) -> &dyn Subagents {
        &subagents::ClaudeSubagents
    }

    fn slash_command(&self, action: SessionAction) -> Option<&'static str> {
        (action == SessionAction::Rename).then_some("/rename")
    }

    fn slash_commands(&self, home: &Path, cwd: &str) -> Option<Vec<SlashCommand>> {
        Some(slash::all(home, cwd))
    }
}
