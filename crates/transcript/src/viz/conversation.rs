use super::facts::{collect_devices, collect_urls, mermaid_sources, MermaidBlock, TranscriptFacts};
use crate::transcript::model::{Conversation, ItemKind, ToolCall, ToolKind};
use crate::transcript::text::{last_path_component, prefix_chars};
use notchling_protocol::generated as wire;
use serde_json::Value;

const PROMPT_CHARS: usize = 140;
const TARGET_CHARS: usize = 60;
const PATH_KEYS: [&str; 6] = [
    "file_path",
    "notebook_path",
    "path",
    "AbsolutePath",
    "TargetFile",
    "Path",
];
const SOUGHT_KEYS: [&str; 6] = ["pattern", "query", "url", "Query", "Url", "SearchPath"];

pub fn analyze_conversation(conversation: &Conversation, origin: &str) -> TranscriptFacts {
    let mut facts = TranscriptFacts::default();
    for item in &conversation.items {
        if let Some(date) = item.date {
            facts.newest_activity = Some(facts.newest_activity.map_or(date, |own| own.max(date)));
        }
        match &item.kind {
            ItemKind::User { text, .. } => {
                collect_urls(text, &mut facts);
                new_turn(&mut facts.turns, prefix_chars(text.trim(), PROMPT_CHARS));
            }
            ItemKind::Assistant { text } => {
                collect_urls(text, &mut facts);
                for source in mermaid_sources(text) {
                    facts.mermaid.push(MermaidBlock {
                        source,
                        origin: origin.to_string(),
                        time: item.date,
                        message_id: item.id.clone(),
                    });
                }
            }
            ItemKind::Tools(calls) => {
                for (at, call) in calls.iter().enumerate() {
                    add_call(&mut facts, call, item.date.filter(|_| at == 0));
                }
            }
            _ => {}
        }
    }
    facts
}

fn new_turn(turns: &mut Vec<wire::FlowTurn>, prompt: &str) {
    turns.push(wire::FlowTurn {
        index: turns.len() as i64 + 1,
        prompt: prompt.to_string(),
        calls: Vec::new(),
    });
}

fn add_call(facts: &mut TranscriptFacts, call: &ToolCall, date: Option<f64>) {
    *facts.tool_counts.entry(call.name.clone()).or_default() += 1;
    if let Some(output) = &call.output {
        collect_urls(output, facts);
    }
    let edit = matches!(call.kind, ToolKind::Edit | ToolKind::Write);
    let target = match call.kind {
        ToolKind::Read | ToolKind::Edit | ToolKind::Write => {
            let given = argument(&call.input, &PATH_KEYS);
            let files: Vec<&str> = given
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect();
            if edit {
                for file in &files {
                    *facts.file_edits.entry(file.to_string()).or_default() += 1;
                }
            }
            let names: Vec<&str> = files.iter().map(|file| last_path_component(file)).collect();
            short(&names.join(", "))
        }
        ToolKind::Shell => {
            let command = &call.input;
            if command.contains("simctl") || command.contains("adb") || command.contains("emulator")
            {
                collect_devices(command, facts);
            }
            short(&call.title)
        }
        ToolKind::Agent => short(call.title.strip_prefix("Agent: ").unwrap_or(&call.title)),
        ToolKind::Web => short(&call.title),
        ToolKind::Search => short(&argument(&call.input, &SOUGHT_KEYS)),
        _ => String::new(),
    };
    if facts.turns.is_empty() {
        new_turn(&mut facts.turns, "");
    }
    if let Some(turn) = facts.turns.last_mut() {
        turn.calls.push(wire::FlowCall {
            tool: call.name.clone(),
            target,
            subagent: call.kind == ToolKind::Agent,
            edit,
            time: date.map(|seconds| seconds * 1000.0),
        });
    }
}

fn argument(input: &str, keys: &[&str]) -> String {
    match serde_json::from_str::<Value>(input) {
        Ok(Value::Object(map)) => keys
            .iter()
            .find_map(|key| map.get(*key).and_then(Value::as_str))
            .unwrap_or_default()
            .to_string(),
        _ if input.starts_with("{\"") => String::new(),
        _ => input.to_string(),
    }
}

fn short(value: &str) -> String {
    prefix_chars(&value.replace('\n', " "), TARGET_CHARS).to_string()
}
