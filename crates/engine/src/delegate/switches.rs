use super::deps::Deps;
use super::options::Tool;
use crate::settings::keys::{DELEGATE_AGENT, DELEGATE_AGY, DELEGATE_CLAUDE, DELEGATE_CODEX};
use crate::settings::Settings;
use std::path::Path;

pub const TOOLS: [Tool; 3] = [Tool::Codex, Tool::Agy, Tool::Claude];

pub fn key_of(tool: Tool) -> &'static str {
    match tool {
        Tool::Codex => DELEGATE_CODEX,
        Tool::Agy => DELEGATE_AGY,
        Tool::Claude => DELEGATE_CLAUDE,
    }
}

pub fn name_of(tool: Tool) -> &'static str {
    match tool {
        Tool::Codex => crate::words::delegate::tool_codex(),
        Tool::Agy => crate::words::delegate::tool_agy(),
        Tool::Claude => crate::words::delegate::tool_claude(),
    }
}

pub fn is_off(file: Option<&Path>, tool: Tool) -> bool {
    key_is_off(file, key_of(tool))
}

fn key_is_off(file: Option<&Path>, key: &str) -> bool {
    file.and_then(|file| Settings::open(file).ok())
        .and_then(|store| store.get_bool(key))
        == Some(false)
}

pub fn agent_is_off(file: Option<&Path>) -> bool {
    key_is_off(file, DELEGATE_AGENT)
}

pub fn agent_refusal() -> String {
    crate::words::delegate::tool_off(crate::words::delegate::agent_title())
}

pub fn off_tools(deps: &Deps) -> Vec<Tool> {
    let file = deps.settings_file();
    TOOLS
        .into_iter()
        .filter(|tool| is_off(file.as_deref(), *tool))
        .collect()
}

pub fn all_off(deps: &Deps) -> bool {
    off_tools(deps).len() == TOOLS.len()
}

pub fn refusal(tool: Tool) -> String {
    crate::words::delegate::tool_off(name_of(tool))
}

pub fn note(tool: Tool) -> String {
    crate::words::delegate::tool_off_note(name_of(tool))
}

pub fn turn_on_command(tool: Tool) -> String {
    format!("notchling settings set {} true", key_of(tool))
}

pub fn turn_on_hint(tool: Tool) -> String {
    crate::words::delegate::tool_off_ask(name_of(tool), &turn_on_command(tool))
}

#[cfg(test)]
#[path = "switches_tests.rs"]
mod tests;
