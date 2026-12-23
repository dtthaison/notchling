use super::record::Delegation;
use notchling_platform::dir_stamp::{inode, DirStamp};
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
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

struct List {
    records: Arc<Vec<Delegation>>,
    folder: Option<DirStamp>,
}

#[derive(Default)]
pub struct RecordCache {
    files: HashMap<PathBuf, Entry>,
    lists: HashMap<PathBuf, List>,
    parsed: HashMap<PathBuf, u64>,
    statted: HashMap<PathBuf, u64>,
}

impl RecordCache {
    pub fn parsed_in(&self, dir: &Path) -> u64 {
        self.parsed.get(dir).copied().unwrap_or(0)
    }

    pub fn statted_in(&self, dir: &Path) -> u64 {
        self.statted.get(dir).copied().unwrap_or(0)
    }

    fn current(&self, path: &Path, stamp: Stamp) -> bool {
        self.files.get(path).is_some_and(|e| e.stamp == stamp)
    }

    fn unchanged(&self, dir: &Path, folder: DirStamp) -> Option<Arc<Vec<Delegation>>> {
        let list = self.lists.get(dir)?;
        (list.folder == Some(folder)).then(|| list.records.clone())
    }
}

fn locked(cache: &Mutex<RecordCache>) -> std::sync::MutexGuard<'_, RecordCache> {
    cache.lock().unwrap_or_else(|e| e.into_inner())
}

struct Listing {
    files: Vec<(PathBuf, Stamp)>,
    stuck: Vec<PathBuf>,
    linked: bool,
    whole: bool,
}

fn listing(dir: &Path) -> Listing {
    let mut listed = Listing {
        files: Vec::new(),
        stuck: Vec::new(),
        linked: false,
        whole: true,
    };
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            listed.whole = error.kind() == ErrorKind::NotFound;
            return listed;
        }
    };
    for entry in entries {
        let Ok(entry) = entry else {
            listed.whole = false;
            continue;
        };
        if !entry.file_name().to_string_lossy().ends_with(SUFFIX) {
            continue;
        }
        listed.linked |= entry.file_type().is_ok_and(|t| t.is_symlink());
        let path = entry.path();
        match std::fs::metadata(&path) {
            Ok(meta) => {
                let stamp = Stamp {
                    size: meta.len(),
                    modified: meta.modified().ok(),
                    inode: inode(&meta),
                };
                listed.files.push((path, stamp));
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => listed.stuck.push(path),
        }
    }
    listed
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
    read_cached_at(cache, dir, SystemTime::now())
}

fn read_cached_at(cache: &Mutex<RecordCache>, dir: &Path, now: SystemTime) -> Arc<Vec<Delegation>> {
    let folder = DirStamp::of(dir);
    if let Some(held) = folder.and_then(|folder| locked(cache).unchanged(dir, folder)) {
        return held;
    }
    let listed = listing(dir);
    let whole = listed.whole;
    if !whole {
        if let Some(list) = locked(cache).lists.get(dir) {
            return list.records.clone();
        }
    }
    let found = listed.files;
    let stuck = listed.stuck;
    let settled = folder.filter(|folder| whole && !listed.linked && folder.settled(now));
    let stamps: HashMap<&PathBuf, Stamp> = found.iter().map(|(p, s)| (p, *s)).collect();
    let mut local: HashMap<PathBuf, Option<Delegation>> = HashMap::new();
    let mut unreadable: HashSet<PathBuf> = HashSet::new();
    let mut attempts = 0;
    let mut changed = false;
    *locked(cache).statted.entry(dir.to_path_buf()).or_default() += found.len() as u64;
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
        state.files.retain(|path, _| {
            !whole
                || path.parent() != Some(dir)
                || stamps.contains_key(path)
                || stuck.contains(path)
        });
        let removed = state.files.len() != before;
        let clean = complete && unreadable.is_empty() && stuck.is_empty();
        let stamp = settled.filter(|_| clean);
        if whole && !changed && !removed {
            if let Some(list) = state.lists.get_mut(dir) {
                list.folder = stamp;
                return list.records.clone();
            }
        }
        let records: Vec<Delegation> = found
            .iter()
            .map(|(path, _)| path)
            .chain(&stuck)
            .filter_map(|path| state.files.get(path).and_then(|e| e.record.clone()))
            .collect();
        let records = Arc::new(sorted(records));
        if whole {
            if state.lists.len() >= FOLDER_LIMIT {
                state.lists.clear();
                state.parsed.clear();
                state.statted.clear();
            }
            let list = List {
                records: records.clone(),
                folder: stamp,
            };
            state.lists.insert(dir.to_path_buf(), list);
        }
        if state.files.len() > FILE_LIMIT {
            state.files.clear();
            state.lists.clear();
        }
        return records;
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
