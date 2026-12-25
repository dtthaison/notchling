use super::{lineage, rollout_session, started_in};
use crate::search::codex_line;
use crate::sessions::history::{dated_folders, short_titled, Opened, PastLine, Reading};
use crate::tool::Tool;
use std::path::Path;

pub(crate) static READING: Reading = Reading {
    tool: Tool::Codex,
    folders: dated_folders,
    session: rollout_session,
    open,
    unnamed,
};

fn open(path: &Path) -> Option<Opened> {
    let text = path.to_string_lossy();
    if lineage(&text).is_some() {
        return None;
    }
    Some(Opened {
        folder: started_in(&text),
        line,
    })
}

fn line(data: &[u8]) -> Option<PastLine> {
    codex_line(data).map(PastLine::Read)
}

fn unnamed(id: &str, _: &str) -> Option<String> {
    Some(short_titled(Tool::Codex, id))
}
