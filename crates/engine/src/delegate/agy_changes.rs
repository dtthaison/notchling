use std::collections::BTreeMap;
use std::path::Path;
use std::time::SystemTime;

const SKIPPED: [&str; 4] = [".git", "target", "node_modules", ".build"];
const LIMIT: usize = 200_000;

pub type Snapshot = BTreeMap<String, (u64, Option<SystemTime>)>;

pub fn take(root: &Path) -> Option<Snapshot> {
    let mut seen = Snapshot::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).ok()?.flatten() {
            let name = entry.file_name();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if !SKIPPED.iter().any(|s| name == *s) {
                    pending.push(entry.path());
                }
            } else if let Ok(meta) = entry.metadata() {
                seen.insert(
                    entry.path().to_string_lossy().into_owned(),
                    (meta.len(), meta.modified().ok()),
                );
                if seen.len() > LIMIT {
                    return None;
                }
            }
        }
    }
    Some(seen)
}

pub fn unchanged(before: &Option<Snapshot>, root: &Path) -> bool {
    match (before, take(root)) {
        (Some(before), Some(after)) => *before == after,
        _ => false,
    }
}

#[cfg(test)]
#[path = "agy_changes_tests.rs"]
mod tests;
