use super::model::Timestamp;
use super::subagents::ACTIVE_WINDOW;
use super::util::system_time_secs;
use notchling_platform::dir_stamp::{entry_inode, DirStamp};
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

const RELOOK: f64 = 30.0;
const RECENT: f64 = 600.0;
const FOLDER_LIMIT: usize = 256;
const FILE_LIMIT: usize = 20_000;

#[derive(Clone, Copy)]
struct Look {
    at: Timestamp,
    modified: Timestamp,
}

impl Look {
    fn holds(&self, now: Timestamp) -> bool {
        let quiet = self.at - self.modified >= RECENT;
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
    fn list(&mut self, dir: &Path) -> bool {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                self.files.clear();
                return true;
            }
            Err(_) => return false,
        };
        let mut held = std::mem::take(&mut self.files);
        let mut whole = true;
        for entry in entries {
            let Ok(entry) = entry else {
                whole = false;
                continue;
            };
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
        if !whole {
            self.files.extend(held);
        }
        whole
    }

    pub(super) fn active(&mut self, dir: &Path, now: Timestamp, listed_at: SystemTime) -> usize {
        let stamp = DirStamp::of(dir);
        if stamp.is_none() || self.stamp != stamp {
            let whole = self.list(dir);
            self.stamp = stamp.filter(|stamp| whole && stamp.settled(listed_at));
        }
        let mut active = 0;
        for (name, seen) in &mut self.files {
            if !seen.look.is_some_and(|look| look.holds(now)) {
                self.statted += 1;
                match std::fs::metadata(dir.join(name)).and_then(|meta| meta.modified()) {
                    Ok(modified) => {
                        seen.look =
                            system_time_secs(modified).map(|modified| Look { at: now, modified });
                    }
                    Err(error) if error.kind() == ErrorKind::NotFound => seen.look = None,
                    Err(_) => {}
                }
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
