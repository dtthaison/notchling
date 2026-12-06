use super::{lease, list};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    NoSession,
    Running,
    Failed(String),
}

fn modified_ms(path: &Path) -> i64 {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64)
}

fn free_name(trash: &Path, name: &str) -> PathBuf {
    let first = trash.join(name);
    if std::fs::symlink_metadata(&first).is_err() {
        return first;
    }
    (1..)
        .map(|n| trash.join(format!("{name} {n}")))
        .find(|p| std::fs::symlink_metadata(p).is_err())
        .unwrap_or(first)
}

fn bare(id: &str) -> &str {
    id.strip_prefix(list::ROW_PREFIX).unwrap_or(id)
}

pub fn remove(
    home: &Path,
    trash: &Path,
    id: &str,
    now_ms: i64,
    is_alive: &dyn Fn(u32) -> bool,
) -> Result<(), Refusal> {
    let id = bare(id);
    let transcript = list::find(home, id).ok_or(Refusal::NoSession)?;
    if lease::held(home, id, modified_ms(&transcript), now_ms, is_alive) {
        return Err(Refusal::Running);
    }
    std::fs::create_dir_all(trash).map_err(|e| Refusal::Failed(e.to_string()))?;
    let mut parts = vec![transcript.clone()];
    let sibling = transcript.with_extension("");
    if sibling.is_dir() {
        parts.push(sibling);
    }
    for part in parts {
        let name = part
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        std::fs::rename(&part, free_name(trash, &name))
            .map_err(|e| Refusal::Failed(e.to_string()))?;
    }
    let _ = std::fs::remove_file(lease::lock_path(home, id));
    Ok(())
}
