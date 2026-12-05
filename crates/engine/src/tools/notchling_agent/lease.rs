use std::path::{Path, PathBuf};

pub const RECENT_MS: i64 = 120_000;

pub fn lock_path(home: &Path, id: &str) -> PathBuf {
    home.join("run").join(format!("{id}.lock"))
}

pub fn holder_pid(home: &Path, id: &str) -> Option<u32> {
    holder(home, id).flatten()
}

pub fn id_held_by(home: &Path, pid: u32) -> Option<String> {
    let entries = std::fs::read_dir(home.join("run")).ok()?;
    let mut found = entries.flatten().filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        let id = name.strip_suffix(".lock")?.to_owned();
        (holder_pid(home, &id) == Some(pid)).then_some(id)
    });
    let only = found.next()?;
    found.next().is_none().then_some(only)
}

fn holder(home: &Path, id: &str) -> Option<Option<u32>> {
    let text = std::fs::read_to_string(lock_path(home, id)).ok()?;
    Some(
        text.split(|c: char| !c.is_ascii_digit())
            .find(|part| !part.is_empty())
            .and_then(|part| part.parse().ok()),
    )
}

pub fn held(
    home: &Path,
    id: &str,
    wrote_ms: i64,
    now_ms: i64,
    is_alive: &dyn Fn(u32) -> bool,
) -> bool {
    match holder(home, id) {
        Some(Some(pid)) => is_alive(pid),
        Some(None) | None => now_ms.saturating_sub(wrote_ms) < RECENT_MS,
    }
}
