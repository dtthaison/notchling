use std::sync::Arc;

use super::commands::Commands;
use super::subagents::Subagents;
use super::{Capability, Provider, Removal, Support, Tool};
use crate::sessions::history::Item;
use crate::sessions::Agent;
use crate::tools::codex::children::ChildSource;
use crate::tools::codex::list;

pub mod caller;
pub mod chrome;
pub mod commands;
pub mod start;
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
        Capability::ConversationVisualize,
        Capability::CommandSlash,
    ];
}

impl Provider for CodexProvider {
    fn tool(&self) -> Tool {
        Tool::Codex
    }

    fn support(&self, c: Capability) -> Support {
        support::support(c)
    }

    fn commands(&self) -> &'static dyn Commands {
        &commands::CodexSlash
    }

    fn wired(&self) -> &'static [Capability] {
        CodexProvider::WIRED
    }

    fn removal(&self) -> Removal {
        Removal::ForGood
    }

    fn subagents(&self) -> &dyn Subagents {
        &self.subagents
    }

    fn finished_row(&self, item: Item) -> Agent {
        let id = item.id.strip_prefix(Tool::Codex.row_prefix());
        list::finished(
            id.unwrap_or(&item.id),
            &item.title,
            &item.folder,
            item.path,
            item.modified_ms,
        )
    }
}
