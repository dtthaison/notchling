use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{json, Value};

use super::commands::{
    split, unknown_among, AppAction, Command, Ground, NotLoaded, SendBy, SlashRoute, Source,
};
use super::conformance::Checked;
use super::{Tool, ToolCommands};
use crate::tools::agy::AgyCommand;

const AGY_RECORDING: &str = include_str!("../../tests/fixtures/notchling/acp-agy.jsonl");

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(tag: &str) -> Scratch {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "nl-conformance-commands-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    Scratch(dir)
}

fn recorded_agy_commands() -> Option<Vec<AgyCommand>> {
    let update = AGY_RECORDING
        .lines()
        .filter_map(|line| line.strip_prefix("< "))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .map(|line| line["params"]["update"].clone())
        .find(|update| update["sessionUpdate"] == "available_commands_update")?;
    let commands = AgyCommand::parse(update.get("availableCommands"));
    (!commands.is_empty()).then_some(commands)
}

fn named<'a>(commands: &'a [Command], name: &str) -> Option<&'a Command> {
    commands.iter().find(|c| c.name == name)
}

fn check_list_shape(tool: Tool, commands: &[Command], failures: &mut Vec<String>) {
    if commands.is_empty() {
        failures.push(format!("{} returned an empty command list", tool.name()));
        return;
    }
    for command in commands {
        if command.name.is_empty() || command.name.starts_with('/') {
            failures.push(format!(
                "{} bad command name: {:?}",
                tool.name(),
                command.name
            ));
        }
        if command.description.contains('\n') {
            failures.push(format!(
                "{} multiline description for /{}",
                tool.name(),
                command.name
            ));
        }
        let route = tool.slash_route(&command.name, "");
        let row = command.to_json(route);
        let (want_route, want_option, want_action) = match route {
            SlashRoute::Message => ("message", None, None),
            SlashRoute::Terminal => ("terminal", None, None),
            SlashRoute::Option(option) => ("option", Some(option), None),
            SlashRoute::App(action) => ("app", None, Some(action.word())),
            SlashRoute::Compact => ("compact", None, None),
        };
        if row["name"].as_str() != Some(command.name.as_str())
            || row["route"].as_str() != Some(want_route)
            || row.get("option").and_then(Value::as_str) != want_option
            || row.get("action").and_then(Value::as_str) != want_action
        {
            failures.push(format!(
                "{} bad json shape for /{}",
                tool.name(),
                command.name
            ));
        }
    }
    if unknown_among("/no-such-conformance-cmd", commands).as_deref()
        != Some("no-such-conformance-cmd")
    {
        failures.push(format!("{} failed to flag unknown command", tool.name()));
    }
    if let Some(first) = commands.first() {
        let line = format!("/{}", first.name);
        if unknown_among(&line, commands).is_some() {
            failures.push(format!(
                "{} flagged its own listed command {line} as unknown",
                tool.name()
            ));
        }
    }
}

fn check_routes(tool: Tool, expected: &[(&str, SlashRoute)], failures: &mut Vec<String>) {
    for (line, want) in expected {
        let (name, args) = split(line);
        let got = tool.slash_route(name, args);
        if got != *want {
            failures.push(format!(
                "{} route for {line}: expected {want:?}, got {got:?}",
                tool.name()
            ));
            continue;
        }
        let row = Command {
            name: name.to_string(),
            description: String::new(),
            argument_hint: None,
            source: Source::BuiltIn,
            available: true,
        }
        .to_json(got);
        let (want_route, want_option, want_action) = match *want {
            SlashRoute::Message => ("message", None, None),
            SlashRoute::Terminal => ("terminal", None, None),
            SlashRoute::Option(option) => ("option", Some(option), None),
            SlashRoute::App(action) => ("app", None, Some(action.word())),
            SlashRoute::Compact => ("compact", None, None),
        };
        if row["route"].as_str() != Some(want_route)
            || row.get("option").and_then(Value::as_str) != want_option
            || row.get("action").and_then(Value::as_str) != want_action
        {
            failures.push(format!(
                "{} json route for {line}: expected {want:?}, got {row}",
                tool.name()
            ));
        }
    }
}

