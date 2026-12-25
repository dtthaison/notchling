use super::history::{folder_named, top_folders, Opened, PastLine, Reading};
use crate::search::{claude_line, usable_title};
use crate::tool::Tool;
use std::path::Path;

pub(crate) static READING: Reading = Reading {
    tool: Tool::Claude,
    folders: top_folders,
    session,
    open,
    unnamed,
};

fn session(name: &str) -> Option<&str> {
    name.strip_suffix(".jsonl")
        .filter(|stem| !stem.starts_with("agent-"))
}

fn open(_: &Path) -> Option<Opened> {
    Some(Opened { folder: None, line })
}

fn summary_of(line: &[u8]) -> Option<String> {
    let marker = br#""type":"summary""#;
    if !line.windows(marker.len()).any(|w| w == marker) {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(line).ok()?;
    let text = value.get("summary")?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn line(data: &[u8]) -> Option<PastLine> {
    match summary_of(data).filter(|t| usable_title(t)) {
        Some(text) => Some(PastLine::Summary(text)),
        None => claude_line(data).map(PastLine::Read),
    }
}

fn unnamed(_: &str, folder: &str) -> Option<String> {
    folder_named(folder)
}
