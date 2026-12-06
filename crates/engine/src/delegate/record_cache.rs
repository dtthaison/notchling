use super::record::Delegation;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

const SUFFIX: &str = ".json";
const FILE_LIMIT: usize = 20_000;
const FOLDER_LIMIT: usize = 16;
const ATTEMPTS: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: Option<SystemTime>,
    inode: u64,
}

struct Entry {
    stamp: Stamp,
    record: Option<Delegation>,
}

#[derive(Default)]
pub struct RecordCache {
    files: HashMap<PathBuf, Entry>,
    lists: HashMap<PathBuf, Arc<Vec<Delegation>>>,
    parsed: HashMap<PathBuf, u64>,
}

impl RecordCache {
    pub fn parsed_in(&self, dir: &Path) -> u64 {
        self.parsed.get(dir).copied().unwrap_or(0)
    }

    fn current(&self, path: &Path, stamp: Stamp) -> bool {
        self.files.get(path).is_some_and(|e| e.stamp == stamp)
    }
}

fn locked(cache: &Mutex<RecordCache>) -> std::sync::MutexGuard<'_, RecordCache> {
    cache.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(unix)]
fn inode(meta: &std::fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(meta)
}

#[cfg(not(unix))]
fn inode(_: &std::fs::Metadata) -> u64 {
    0
}

fn listing(dir: &Path) -> Vec<(PathBuf, Stamp)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(SUFFIX))
        .filter_map(|e| {
            let path = e.path();
            let meta = std::fs::metadata(&path).ok()?;
            let stamp = Stamp {
                size: meta.len(),
                modified: meta.modified().ok(),
                inode: inode(&meta),
            };
            Some((path, stamp))
        })
        .collect()
}

fn parse(path: &Path) -> Option<Option<Delegation>> {
    let data = std::fs::read(path).ok()?;
    let record = serde_json::from_slice::<Delegation>(&data)
        .ok()
        .filter(|r| r.version <= Delegation::VERSION);
    Some(record)
}

fn sorted(mut records: Vec<Delegation>) -> Vec<Delegation> {
    records.sort_by(|a, b| {
        a.started
            .total_cmp(&b.started)
            .then_with(|| a.file_name().cmp(&b.file_name()))
    });
    records
}

pub fn read_cached(cache: &Mutex<RecordCache>, dir: &Path) -> Arc<Vec<Delegation>> {
    let found = listing(dir);
    let stamps: HashMap<&PathBuf, Stamp> = found.iter().map(|(p, s)| (p, *s)).collect();
    let mut local: HashMap<PathBuf, Option<Delegation>> = HashMap::new();
    let mut unreadable: HashSet<PathBuf> = HashSet::new();
    let mut attempts = 0;
    let mut changed = false;
    loop {
        attempts += 1;
        let todo: Vec<PathBuf> = {
            let state = locked(cache);
            found
                .iter()
                .filter(|(path, stamp)| {
                    !local.contains_key(path)
                        && !unreadable.contains(path)
                        && !state.current(path, *stamp)
                })
                .map(|(path, _)| path.clone())
                .collect()
        };
        let mut parsed_now = 0u64;
        for path in todo {
            parsed_now += 1;
            match parse(&path) {
                Some(record) => {
                    local.insert(path, record);
                }
                None => {
                    unreadable.insert(path);
                }
            }
        }
        let mut state = locked(cache);
        *state.parsed.entry(dir.to_path_buf()).or_default() += parsed_now;
        changed |= !local.is_empty();
        for (path, record) in local.drain() {
            if let Some(stamp) = stamps.get(&path) {
                state.files.insert(
                    path,
                    Entry {
                        stamp: *stamp,
                        record,
                    },
                );
            }
        }
        let complete = found
            .iter()
            .all(|(path, stamp)| unreadable.contains(path) || state.current(path, *stamp));
        if !complete && attempts < ATTEMPTS {
            continue;
        }
        let before = state.files.len();
        state
            .files
            .retain(|path, _| path.parent() != Some(dir) || stamps.contains_key(path));
        let removed = state.files.len() != before;
        let held = state.lists.get(dir).cloned();
        if let Some(held) =
            held.filter(|_| complete && unreadable.is_empty() && !changed && !removed)
        {
            return held;
        }
        let records: Vec<Delegation> = found
            .iter()
            .filter_map(|(path, _)| state.files.get(path).and_then(|e| e.record.clone()))
            .collect();
        let list = Arc::new(sorted(records));
        if complete && unreadable.is_empty() {
            if state.lists.len() >= FOLDER_LIMIT {
                state.lists.clear();
                state.parsed.clear();
            }
            state.lists.insert(dir.to_path_buf(), list.clone());
        } else {
            state.lists.remove(dir);
        }
        if state.files.len() > FILE_LIMIT {
            state.files.clear();
            state.lists.clear();
        }
        return list;
    }
}

pub fn shared() -> &'static Mutex<RecordCache> {
    static CACHE: OnceLock<Mutex<RecordCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(RecordCache::default()))
}

pub fn read_shared(dir: &Path) -> Arc<Vec<Delegation>> {
    read_cached(shared(), dir)
}

#[cfg(test)]
#[path = "record_cache_tests.rs"]
mod tests;
