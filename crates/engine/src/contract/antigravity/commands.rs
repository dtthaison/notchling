use crate::contract::commands::{Command, Commands, Ground, NotLoaded, SendBy, SlashRoute, Source};
use crate::control::slash::SlashCommand;
use serde_json::Value;

pub struct AntigravityCommands;

impl Commands for AntigravityCommands {
    fn state_op(&self) -> Option<&'static str> {
        Some("agy.state")
    }

    fn send_by(&self) -> SendBy {
        SendBy::Op("agy.send")
    }

    fn list(&self, ground: &Ground<'_>) -> Result<Vec<Command>, NotLoaded> {
        let text = |row: &Value, key: &str| row.get(key).and_then(Value::as_str).map(String::from);
        let in_app = |state: &Value| state.get("app").and_then(Value::as_bool) == Some(true);
        if ground.state.is_some_and(in_app) {
            return Err(NotLoaded::InApp);
        }
        let listed: Vec<Command> = ground
            .state
            .and_then(|state| state.get("commands"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|row| {
                Some(Command::of(
                    SlashCommand {
                        name: text(row, "name")?,
                        description: text(row, "description").unwrap_or_default(),
                        argument_hint: text(row, "argumentHint"),
                    },
                    Source::Session,
                ))
            })
            .collect();
        if listed.is_empty() {
            return Err(NotLoaded::NotOpen);
        }
        Ok(listed)
    }

    fn route(&self, _name: &str, _args: &str) -> SlashRoute {
        SlashRoute::Message
    }
}
