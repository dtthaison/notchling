use super::record::Delegation;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

const SUFFIX: &str = ".json";
const FILE_LIMIT: usize = 20_000;
const FOLDER_LIMIT: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: Option<SystemTime>,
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
}

fn locked(cache: &Mutex<RecordCache>) -> std::sync::MutexGuard<'_, RecordCache> {
    cache.lock().unwrap_or_else(|e| e.into_inner())
}

fn listing(dir: &Path) -> Vec<(PathBuf, Stamp)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(SUFFIX))
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            let stamp = Stamp {
                size: meta.len(),
                modified: meta.modified().ok(),
            };
            Some((e.path(), stamp))
        })
        .collect()
}

fn parse(path: &Path) -> Option<Delegation> {
    let data = std::fs::read(path).ok()?;
    let record = serde_json::from_slice::<Delegation>(&data).ok()?;
    (record.version <= Delegation::VERSION).then_some(record)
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
    let (stale, held) = {
        let state = locked(cache);
        let stale: Vec<PathBuf> = found
            .iter()
            .filter(|(path, stamp)| state.files.get(path).is_none_or(|e| e.stamp != *stamp))
            .map(|(path, _)| path.clone())
            .collect();
        let held = state.lists.get(dir).cloned();
        (stale, held)
    };
    let fresh: Vec<(PathBuf, Option<Delegation>)> = stale
        .into_iter()
        .map(|path| {
            let record = parse(&path);
            (path, record)
        })
        .collect();
    let mut state = locked(cache);
    let changed = !fresh.is_empty();
    let stamps: HashMap<&PathBuf, Stamp> = found.iter().map(|(p, s)| (p, *s)).collect();
    *state.parsed.entry(dir.to_path_buf()).or_default() += fresh.len() as u64;
    for (path, record) in fresh {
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
    let present: HashSet<&PathBuf> = stamps.keys().copied().collect();
    let before = state.files.len();
    state
        .files
        .retain(|path, _| path.parent() != Some(dir) || present.contains(path));
    let removed = state.files.len() != before;
    if let Some(held) = held.filter(|_| !changed && !removed) {
        return held;
    }
    let records: Vec<Delegation> = found
        .iter()
        .filter_map(|(path, _)| state.files.get(path).and_then(|e| e.record.clone()))
        .collect();
    let list = Arc::new(sorted(records));
    if state.lists.len() >= FOLDER_LIMIT {
        state.lists.clear();
        state.parsed.clear();
    }
    state.lists.insert(dir.to_path_buf(), list.clone());
    if state.files.len() > FILE_LIMIT {
        state.files.clear();
        state.lists.clear();
    }
    list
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
