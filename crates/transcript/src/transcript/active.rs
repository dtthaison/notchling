use super::model::Timestamp;
use super::subagents::ACTIVE_WINDOW;
use super::util::modified_secs;
use notchling_platform::dir_stamp::{entry_inode, DirStamp};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

const RELOOK: f64 = 30.0;
const FOLDER_LIMIT: usize = 256;
const FILE_LIMIT: usize = 20_000;

#[derive(Clone, Copy)]
struct Look {
    at: Timestamp,
    modified: Timestamp,
}

impl Look {
    fn holds(&self, now: Timestamp) -> bool {
        let quiet = self.at - self.modified >= ACTIVE_WINDOW;
        quiet && now >= self.at && now - self.at < RELOOK
    }
}

struct Seen {
    inode: u64,
    look: Option<Look>,
}

#[derive(Default)]
pub(super) struct Folder {
    stamp: Option<DirStamp>,
    files: HashMap<OsString, Seen>,
    statted: u64,
}

impl Folder {
    fn list(&mut self, dir: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            self.files.clear();
            return;
        };
        let mut held = std::mem::take(&mut self.files);
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !name.to_string_lossy().ends_with(".jsonl") {
                continue;
            }
            let inode = entry_inode(&entry);
            let seen = held
                .remove(&name)
                .filter(|seen| seen.inode == inode)
                .unwrap_or(Seen { inode, look: None });
            self.files.insert(name, seen);
        }
    }

    pub(super) fn active(&mut self, dir: &Path, now: Timestamp, listed_at: SystemTime) -> usize {
        let Some(stamp) = DirStamp::of(dir) else {
            self.files.clear();
            self.stamp = None;
            return 0;
        };
        if self.stamp != Some(stamp) {
            self.list(dir);
            self.stamp = stamp.settled(listed_at).then_some(stamp);
        }
        let mut active = 0;
        for (name, seen) in &mut self.files {
            if !seen.look.is_some_and(|look| look.holds(now)) {
                self.statted += 1;
                seen.look = modified_secs(&dir.join(name).to_string_lossy())
                    .map(|modified| Look { at: now, modified });
            }
            if seen
                .look
                .is_some_and(|look| now - look.modified < ACTIVE_WINDOW)
            {
                active += 1;
            }
        }
        active
    }
}

#[derive(Default)]
struct Folders(HashMap<PathBuf, Folder>);

impl Folders {
    fn keep(&mut self, dir: PathBuf, folder: Folder) {
        let files: usize = self.0.values().map(|f| f.files.len()).sum();
        if self.0.len() >= FOLDER_LIMIT || files + folder.files.len() > FILE_LIMIT {
            self.0.clear();
        }
        self.0.insert(dir, folder);
    }
}

fn folders() -> std::sync::MutexGuard<'static, Folders> {
    static CACHE: OnceLock<Mutex<Folders>> = OnceLock::new();
    CACHE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

pub(super) fn count(dir: PathBuf, now: Timestamp) -> usize {
    let mut folder = folders().0.remove(&dir).unwrap_or_default();
    let active = folder.active(&dir, now, SystemTime::now());
    if !folder.files.is_empty() {
        folders().keep(dir, folder);
    }
    active
}

#[cfg(test)]
#[path = "active_tests.rs"]
mod tests;
