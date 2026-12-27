use crate::contract::commands::{Command, Commands, Ground, NotLoaded, SendBy, SlashRoute, Source};
use crate::words::chat as words;
use serde_json::Value;

pub const COMPACT: &str = "compact";

pub struct AgentCommands;

fn built_in(name: &str, description: &str, hint: Option<&str>) -> Command {
    Command {
        name: name.to_string(),
        description: description.to_string(),
        argument_hint: hint.map(String::from),
        source: Source::BuiltIn,
        available: true,
    }
}

impl Commands for AgentCommands {
    fn state_op(&self) -> Option<&'static str> {
        Some("agent.state")
    }

    fn send_by(&self) -> SendBy {
        SendBy::Never
    }

    fn list(&self, ground: &Ground<'_>) -> Result<Vec<Command>, NotLoaded> {
        let said = |key: &str| {
            ground
                .state
                .and_then(|state| state.get(key))
                .and_then(Value::as_bool)
        };
        let mut compact = built_in(COMPACT, words::slash_agent_compact(), Some("[focus]"));
        compact.available = said(COMPACT) == Some(true)
            || said("open") == Some(false)
            || said("loading") == Some(true);
        Ok(vec![
            compact,
            built_in("model", words::slash_agent_model(), Some("[name]")),
            built_in("mode", words::slash_agent_mode(), Some("[name]")),
            built_in("effort", words::slash_agent_effort(), Some("[level]")),
            built_in("todos", words::slash_agent_todos(), None),
        ])
    }

    fn route(&self, name: &str, _args: &str) -> SlashRoute {
        match name.to_lowercase().as_str() {
            COMPACT => SlashRoute::Compact,
            "model" => SlashRoute::Option("model"),
            "mode" => SlashRoute::Option("mode"),
            "effort" => SlashRoute::Option("effort"),
            "todos" => SlashRoute::Terminal,
            _ => SlashRoute::Message,
        }
    }
}
