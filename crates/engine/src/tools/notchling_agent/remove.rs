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

pub fn is_running(
    home: &Path,
    id: &str,
    now_ms: i64,
    is_alive: &dyn Fn(u32) -> bool,
) -> Option<bool> {
    let id = bare(id);
    let transcript = list::find(home, id)?;
    Some(lease::held(
        home,
        id,
        modified_ms(&transcript),
        now_ms,
        is_alive,
    ))
}

pub fn is_running_by_lock(home: &Path, id: &str, is_alive: &dyn Fn(u32) -> bool) -> Option<bool> {
    let id = bare(id);
    list::find(home, id)?;
    Some(lease::held_by_lock(home, id, is_alive))
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

pub fn move_into(from: &Path, to: &Path) -> Result<(), String> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    if let Err(e) = copy_tree(from, to) {
        let _ = if to.is_dir() {
            std::fs::remove_dir_all(to)
        } else {
            std::fs::remove_file(to)
        };
        return Err(e.to_string());
    }
    let gone = if from.is_dir() {
        std::fs::remove_dir_all(from)
    } else {
        std::fs::remove_file(from)
    };
    gone.map_err(|e| e.to_string())
}

pub fn remove(
    home: &Path,
    trash: &Path,
    id: &str,
    now_ms: i64,
    is_alive: &dyn Fn(u32) -> bool,
) -> Result<(), Refusal> {
    let running = is_running(home, id, now_ms, is_alive).ok_or(Refusal::NoSession)?;
    remove_when(home, trash, id, running)
}

pub fn remove_by_lock(
    home: &Path,
    trash: &Path,
    id: &str,
    is_alive: &dyn Fn(u32) -> bool,
) -> Result<(), Refusal> {
    let running = is_running_by_lock(home, id, is_alive).ok_or(Refusal::NoSession)?;
    remove_when(home, trash, id, running)
}

fn remove_when(home: &Path, trash: &Path, id: &str, running: bool) -> Result<(), Refusal> {
    let id = bare(id);
    if running {
        return Err(Refusal::Running);
    }
    let transcript = list::find(home, id).ok_or(Refusal::NoSession)?;
    let _claim = lease::claim(home, id).ok_or(Refusal::Running)?;
    std::fs::create_dir_all(trash).map_err(|e| Refusal::Failed(e.to_string()))?;
    let mut parts = vec![(transcript.clone(), None)];
    let sibling = transcript.with_extension("");
    if sibling.is_dir() {
        parts.push((sibling, None));
    }
    let pictures = home.join("attachments").join(id);
    if pictures.is_dir() {
        parts.push((pictures, Some(format!("{id} attachments"))));
    }
    for (part, named) in parts {
        let name = named.unwrap_or_else(|| {
            part.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
        move_into(&part, &free_name(trash, &name)).map_err(Refusal::Failed)?;
    }
    let _ = std::fs::remove_file(lease::lock_path(home, id));
    Ok(())
}
