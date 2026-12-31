use super::record::Delegation;
use notchling_platform::dir_stamp::{inode, DirStamp};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

const SUFFIX: &str = ".json";
const FILE_LIMIT: usize = 20_000;
const FOLDER_LIMIT: usize = 64;
const ATTEMPTS: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: Option<SystemTime>,
    inode: u64,
}

#[derive(Clone, Copy)]
struct Entry {
    stamp: Stamp,
    at: Option<usize>,
}

struct List {
    records: Arc<Vec<Delegation>>,
    files: HashMap<PathBuf, Entry>,
    folder: Option<DirStamp>,
}

pub struct Listed {
    pub list: Arc<Vec<Delegation>>,
    pub unread: bool,
}

#[derive(Default)]
pub struct RecordCache {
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

    pub fn parsed_total(&self) -> u64 {
        self.parsed.values().sum()
    }

    fn current(&self, dir: &Path, path: &Path, stamp: Stamp) -> bool {
        self.lists
            .get(dir)
            .and_then(|list| list.files.get(path))
            .is_some_and(|e| e.stamp == stamp)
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
    lost: bool,
    whole: bool,
}

fn listing(dir: &Path) -> Listing {
    let mut listed = Listing {
        files: Vec::new(),
        stuck: Vec::new(),
        linked: false,
        lost: false,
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
            Err(error) if error.kind() == ErrorKind::NotFound => listed.lost = true,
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

fn order(a: &Delegation, b: &Delegation) -> Ordering {
    a.started
        .total_cmp(&b.started)
        .then_with(|| a.file_name().cmp(&b.file_name()))
}

enum Old {
    Mine(Vec<Option<Delegation>>),
    Theirs(Arc<Vec<Delegation>>),
}

impl Old {
    fn of(records: Arc<Vec<Delegation>>) -> Old {
        match Arc::try_unwrap(records) {
            Ok(mine) => Old::Mine(mine.into_iter().map(Some).collect()),
            Err(theirs) => Old::Theirs(theirs),
        }
    }

    fn take(&mut self, at: usize) -> Option<Delegation> {
        match self {
            Old::Mine(records) => records.get_mut(at).and_then(Option::take),
            Old::Theirs(records) => records.get(at).cloned(),
        }
    }
}

fn rebuilt(
    old: Option<List>,
    found: &[(PathBuf, Stamp)],
    stuck: &[PathBuf],
    mut parsed: HashMap<PathBuf, Option<Delegation>>,
    folder: Option<DirStamp>,
) -> List {
    let (mut records, files) = match old {
        Some(list) => (Old::of(list.records), list.files),
        None => (Old::Mine(Vec::new()), HashMap::new()),
    };
    let mut kept: Vec<(&PathBuf, Stamp, Option<Delegation>)> = Vec::new();
    for (path, stamp) in found {
        if let Some(record) = parsed.remove(path) {
            kept.push((path, *stamp, record));
        } else if let Some(entry) = files.get(path) {
            let record = entry.at.and_then(|at| records.take(at));
            kept.push((path, entry.stamp, record));
        }
    }
    for path in stuck {
        if let Some(entry) = files.get(path) {
            let record = entry.at.and_then(|at| records.take(at));
            kept.push((path, entry.stamp, record));
        }
    }
    drop(records);
    kept.sort_by(|a, b| match (&a.2, &b.2) {
        (Some(a), Some(b)) => order(a, b),
        (a, b) => b.is_some().cmp(&a.is_some()),
    });
    let mut list = Vec::with_capacity(kept.iter().filter(|k| k.2.is_some()).count());
    let files = kept
        .into_iter()
        .map(|(path, stamp, record)| {
            let at = record.map(|record| {
                list.push(record);
                list.len() - 1
            });
            (path.clone(), Entry { stamp, at })
        })
        .collect();
    List {
        records: Arc::new(list),
        files,
        folder,
    }
}

pub fn read_cached(cache: &Mutex<RecordCache>, dir: &Path) -> Arc<Vec<Delegation>> {
    read_cached_at(cache, dir, SystemTime::now())
}

fn read_cached_at(cache: &Mutex<RecordCache>, dir: &Path, now: SystemTime) -> Arc<Vec<Delegation>> {
    let folder = DirStamp::of(dir);
    if let Some(held) = folder.and_then(|folder| locked(cache).unchanged(dir, folder)) {
        return held;
    }
    scan(cache, dir, folder, now).list
}

pub fn read_listed(cache: &Mutex<RecordCache>, dir: &Path) -> Listed {
    scan(cache, dir, DirStamp::of(dir), SystemTime::now())
}

fn scan(
    cache: &Mutex<RecordCache>,
    dir: &Path,
    folder: Option<DirStamp>,
    now: SystemTime,
) -> Listed {
    let listed = listing(dir);
    let whole = listed.whole;
    if !whole {
        if let Some(list) = locked(cache).lists.get(dir) {
            return Listed {
                list: list.records.clone(),
                unread: true,
            };
        }
    }
    let found = listed.files;
    let stuck = listed.stuck;
    let settled = folder.filter(|folder| whole && !listed.linked && folder.settled(now));
    let mut local: HashMap<PathBuf, Option<Delegation>> = HashMap::new();
    let mut unreadable: HashSet<PathBuf> = HashSet::new();
    let mut attempts = 0;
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
                        && !state.current(dir, path, *stamp)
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
        let complete = found.iter().all(|(path, stamp)| {
            local.contains_key(path)
                || unreadable.contains(path)
                || state.current(dir, path, *stamp)
        });
        if !complete && attempts < ATTEMPTS {
            continue;
        }
        let stamp = settled.filter(|_| complete && unreadable.is_empty() && stuck.is_empty());
        let doubtful =
            !whole || listed.lost || !complete || !unreadable.is_empty() || !stuck.is_empty();
        let same = whole
            && local.is_empty()
            && state.lists.get(dir).is_some_and(|list| {
                let held = found
                    .iter()
                    .map(|(path, _)| path)
                    .chain(&stuck)
                    .filter(|path| list.files.contains_key(*path))
                    .count();
                held == list.files.len()
                    && found
                        .iter()
                        .all(|(path, _)| list.files.contains_key(path) || unreadable.contains(path))
            });
        if same {
            if let Some(list) = state.lists.get_mut(dir) {
                list.folder = stamp;
                return Listed {
                    list: list.records.clone(),
                    unread: doubtful || list.files.values().any(|e| e.at.is_none()),
                };
            }
        }
        let old = if whole { state.lists.remove(dir) } else { None };
        let list = rebuilt(old, &found, &stuck, local, stamp);
        let answer = Listed {
            list: list.records.clone(),
            unread: doubtful || list.files.values().any(|e| e.at.is_none()),
        };
        if whole && folder.is_some() {
            if state.lists.len() >= FOLDER_LIMIT {
                state.lists.clear();
            }
            state.lists.insert(dir.to_path_buf(), list);
        }
        if state.lists.values().map(|l| l.files.len()).sum::<usize>() > FILE_LIMIT {
            state.lists.clear();
        }
        return answer;
    }
}

pub fn shared() -> &'static Mutex<RecordCache> {
    static CACHE: OnceLock<Mutex<RecordCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(RecordCache::default()))
}

pub fn read_shared(dir: &Path) -> Arc<Vec<Delegation>> {
    read_cached(shared(), dir)
}

pub fn read_now(dir: &Path) -> Listed {
    read_listed(shared(), dir)
}

pub fn parsed_total() -> u64 {
    locked(shared()).parsed_total()
}

#[cfg(test)]
#[path = "record_cache_tests.rs"]
mod tests;
