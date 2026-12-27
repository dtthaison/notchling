use crate::contract::commands::{
    AppAction, Command, Commands, Ground, NotLoaded, SendBy, SlashRoute, Source,
};
use crate::control::slash;

pub struct ClaudeCommands;

impl Commands for ClaudeCommands {
    fn state_op(&self) -> Option<&'static str> {
        None
    }

    fn send_by(&self) -> SendBy {
        SendBy::Terminal
    }

    fn list(&self, ground: &Ground<'_>) -> Result<Vec<Command>, NotLoaded> {
        let built_in = slash::built_ins();
        Ok(slash::all(ground.home, ground.folder)
            .into_iter()
            .map(|c| {
                let source = if built_in.iter().any(|b| b.name == c.name) {
                    Source::BuiltIn
                } else if c.name.contains(':') {
                    Source::Plugin
                } else {
                    Source::Custom
                };
                Command::of(c, source)
            })
            .collect())
    }

    fn route(&self, name: &str, args: &str) -> SlashRoute {
        let line = format!("/{name} {args}");
        let line = line.trim();
        if crate::chrome::command::parse(line).is_some() {
            SlashRoute::App(AppAction::Chrome)
        } else if slash::opens_menu(line) {
            SlashRoute::Terminal
        } else {
            SlashRoute::Message
        }
    }
}
