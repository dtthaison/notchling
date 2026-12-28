use super::commands::{Command, Ground, NotLoaded, SendBy, SlashRoute};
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
    fn commands(self, ground: &Ground<'_>) -> Result<Vec<Command>, NotLoaded>;
    fn slash_route(self, name: &str, args: &str) -> SlashRoute;
    fn slash_route_with_value(self, name: &str) -> Option<SlashRoute>;
    fn lists_every_command(self) -> bool;
    fn reads_commands_locally(self) -> bool;
    fn command_state_op(self) -> Option<&'static str>;
    fn command_send_by(self) -> SendBy;
}

impl ToolCommands for Tool {
    fn slash_commands(self, home: &std::path::Path, cwd: &str) -> Option<Vec<SlashCommand>> {
        let listed = self.commands(&Ground::at(home, cwd)).ok()?;
        Some(listed.iter().map(Command::slash).collect())
    }

    fn commands(self, ground: &Ground<'_>) -> Result<Vec<Command>, NotLoaded> {
        Registry::standard().of(self).commands().list(ground)
    }

    fn slash_route(self, name: &str, args: &str) -> SlashRoute {
        Registry::standard().of(self).commands().route(name, args)
    }

    fn slash_route_with_value(self, name: &str) -> Option<SlashRoute> {
        Registry::standard()
            .of(self)
            .commands()
            .route_with_value(name)
    }

    fn lists_every_command(self) -> bool {
        Registry::standard()
            .of(self)
            .commands()
            .lists_every_command()
    }

    fn reads_commands_locally(self) -> bool {
        Registry::standard().of(self).commands().reads_locally()
    }

    fn command_state_op(self) -> Option<&'static str> {
        Registry::standard().of(self).commands().state_op()
    }

    fn command_send_by(self) -> SendBy {
        Registry::standard().of(self).commands().send_by()
    }
}

#[cfg(test)]
#[path = "session_action_tests.rs"]
mod tests;
