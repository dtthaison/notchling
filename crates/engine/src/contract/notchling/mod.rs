use super::commands::Commands;
use super::{Capability, Provider, Removal, Support, Tool};
use crate::sessions::history::Item;
use crate::sessions::Agent;
use crate::tools::notchling_agent::list;

pub mod caller;
pub mod chrome;
pub mod commands;
pub mod start;
pub mod support;

pub struct NotchlingProvider;

impl NotchlingProvider {
    pub const WIRED: &'static [Capability] = &[
        Capability::SessionNewAgent,
        Capability::SessionNewApp,
        Capability::SessionResume,
        Capability::SessionCopyId,
        Capability::SessionClose,
        Capability::SessionCloseAll,
        Capability::SessionOpenFolder,
        Capability::SessionReveal,
        Capability::SessionList,
        Capability::SessionStatus,
        Capability::SessionNew,
        Capability::SessionStop,
        Capability::SessionRemove,
        Capability::TurnSend,
        Capability::TurnHold,
        Capability::TurnTakeBack,
        Capability::TurnInterrupt,
        Capability::SignalTurnFinished,
        Capability::SignalNeedsYou,
        Capability::PromptPermission,
        Capability::PromptQuestion,
        Capability::FolderTrust,
        Capability::TurnOptions,
        Capability::ConversationRead,
        Capability::ConversationFollow,
        Capability::ConversationContext,
        Capability::UsageCost,
        Capability::CatalogModels,
        Capability::SearchText,
        Capability::DelegateTarget,
        Capability::DelegateCaller,
        Capability::PhoneReply,
        Capability::ConversationVisualize,
        Capability::CommandSlash,
    ];
}

impl Provider for NotchlingProvider {
    fn tool(&self) -> Tool {
        Tool::Notchling
    }

    fn support(&self, c: Capability) -> Support {
        support::support(c)
    }

    fn commands(&self) -> &'static dyn Commands {
        &commands::AgentCommands
    }

    fn wired(&self) -> &'static [Capability] {
        NotchlingProvider::WIRED
    }

    fn removal(&self) -> Removal {
        Removal::ToTrash
    }

    fn finished_row(&self, item: Item) -> Agent {
        let id = item.id.strip_prefix(Tool::Notchling.row_prefix());
        list::finished(
            id.unwrap_or(&item.id),
            &item.title,
            &item.folder,
            item.path,
            item.modified_ms,
        )
    }
}