fn check_claude(failures: &mut Vec<String>) {
    let tool = Tool::Claude;
    if tool.command_send_by() != SendBy::Terminal {
        failures.push("claude send_by must be Terminal".to_string());
    }
    if tool.command_state_op().is_some() {
        failures.push("claude state_op must be None".to_string());
    }
    if !tool.reads_commands_locally() {
        failures.push("claude must read commands locally".to_string());
    }
    let dir = scratch("claude");
    let home = dir.0.join("home");
    let claude_dir = home.join(".claude");
    let project = dir.0.join("proj");
    let commands_dir = project.join(".claude/commands");
    if std::fs::create_dir_all(&claude_dir).is_err()
        || std::fs::create_dir_all(&commands_dir).is_err()
        || std::fs::write(
            commands_dir.join("conformance-check.md"),
            "Run the conformance check",
        )
        .is_err()
    {
        failures.push("claude could not prepare scratch command fixture".to_string());
        return;
    }
    let folder = project.to_string_lossy();
    let ground = Ground {
        claude_dir: Some(&claude_dir),
        ..Ground::at(&home, &folder)
    };
    let Ok(commands) = tool.commands(&ground) else {
        failures.push("claude failed to list commands".to_string());
        return;
    };
    check_list_shape(tool, &commands, failures);
    if named(&commands, "compact").map(|c| c.source) != Some(Source::BuiltIn) {
        failures.push("claude missing built-in compact".to_string());
    }
    let custom = named(&commands, "conformance-check");
    if custom.map(|c| c.source) != Some(Source::Custom) {
        failures.push("claude missing custom conformance-check".to_string());
    }
    if tool.slash_route_with_value("model") != Some(SlashRoute::Message) {
        failures.push("claude model with value must route to Message".to_string());
    }
    check_routes(
        tool,
        &[
            ("/compact", SlashRoute::Message),
            ("/conformance-check", SlashRoute::Message),
            ("/model", SlashRoute::Terminal),
            ("/model opus", SlashRoute::Message),
            ("/plugin", SlashRoute::Terminal),
            ("/chrome", SlashRoute::App(AppAction::Chrome)),
            ("/chrome off", SlashRoute::App(AppAction::Chrome)),
        ],
        failures,
    );
}

fn check_codex(failures: &mut Vec<String>) {
    let tool = Tool::Codex;
    if tool.command_send_by() != SendBy::Never {
        failures.push("codex send_by must be Never".to_string());
    }
    if tool.command_state_op().is_some() {
        failures.push("codex state_op must be None".to_string());
    }
    let dir = scratch("codex");
    let home = dir.0.join("home");
    let codex_home = dir.0.join("codex-home");
    let prompts = codex_home.join("prompts");
    let other_home = dir.0.join("other-codex");
    if std::fs::create_dir_all(&prompts).is_err()
        || std::fs::create_dir_all(&other_home).is_err()
        || std::fs::write(
            prompts.join("conformance-prompt.md"),
            "---\ndescription: Check prompt\nargument-hint: \"<target>\"\n---\nbody",
        )
        .is_err()
    {
        failures.push("codex could not prepare scratch prompt fixture".to_string());
        return;
    }
    let ground = Ground {
        codex_home: Some(&codex_home),
        ..Ground::at(&home, "")
    };
    let Ok(commands) = tool.commands(&ground) else {
        failures.push("codex failed to list commands".to_string());
        return;
    };
    check_list_shape(tool, &commands, failures);
    for builtin in ["model", "review", "new", "clear", "delete", "quit", "exit"] {
        if named(&commands, builtin).map(|c| c.source) != Some(Source::BuiltIn) {
            failures.push(format!("codex missing built-in {builtin}"));
        }
    }
    match named(&commands, "prompts:conformance-prompt") {
        Some(prompt)
            if prompt.source == Source::Custom
                && prompt.description == "Check prompt"
                && prompt.argument_hint.as_deref() == Some("<target>") => {}
        _ => failures.push("codex missing custom prompts:conformance-prompt".to_string()),
    }
    for command in &commands {
        if tool.slash_route(&command.name, "") == SlashRoute::Message {
            failures.push(format!(
                "codex /{} must never route to Message",
                command.name
            ));
        }
    }
    check_routes(
        tool,
        &[
            ("/review", SlashRoute::Terminal),
            ("/compact", SlashRoute::Terminal),
            ("/prompts:conformance-prompt main", SlashRoute::Terminal),
            ("/model", SlashRoute::App(AppAction::ModelPicker)),
            ("/new", SlashRoute::App(AppAction::NewSession)),
            ("/clear", SlashRoute::App(AppAction::NewSession)),
            ("/delete", SlashRoute::App(AppAction::DeleteSession)),
            ("/quit", SlashRoute::App(AppAction::Nothing)),
            ("/exit", SlashRoute::App(AppAction::Nothing)),
        ],
        failures,
    );
    let moved = Ground {
        codex_home: Some(&other_home),
        ..Ground::at(&home, "")
    };
    if tool
        .commands(&moved)
        .ok()
        .is_some_and(|list| named(&list, "prompts:conformance-prompt").is_some())
    {
        failures.push("codex ignored codex_home override".to_string());
    }
}

