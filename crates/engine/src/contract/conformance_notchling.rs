use std::path::{Path, PathBuf};

use super::conformance::Checked;
use super::{conformance_commands, Capability, Tool};
use crate::catalog::{Catalog, LiveModel};
use crate::cost::other::notchling;
use crate::search::{notchling_line, SessionRole, TranscriptLine};
use crate::sessions::AgentGroup;
use crate::tools::notchling_agent::{list, trust};
use crate::transcript::agent::{self, Parser};
use crate::transcript::model::ItemKind;

const PARENT: &str = "5a1b0001-0000-4000-8000-000000000001";
const ASKING: &str = "5a1b0002-0000-4000-8000-000000000002";
const LATER_MS: i64 = 4_000_000_000_000;

fn dead(_: u32) -> bool {
    false
}

fn path_of(root: &Path, id: &str) -> Option<PathBuf> {
    list::find(root, id)
}

fn listed(root: &Path) -> bool {
    let rows = list::sessions(root, None, LATER_MS, 30, &dead);
    let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    ids.len() == 2
        && ids.contains(&format!("notchling:{PARENT}").as_str())
        && ids.contains(&format!("notchling:{ASKING}").as_str())
        && rows.iter().all(|r| !r.cwd.is_empty() && !r.name.is_empty())
}

fn status(root: &Path) -> bool {
    let (Some(done), Some(open)) = (path_of(root, PARENT), path_of(root, ASKING)) else {
        return false;
    };
    let idle = list::session(root, &done, LATER_MS, &dead);
    let stopped = list::session(root, &open, LATER_MS, &dead);
    let tail = agent::tail(&open.to_string_lossy());
    idle.is_some_and(|a| a.group == AgentGroup::Completed && a.label == "Idle")
        && stopped.is_some_and(|a| a.group == AgentGroup::Completed && a.label == "Stopped")
        && agent::state(&tail, true) == agent::State::NeedsYou
}

fn folder_trust(root: &Path) -> bool {
    let Ok(Some(folders)) = trust::read(root) else {
        return false;
    };
    folders == ["/work/demo"]
        && trust::listed(root, Path::new("/work/demo"))
        && !trust::listed(root, Path::new("/work/other"))
        && !trust::listed(root, Path::new("/work"))
}

fn read(root: &Path) -> bool {
    let Some(path) = path_of(root, PARENT) else {
        return false;
    };
    let conversation = agent::read(&path.to_string_lossy());
    let has = |f: &dyn Fn(&ItemKind) -> bool| conversation.items.iter().any(|i| f(&i.kind));
    has(&|k| matches!(k, ItemKind::User { .. }))
        && has(&|k| matches!(k, ItemKind::Assistant { .. }))
        && has(&|k| matches!(k, ItemKind::Tools(_)))
}

fn follow(root: &Path) -> bool {
    let Some(path) = path_of(root, PARENT) else {
        return false;
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return false;
    };
    let lines: Vec<&str> = text.lines().collect();
    let mut parser = Parser::new();
    for line in &lines[..lines.len() / 2] {
        parser.consume(line.as_bytes());
    }
    let half = parser.conversation().items.len();
    for line in &lines[lines.len() / 2..] {
        parser.consume(line.as_bytes());
    }
    let whole = parser.conversation();
    half < whole.items.len() && whole.items == agent::parse(&text).items
}

fn context(root: &Path) -> bool {
    let Some(path) = path_of(root, PARENT) else {
        return false;
    };
    let facts = agent::read(&path.to_string_lossy()).facts;
    facts.context_window > 0
        && facts.context_tokens > 0
        && facts.context_tokens <= facts.context_window
}

fn cost(root: &Path) -> bool {
    let Some(path) = path_of(root, PARENT) else {
        return false;
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return false;
    };
    let mut turns = 0;
    let mut sum = [0.0_f64; 4];
    for line in text.lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if let Some(notchling::Event::Tokens { tokens, .. }) = notchling::parse(&value) {
            turns += 1;
            for (total, part) in sum.iter_mut().zip(notchling::counts(&tokens)) {
                *total += part;
            }
        }
    }
    turns == 3 && sum == [2200.0, 170.0, 2400.0, 0.0]
}

fn search(root: &Path) -> bool {
    let Some(path) = path_of(root, PARENT) else {
        return false;
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return false;
    };
    let lines: Vec<TranscriptLine> = text
        .lines()
        .filter_map(|line| notchling_line(line.as_bytes()))
        .collect();
    let said = |role: SessionRole, word: &str| {
        lines.iter().any(|l| {
            matches!(l, TranscriptLine::Message { role: r, text, .. } if *r == role && text.contains(word))
        })
    };
    said(SessionRole::User, "failing test")
        && said(SessionRole::Assistant, "One test still fails")
        && said(SessionRole::Assistant, "qwen3.5-9b")
        && lines.contains(&TranscriptLine::AiTitle("Fix the parser test".to_string()))
}

fn catalog(root: &Path) -> bool {
    let live = [LiveModel {
        id: "qwen3.5-9b".to_string(),
        name: None,
        context_window: Some(32_768),
        efforts: Vec::new(),
        default_effort: None,
    }];
    let models =
        Catalog::load(&root.join("no-catalog-override.json")).models(Tool::Notchling, &live);
    models.len() == 1 && models[0].id == "qwen3.5-9b" && models[0].context_window == Some(32_768)
}

pub fn check(tool: Tool, c: Capability, root: &Path) -> Checked {
    if tool != Tool::Notchling {
        return Checked::NotWritten;
    }
    let passed = match c {
        Capability::SessionList => listed(root),
        Capability::SessionStatus => status(root),
        Capability::FolderTrust => folder_trust(root),
        Capability::ConversationRead => read(root),
        Capability::ConversationFollow => follow(root),
        Capability::ConversationContext => context(root),
        Capability::UsageCost => cost(root),
        Capability::CatalogModels => catalog(root),
        Capability::SearchText => search(root),
        Capability::CommandSlash => return conformance_commands::check(tool, root),
        _ => return Checked::NotWritten,
    };
    assert!(passed, "notchling {} failed its conformance check", c.id());
    Checked::Passed
}

#[cfg(test)]
#[path = "conformance_notchling_tests.rs"]
mod tests;
