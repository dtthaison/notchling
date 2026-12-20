use std::sync::Arc;

use super::subagents::Subagents;
use super::{Capability, Provider, Support, Tool};
use crate::tools::codex::children::ChildSource;

pub mod chrome;
pub mod subagents;
pub mod support;

#[cfg(test)]
mod subagents_tests;

pub struct CodexProvider {
    subagents: subagents::CodexSubagents,
}

impl CodexProvider {
    pub fn new(source: Arc<dyn ChildSource>) -> CodexProvider {
        CodexProvider {
            subagents: subagents::CodexSubagents::new(source),
        }
    }

    pub const WIRED: &'static [Capability] = &[
        Capability::SessionStop,
        Capability::SessionRemove,
        Capability::SessionResume,
        Capability::TurnInterrupt,
        Capability::SessionCopyId,
        Capability::SessionClose,
        Capability::SessionCloseAll,
        Capability::SessionOpenFolder,
        Capability::SessionReveal,
        Capability::SessionChrome,
        Capability::SessionRename,
        Capability::SessionFork,
        Capability::SessionContinue,
        Capability::SubagentList,
        Capability::SubagentStatus,
        Capability::SubagentGlance,
        Capability::SubagentOpen,
        Capability::PhoneReply,
        Capability::DelegateCaller,
    ];
}

impl Provider for CodexProvider {
    fn tool(&self) -> Tool {
        Tool::Codex
    }

    fn support(&self, c: Capability) -> Support {
        support::support(c)
    }

    fn wired(&self) -> &'static [Capability] {
        CodexProvider::WIRED
    }

    fn subagents(&self) -> &dyn Subagents {
        &self.subagents
    }
}