fn check_antigravity(failures: &mut Vec<String>) {
    let tool = Tool::Antigravity;
    if tool.command_send_by() != SendBy::Op("agy.send") {
        failures.push("antigravity send_by must be Op(agy.send)".to_string());
    }
    if tool.command_state_op() != Some("agy.state") {
        failures.push("antigravity state_op must be agy.state".to_string());
    }
    let Some(recorded) = recorded_agy_commands() else {
        failures.push("antigravity recording has no available_commands_update".to_string());
        return;
    };
    let home = Path::new("/unused");
    if tool.commands(&Ground::at(home, "")) != Err(NotLoaded::NotOpen) {
        failures.push("antigravity without state must return NotOpen".to_string());
    }
    let closed = json!({"open": false, "commands": []});
    if tool.commands(&Ground {
        state: Some(&closed),
        ..Ground::at(home, "")
    }) != Err(NotLoaded::NotOpen)
    {
        failures.push("antigravity closed with empty commands must return NotOpen".to_string());
    }
    let in_app = json!({"app": true});
    if tool.commands(&Ground {
        state: Some(&in_app),
        ..Ground::at(home, "")
    }) != Err(NotLoaded::InApp)
    {
        failures.push("antigravity in app must return InApp".to_string());
    }
    let state = json!({"commands": recorded.iter().map(AgyCommand::to_json).collect::<Vec<_>>()});
    let Ok(commands) = tool.commands(&Ground {
        state: Some(&state),
        ..Ground::at(home, "")
    }) else {
        failures.push("antigravity failed to list recorded commands".to_string());
        return;
    };
    check_list_shape(tool, &commands, failures);
    let want_names: Vec<&str> = recorded.iter().map(|c| c.name.as_str()).collect();
    let got_names: Vec<&str> = commands.iter().map(|c| c.name.as_str()).collect();
    if got_names != want_names {
        failures.push(format!(
            "antigravity command names mismatch: expected {want_names:?}, got {got_names:?}"
        ));
    }
    if !commands.iter().all(|c| c.source == Source::Session) {
        failures.push("antigravity commands must have Source::Session".to_string());
    }
    let routes: Vec<(&str, SlashRoute)> = recorded
        .iter()
        .map(|c| (c.name.as_str(), SlashRoute::Message))
        .collect();
    for (name, want) in routes {
        if tool.slash_route(name, "") != want {
            failures.push(format!("antigravity /{name} must route to Message"));
        }
    }
}

fn check_notchling(failures: &mut Vec<String>) {
    let tool = Tool::Notchling;
    if tool.command_send_by() != SendBy::Never {
        failures.push("notchling send_by must be Never".to_string());
    }
    if tool.command_state_op() != Some("agent.state") {
        failures.push("notchling state_op must be agent.state".to_string());
    }
    let home = Path::new("/unused");
    let Ok(quiet) = tool.commands(&Ground::at(home, "")) else {
        failures.push("notchling failed to list commands".to_string());
        return;
    };
    check_list_shape(tool, &quiet, failures);
    let names: Vec<&str> = quiet.iter().map(|c| c.name.as_str()).collect();
    if names != ["compact", "model", "mode", "effort", "todos"] {
        failures.push(format!("notchling unexpected commands: {names:?}"));
    }
    if !quiet.iter().all(|c| c.source == Source::BuiltIn) {
        failures.push("notchling commands must be Source::BuiltIn".to_string());
    }
    if named(&quiet, "compact").is_some_and(|c| c.available) {
        failures.push("notchling compact must be unavailable without state".to_string());
    }
    for (state, expected) in [
        (json!({"compact": true}), true),
        (json!({"open": false}), true),
        (json!({"open": true, "loading": true}), true),
        (json!({"open": true}), false),
    ] {
        let listed = tool.commands(&Ground {
            state: Some(&state),
            ..Ground::at(home, "")
        });
        if listed
            .ok()
            .and_then(|list| named(&list, "compact").map(|c| c.available))
            != Some(expected)
        {
            failures.push(format!("notchling compact availability wrong for {state}"));
        }
    }
    check_routes(
        tool,
        &[
            ("/compact keep", SlashRoute::Compact),
            ("/model m1", SlashRoute::Option("model")),
            ("/mode plan", SlashRoute::Option("mode")),
            ("/effort high", SlashRoute::Option("effort")),
            ("/todos", SlashRoute::Terminal),
        ],
        failures,
    );
}

pub fn failure_reasons(tool: Tool) -> Vec<String> {
    let mut failures = Vec::new();
    match tool {
        Tool::Claude => check_claude(&mut failures),
        Tool::Codex => check_codex(&mut failures),
        Tool::Antigravity => check_antigravity(&mut failures),
        Tool::Notchling => check_notchling(&mut failures),
    }
    failures
}

pub fn check(tool: Tool, _root: &Path) -> Checked {
    let failures = failure_reasons(tool);
    assert!(
        failures.is_empty(),
        "{} command.slash failed its conformance check: {}",
        tool.name(),
        failures.join("; ")
    );
    Checked::Passed
}

#[cfg(test)]
#[path = "conformance_commands_tests.rs"]
mod tests;
