use crate::contract::commands::{
    AppAction, Command, Commands, Ground, NotLoaded, SendBy, SlashRoute, Source,
};
use crate::control::slash;
use std::path::Path;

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
        let own = ground
            .claude_dir
            .map_or_else(|| ground.home.join(".claude"), Path::to_path_buf);
        let plugins = slash::enabled_plugins_in(&own, ground.folder);
        let from_plugin = |name: &str| {
            name.split_once(':')
                .is_some_and(|(first, _)| plugins.iter().any(|(plugin, _)| plugin == first))
        };
        Ok(slash::all_in(&own, ground.home, ground.folder)
            .into_iter()
            .map(|c| {
                let source = if built_in.iter().any(|b| b.name == c.name) {
                    Source::BuiltIn
                } else if from_plugin(&c.name) {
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

    fn route_with_value(&self, name: &str) -> Option<SlashRoute> {
        slash::menu_when_bare(name).then_some(SlashRoute::Message)
    }

    fn lists_every_command(&self) -> bool {
        false
    }

    fn reads_locally(&self) -> bool {
        true
    }
}
