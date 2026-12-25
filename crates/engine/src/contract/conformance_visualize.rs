use std::path::Path;

use super::conformance::Checked;
use super::Tool;
use crate::tools::notchling_agent::list;
use crate::transcript::acp::Transcript;
use crate::transcript::model::Conversation;
use crate::transcript::{agent, codex};
use crate::viz::conversation::analyze_conversation;

const CODEX_ROLLOUT: &str =
    "sessions/2026/11/13/rollout-2026-11-13T09-00-00-01a1d5da-0000-7000-8000-00000000000a.jsonl";
const NOTCHLING_PARENT: &str = "5a1b0001-0000-4000-8000-000000000001";

fn antigravity(root: &Path) -> Option<Conversation> {
    let updates = std::fs::read_to_string(root.join("updates.jsonl")).ok()?;
    let mut transcript = Transcript::default();
    for line in updates.lines() {
        transcript.apply(&serde_json::from_str(line).ok()?, None);
    }
    Some(transcript.conversation())
}

fn read(tool: Tool, root: &Path) -> Option<Conversation> {
    match tool {
        Tool::Claude => None,
        Tool::Codex => Some(codex::read(&root.join(CODEX_ROLLOUT).to_string_lossy())),
        Tool::Antigravity => antigravity(root),
        Tool::Notchling => {
            let path = list::find(root, NOTCHLING_PARENT)?;
            Some(agent::read(&path.to_string_lossy()))
        }
    }
}

pub fn check(tool: Tool, root: &Path) -> Checked {
    let Some(conversation) = read(tool, root) else {
        return Checked::NotWritten;
    };
    let facts = analyze_conversation(&conversation, "main");
    let prompted = facts
        .turns
        .iter()
        .any(|turn| !turn.prompt.is_empty() && !turn.calls.is_empty());
    assert!(
        prompted && !facts.tool_counts.is_empty(),
        "{} conversation.visualize failed its conformance check",
        tool.name()
    );
    Checked::Passed
}
