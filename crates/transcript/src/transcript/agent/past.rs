use super::meta;
use crate::search::notchling_line;
use crate::sessions::history::{dated_folders, short_titled, Opened, PastLine, Reading};
use crate::tool::Tool;
use std::path::Path;

pub(crate) static READING: Reading = Reading {
    tool: Tool::Notchling,
    folders: dated_folders,
    session,
    open,
    unnamed,
};

fn session(name: &str) -> Option<&str> {
    name.strip_suffix(".jsonl")
}

fn open(path: &Path) -> Option<Opened> {
    let meta = meta(&path.to_string_lossy())?;
    if meta.parent.is_some() {
        return None;
    }
    Some(Opened {
        folder: Some(meta.cwd).filter(|c| !c.is_empty()),
        line,
    })
}

fn is_meta(line: &[u8]) -> bool {
    let marker = br#""t":"meta""#;
    line.windows(marker.len()).any(|w| w == marker)
        && serde_json::from_slice::<serde_json::Value>(line)
            .is_ok_and(|v| v.get("t").and_then(serde_json::Value::as_str) == Some("meta"))
}

fn line(data: &[u8]) -> Option<PastLine> {
    if is_meta(data) {
        return None;
    }
    notchling_line(data).map(PastLine::Read)
}

fn unnamed(id: &str, _: &str) -> Option<String> {
    Some(short_titled(Tool::Notchling, id))
}
