pub use crate::control::slash::split;
use crate::control::slash::{unknown_word, SlashCommand};
use crate::words::chat as words;
use serde_json::{json, Value};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    BuiltIn,
    Custom,
    Plugin,
    Session,
}

impl Source {
    pub fn word(self) -> &'static str {
        match self {
            Source::BuiltIn => "built_in",
            Source::Custom => "custom",
            Source::Plugin => "plugin",
            Source::Session => "session",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppAction {
    ModelPicker,
    NewSession,
    DeleteSession,
    Chrome,
    Nothing,
}

impl AppAction {
    pub fn word(self) -> &'static str {
        match self {
            AppAction::ModelPicker => "model_picker",
            AppAction::NewSession => "new_session",
            AppAction::DeleteSession => "delete_session",
            AppAction::Chrome => "chrome",
            AppAction::Nothing => "nothing",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlashRoute {
    Message,
    Terminal,
    Option(&'static str),
    App(AppAction),
    Compact,
}

impl SlashRoute {
    pub fn kind(self) -> &'static str {
        match self {
            SlashRoute::Message => "message",
            SlashRoute::Terminal => "terminal",
            SlashRoute::Option(_) => "option",
            SlashRoute::App(_) => "app",
            SlashRoute::Compact => "compact",
        }
    }

    pub fn refusal(self, name: &str, tool: &str) -> Option<(String, &'static str)> {
        let command = ["/", name].concat();
        let said = match self {
            SlashRoute::Terminal => (words::slash_terminal(&command, tool), "needs_terminal"),
            SlashRoute::App(AppAction::ModelPicker) => {
                (words::slash_model_picker(&command), "app_action")
            }
            SlashRoute::App(AppAction::NewSession) => {
                (words::slash_new_session(&command), "app_action")
            }
            SlashRoute::App(AppAction::DeleteSession) => {
                (words::slash_delete(&command), "app_action")
            }
            SlashRoute::App(AppAction::Nothing) => (words::slash_nothing(&command), "app_action"),
            SlashRoute::Option(_) | SlashRoute::Compact => {
                (words::slash_use_command(&command), "use_command")
            }
            SlashRoute::App(AppAction::Chrome) | SlashRoute::Message => return None,
        };
        Some(said)
    }

    pub fn write_to(self, row: &mut Value) {
        row["route"] = json!(self.kind());
        match self {
            SlashRoute::Option(option) => row["option"] = json!(option),
            SlashRoute::App(action) => row["action"] = json!(action.word()),
            SlashRoute::Message | SlashRoute::Terminal | SlashRoute::Compact => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    pub description: String,
    pub argument_hint: Option<String>,
    pub source: Source,
    pub available: bool,
}

impl Command {
    pub fn of(command: SlashCommand, source: Source) -> Command {
        let description = command
            .description
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        Command {
            name: command.name,
            description,
            argument_hint: command.argument_hint,
            source,
            available: true,
        }
    }

    pub fn slash(&self) -> SlashCommand {
        SlashCommand {
            name: self.name.clone(),
            description: self.description.clone(),
            argument_hint: self.argument_hint.clone(),
        }
    }

    pub fn to_json(&self, route: SlashRoute) -> Value {
        let mut row = json!({
            "name": self.name,
            "description": self.description,
            "argumentHint": self.argument_hint,
            "source": self.source.word(),
            "available": self.available,
        });
        route.write_to(&mut row);
        row
    }
}

pub fn unknown_among(text: &str, commands: &[Command]) -> Option<String> {
    let listed: Vec<SlashCommand> = commands.iter().map(Command::slash).collect();
    unknown_word(text, &listed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotLoaded {
    NotOpen,
    InApp,
}

#[derive(Clone, Copy, Debug)]
pub struct Ground<'a> {
    pub home: &'a Path,
    pub codex_home: Option<&'a Path>,
    pub claude_dir: Option<&'a Path>,
    pub folder: &'a str,
    pub state: Option<&'a Value>,
}

impl<'a> Ground<'a> {
    pub fn at(home: &'a Path, folder: &'a str) -> Ground<'a> {
        Ground {
            home,
            codex_home: None,
            claude_dir: None,
            folder,
            state: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendBy {
    Terminal,
    Op(&'static str),
    Never,
}

pub trait Commands: Send + Sync {
    fn state_op(&self) -> Option<&'static str>;
    fn send_by(&self) -> SendBy;
    fn list(&self, ground: &Ground<'_>) -> Result<Vec<Command>, NotLoaded>;
    fn route(&self, name: &str, args: &str) -> SlashRoute;
    fn route_with_value(&self, _name: &str) -> Option<SlashRoute> {
        None
    }
    fn lists_every_command(&self) -> bool {
        true
    }
    fn reads_locally(&self) -> bool {
        false
    }
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
