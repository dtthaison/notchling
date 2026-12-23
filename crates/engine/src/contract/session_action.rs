use super::{Capability, Registry, Tool};
use crate::control::slash::SlashCommand;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionAction {
    CopyId,
    Close,
    CloseAll,
    Reload,
    Chrome,
    Stop,
    Interrupt,
    Resume,
    Remove,
    OpenFolder,
    Reveal,
    Rename,
    Fork,
    Continue,
    McpAdd,
}

impl SessionAction {
    pub const ALL: [Self; 15] = [
        Self::CopyId,
        Self::Close,
        Self::CloseAll,
        Self::Reload,
        Self::Chrome,
        Self::Stop,
        Self::Interrupt,
        Self::Resume,
        Self::Remove,
        Self::OpenFolder,
        Self::Reveal,
        Self::Rename,
        Self::Fork,
        Self::Continue,
        Self::McpAdd,
    ];

    pub const fn capability(self) -> Capability {
        match self {
            Self::CopyId => Capability::SessionCopyId,
            Self::Close => Capability::SessionClose,
            Self::CloseAll => Capability::SessionCloseAll,
            Self::Reload => Capability::SessionReload,
            Self::Chrome => Capability::SessionChrome,
            Self::Stop => Capability::SessionStop,
            Self::Interrupt => Capability::TurnInterrupt,
            Self::Resume => Capability::SessionResume,
            Self::Remove => Capability::SessionRemove,
            Self::OpenFolder => Capability::SessionOpenFolder,
            Self::Reveal => Capability::SessionReveal,
            Self::Rename => Capability::SessionRename,
            Self::Fork => Capability::SessionFork,
            Self::Continue => Capability::SessionContinue,
            Self::McpAdd => Capability::SessionMcpAdd,
        }
    }

    pub fn slash_command(self, tool: Tool) -> Option<&'static str> {
        Registry::standard().of(tool).slash_command(self)
    }
}

pub trait ToolCommands {
    fn slash_commands(self, home: &std::path::Path, cwd: &str) -> Option<Vec<SlashCommand>>;
}

impl ToolCommands for Tool {
    fn slash_commands(self, home: &std::path::Path, cwd: &str) -> Option<Vec<SlashCommand>> {
        Registry::standard().of(self).slash_commands(home, cwd)
    }
}

#[cfg(test)]
#[path = "session_action_tests.rs"]
mod tests;
