#[cfg(target_os = "macos")]
use std::collections::VecDeque;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use crate::{Error, Result};

#[cfg(target_os = "macos")]
mod fsevents;

const MAX_DEPTH: usize = 32;
#[cfg(target_os = "macos")]
const SETTLE: [Duration; 2] = [Duration::from_millis(300), Duration::from_millis(1500)];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Batch {
    pub paths: BTreeSet<PathBuf>,
    pub rescan: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct WatchConfig {
    pub poll: Duration,
    pub debounce: Duration,
    pub max_latency: Duration,
    pub settle: bool,
    pub shallow: bool,
}

impl Default for WatchConfig {
    fn default() -> Self {
        WatchConfig {
            poll: Duration::from_secs(1),
            debounce: Duration::from_secs(2),
            max_latency: Duration::from_secs(5),
            settle: false,
            shallow: false,
        }
    }
}

type Snapshot = BTreeMap<PathBuf, (SystemTime, u64)>;

fn scan_into(dir: &Path, deeper: usize, out: &mut Snapshot) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.is_dir() {
            if let Some(deeper) = deeper.checked_sub(1) {
                scan_into(&entry.path(), deeper, out);
            }
        } else if meta.is_file() {
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            out.insert(entry.path(), (modified, meta.len()));
        }
    }
}

fn scan(folders: &[PathBuf], shallow: bool) -> Snapshot {
    let deeper = if shallow { 0 } else { MAX_DEPTH };
    let mut out = Snapshot::new();
    for folder in folders {
        scan_into(folder, deeper, &mut out);
    }
    out
}

#[cfg(target_os = "macos")]
fn watched(path: &Path, folders: &[PathBuf], shallow: bool) -> bool {
    !shallow
        || path
            .parent()
            .is_some_and(|parent| folders.iter().any(|folder| folder == parent))
}

fn diff(old: &Snapshot, new: &Snapshot) -> BTreeSet<PathBuf> {
    let mut changed = BTreeSet::new();
    for (path, stamp) in new {
        if old.get(path) != Some(stamp) {
            changed.insert(path.clone());
        }
    }
    for path in old.keys() {
        if !new.contains_key(path) {
            changed.insert(path.clone());
        }
    }
    changed
}

struct Collector {
    pending: Batch,
    quiet_since: Instant,
    first_change: Instant,
}

impl Collector {
    fn new() -> Collector {
        let now = Instant::now();
        Collector {
            pending: Batch::default(),
            quiet_since: now,
            first_change: now,
        }
    }

    fn waiting(&self) -> bool {
        self.pending.rescan || !self.pending.paths.is_empty()
    }

    fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>, rescan: bool, now: Instant) {
        let was_waiting = self.waiting();
        let mut any = rescan;
        for path in paths {
            any = true;
            self.pending.paths.insert(path);
        }
        if !any {
            return;
        }
        if !was_waiting {
            self.first_change = now;
        }
        self.pending.rescan |= rescan;
        self.quiet_since = now;
    }

    fn due_at(&self, config: &WatchConfig) -> Option<Instant> {
        self.waiting().then(|| {
            (self.quiet_since + config.debounce).min(self.first_change + config.max_latency)
        })
    }

    fn take_if_due(&mut self, now: Instant, config: &WatchConfig) -> Option<Batch> {
        let due = self.due_at(config).is_some_and(|at| now >= at);
        due.then(|| std::mem::take(&mut self.pending))
    }
}

enum Stop {
    Poll(Sender<()>),
    #[cfg(target_os = "macos")]
    Native(fsevents::Stream),
}

pub struct Watcher {
    stop: Option<Stop>,
    thread: Option<JoinHandle<()>>,
}

impl Watcher {
    pub fn start(folders: Vec<PathBuf>, config: WatchConfig) -> Result<(Watcher, Receiver<Batch>)> {
        let existing = existing(folders);
        if existing.is_empty() {
            return Err(Error::System("no folder to watch exists".into()));
        }
        if let Some(started) = start_native(&existing, config) {
            return Ok(started);
        }
        start_polling(existing, config)
    }

    pub fn start_without_polling(
        folders: Vec<PathBuf>,
        config: WatchConfig,
    ) -> Option<(Watcher, Receiver<Batch>)> {
        let existing = existing(folders);
        if existing.is_empty() {
            return None;
        }
        start_native(&existing, config)
    }
}

fn existing(folders: Vec<PathBuf>) -> Vec<PathBuf> {
    folders.into_iter().filter(|f| f.is_dir()).collect()
}

impl Drop for Watcher {
    fn drop(&mut self) {
        match self.stop.take() {
            Some(Stop::Poll(sender)) => drop(sender),
            #[cfg(target_os = "macos")]
            Some(Stop::Native(stream)) => drop(stream),
            None => {}
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn start_polling(folders: Vec<PathBuf>, config: WatchConfig) -> Result<(Watcher, Receiver<Batch>)> {
    let first = scan(&folders, config.shallow);
    let (stop_tx, stop_rx) = mpsc::channel();
    let (batch_tx, batch_rx) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("notchling-watch".into())
        .spawn(move || poll(folders, first, config, stop_rx, batch_tx))
        .map_err(Error::Io)?;
    Ok((
        Watcher {
            stop: Some(Stop::Poll(stop_tx)),
            thread: Some(thread),
        },
        batch_rx,
    ))
}

fn poll(
    folders: Vec<PathBuf>,
    first: Snapshot,
    config: WatchConfig,
    stop: Receiver<()>,
    out: Sender<Batch>,
) {
    let mut last = first;
    let mut roots_present = vec![true; folders.len()];
    let mut collector = Collector::new();
    loop {
        match stop.recv_timeout(config.poll) {
            Err(RecvTimeoutError::Timeout) => {}
            _ => return,
        }
        let now_present: Vec<bool> = folders.iter().map(|f| f.is_dir()).collect();
        let roots_changed = now_present != roots_present;
        roots_present = now_present;
        let next = scan(&folders, config.shallow);
        let changed = diff(&last, &next);
        last = next;
        let now = Instant::now();
        collector.add(changed, roots_changed, now);
        if let Some(batch) = collector.take_if_due(now, &config) {
            if out.send(batch).is_err() {
                return;
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn file_stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = fs::symlink_metadata(path).ok()?;
    meta.is_file().then(|| {
        (
            meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            meta.len(),
        )
    })
}

#[cfg(target_os = "macos")]
fn stream_latency(config: &WatchConfig) -> Duration {
    (config.debounce / 4).clamp(Duration::from_millis(10), Duration::from_millis(500))
}

#[cfg(not(target_os = "macos"))]
fn start_native(_: &[PathBuf], _: WatchConfig) -> Option<(Watcher, Receiver<Batch>)> {
    None
}

#[cfg(target_os = "macos")]
fn start_native(folders: &[PathBuf], config: WatchConfig) -> Option<(Watcher, Receiver<Batch>)> {
    let first = config.settle.then(|| scan(folders, config.shallow));
    let (event_tx, event_rx) = mpsc::channel();
    let stream = fsevents::Stream::start(
        fsevents::real_roots(folders),
        stream_latency(&config),
        event_tx,
    )?;
    let (batch_tx, batch_rx) = mpsc::channel();
    let folders = folders.to_vec();
    let thread = std::thread::Builder::new()
        .name("notchling-watch".into())
        .spawn(move || batch_events(folders, first, config, event_rx, batch_tx))
        .ok()?;
    Some((
        Watcher {
            stop: Some(Stop::Native(stream)),
            thread: Some(thread),
        },
        batch_rx,
    ))
}

#[cfg(target_os = "macos")]
const ROOT_CHECK: Duration = if cfg!(test) {
    Duration::from_millis(200)
} else {
    Duration::from_secs(5)
};

#[cfg(target_os = "macos")]
fn root_ids(folders: &[PathBuf]) -> Vec<Option<(u64, u64)>> {
    use std::os::unix::fs::MetadataExt;
    folders
        .iter()
        .map(|f| {
            fs::metadata(f)
                .ok()
                .filter(|m| m.is_dir())
                .map(|m| (m.dev(), m.ino()))
        })
        .collect()
}

#[cfg(target_os = "macos")]
fn batch_events(
    folders: Vec<PathBuf>,
    first: Option<Snapshot>,
    config: WatchConfig,
    events: Receiver<fsevents::Event>,
    out: Sender<Batch>,
) {
    let mut roots_seen = root_ids(&folders);
    let mut next_root_check = Instant::now() + ROOT_CHECK;
    let mut collector = Collector::new();
    let mut last = first.unwrap_or_default();
    let started = Instant::now();
    let mut settles: VecDeque<Instant> = if config.settle {
        SETTLE.iter().map(|after| started + *after).collect()
    } else {
        VecDeque::new()
    };
    let mut reported: BTreeMap<PathBuf, Option<(SystemTime, u64)>> = BTreeMap::new();
    loop {
        let wake = [
            collector.due_at(&config),
            settles.front().copied(),
            Some(next_root_check),
        ]
        .into_iter()
        .flatten()
        .min();
        let got = match wake {
            Some(at) => events.recv_timeout(at.saturating_duration_since(Instant::now())),
            None => events.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let mut roots_changed = || {
            let now = root_ids(&folders);
            let changed = now != roots_seen;
            roots_seen = now;
            changed
        };
        match got {
            Ok(mut event) => {
                event
                    .paths
                    .retain(|path| watched(path, &folders, config.shallow));
                if !settles.is_empty() {
                    for path in &event.paths {
                        reported.insert(path.clone(), file_stamp(path));
                    }
                }
                let changed = roots_changed();
                collector.add(event.paths, event.rescan || changed, Instant::now());
                next_root_check = Instant::now() + ROOT_CHECK;
            }
            Err(RecvTimeoutError::Timeout) => {
                if Instant::now() >= next_root_check {
                    if roots_changed() {
                        collector.add(Vec::new(), true, Instant::now());
                    }
                    next_root_check = Instant::now() + ROOT_CHECK;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
        while settles.front().is_some_and(|at| Instant::now() >= *at) {
            settles.pop_front();
            let next = scan(&folders, config.shallow);
            let missed: BTreeSet<PathBuf> = diff(&last, &next)
                .into_iter()
                .filter(|path| reported.get(path) != Some(&next.get(path).copied()))
                .collect();
            if settles.is_empty() {
                reported = BTreeMap::new();
                last = Snapshot::new();
            } else {
                last = next;
            }
            collector.add(missed, false, Instant::now());
        }
        if let Some(batch) = collector.take_if_due(Instant::now(), &config) {
            if out.send(batch).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::testdir::TempDir;

    const FAST: WatchConfig = WatchConfig {
        poll: Duration::from_millis(20),
        debounce: Duration::from_millis(80),
        max_latency: Duration::from_secs(2),
        settle: true,
        shallow: false,
    };
    const SHALLOW: WatchConfig = WatchConfig {
        shallow: true,
        ..FAST
    };
    const WAIT: Duration = Duration::from_secs(5);

    fn stamp(secs: u64, len: u64) -> (SystemTime, u64) {
        (SystemTime::UNIX_EPOCH + Duration::from_secs(secs), len)
    }

    fn until_seen(rx: &Receiver<Batch>, file: &Path) -> Batch {
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let batch = rx
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("{} was never reported", file.display()));
            if batch.paths.contains(file) {
                return batch;
            }
        }
    }

    #[test]
    fn diff_reports_added_removed_and_changed_only() {
        let mut old = Snapshot::new();
        old.insert("/a".into(), stamp(1, 1));
        old.insert("/b".into(), stamp(1, 1));
        old.insert("/c".into(), stamp(1, 1));
        let mut new = Snapshot::new();
        new.insert("/a".into(), stamp(1, 1));
        new.insert("/b".into(), stamp(2, 1));
        new.insert("/d".into(), stamp(1, 1));
        let got: Vec<_> = diff(&old, &new).into_iter().collect();
        assert_eq!(
            got,
            vec![
                PathBuf::from("/b"),
                PathBuf::from("/c"),
                PathBuf::from("/d")
            ]
        );
    }

    #[test]
    fn no_folder_is_an_error() {
        let dir = TempDir::new();
        assert!(Watcher::start(vec![dir.path().join("missing")], FAST).is_err());
    }

    #[test]
    fn reports_a_new_file_in_a_subfolder() {
        let dir = TempDir::new();
        fs::create_dir_all(dir.path().join("sub")).unwrap();
        let (_watcher, rx) = Watcher::start(vec![dir.path().to_path_buf()], FAST).unwrap();
        let file = dir.path().join("sub/new.txt");
        fs::write(&file, b"hi").unwrap();
        assert!(!until_seen(&rx, &file).rescan);
    }

    #[test]
    fn a_shallow_watch_scans_only_the_files_directly_in_the_folder() {
        let dir = TempDir::new();
        fs::create_dir_all(dir.path().join("sub/deeper")).unwrap();
        for file in ["here", "sub/there", "sub/deeper/far"] {
            fs::write(dir.path().join(file), b"x").unwrap();
        }
        let folders = [dir.path().to_path_buf()];
        let near: Vec<PathBuf> = scan(&folders, true).into_keys().collect();
        assert_eq!(near, vec![dir.path().join("here")]);
        assert_eq!(scan(&folders, false).len(), 3);
    }

    #[test]
    fn a_shallow_watch_says_nothing_about_a_subfolders_files() {
        for polled in [false, true] {
            let dir = TempDir::new();
            fs::create_dir(dir.path().join("sub")).unwrap();
            let folders = vec![dir.path().to_path_buf()];
            let (_watcher, rx) = if polled {
                start_polling(folders, SHALLOW).unwrap()
            } else {
                Watcher::start(folders, SHALLOW).unwrap()
            };
            let far = dir.path().join("sub/far.jsonl");
            fs::write(&far, b"x").unwrap();
            let near = dir.path().join("near.jsonl");
            fs::write(&near, b"x").unwrap();
            let deadline = Instant::now() + WAIT;
            let mut seen = BTreeSet::new();
            while !seen.contains(&near) {
                let left = deadline.saturating_duration_since(Instant::now());
                seen.extend(rx.recv_timeout(left).expect("the near file").paths);
            }
            let extra = rx.recv_timeout(Duration::from_millis(500));
            seen.extend(extra.map(|batch| batch.paths).unwrap_or_default());
            assert!(!seen.contains(&far), "{seen:?}");
        }
    }

    #[test]
    fn reports_a_change_and_a_removal() {
        let dir = TempDir::new();
        let file = dir.path().join("f.txt");
        fs::write(&file, b"one").unwrap();
        let (_watcher, rx) = Watcher::start(vec![dir.path().to_path_buf()], FAST).unwrap();
        fs::write(&file, b"longer content").unwrap();
        until_seen(&rx, &file);
        fs::remove_file(&file).unwrap();
        until_seen(&rx, &file);
    }

    #[test]
    fn a_write_right_after_start_is_reported() {
        for _ in 0..8 {
            let dir = TempDir::new();
            fs::create_dir_all(dir.path().join("sub")).unwrap();
            let (_watcher, rx) = Watcher::start(vec![dir.path().to_path_buf()], FAST).unwrap();
            let file = dir.path().join("sub/new.txt");
            fs::write(&file, b"hi").unwrap();
            let deadline = Instant::now() + WAIT;
            let mut seen = BTreeSet::new();
            while !seen.contains(&file) {
                let left = deadline.saturating_duration_since(Instant::now());
                seen.extend(
                    rx.recv_timeout(left)
                        .expect("the first write was missed")
                        .paths,
                );
            }
        }
    }

    #[test]
    fn a_burst_of_writes_is_reported_together() {
        let dir = TempDir::new();
        let (_watcher, rx) = Watcher::start(vec![dir.path().to_path_buf()], FAST).unwrap();
        let files: Vec<PathBuf> = (0..3).map(|i| dir.path().join(format!("f{i}"))).collect();
        for f in &files {
            fs::write(f, b"x").unwrap();
        }
        let mut seen = BTreeSet::new();
        let deadline = Instant::now() + WAIT;
        while !files.iter().all(|f| seen.contains(f)) {
            let left = deadline.saturating_duration_since(Instant::now());
            seen.extend(
                rx.recv_timeout(left)
                    .expect("a file was never reported")
                    .paths,
            );
        }
    }

    #[test]
    fn nothing_is_sent_while_nothing_changes() {
        let dir = TempDir::new();
        fs::write(dir.path().join("f"), b"x").unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        let (_watcher, rx) = Watcher::start(vec![dir.path().to_path_buf()], FAST).unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err());
    }

    #[test]
    fn a_vanished_watched_folder_asks_for_a_rescan() {
        let dir = TempDir::new();
        let watched = dir.path().join("w");
        fs::create_dir(&watched).unwrap();
        let (_watcher, rx) = Watcher::start(vec![watched.clone()], FAST).unwrap();
        fs::remove_dir_all(&watched).unwrap();
        assert!(rx.recv_timeout(WAIT).unwrap().rescan);
    }

    #[test]
    fn moving_a_parent_of_the_watched_folder_asks_for_a_rescan() {
        let dir = TempDir::new();
        let watched = dir.path().join("a/b/w");
        fs::create_dir_all(&watched).unwrap();
        let (_watcher, rx) = Watcher::start(vec![watched.clone()], FAST).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        fs::rename(dir.path().join("a"), dir.path().join("moved")).unwrap();
        let deadline = Instant::now() + WAIT;
        let mut rescan = false;
        while !rescan {
            let left = deadline.saturating_duration_since(Instant::now());
            rescan = rx.recv_timeout(left).expect("a rescan").rescan;
        }
    }

    #[test]
    fn steady_writes_still_produce_a_batch_within_the_max_latency() {
        let dir = TempDir::new();
        let file = dir.path().join("busy.log");
        fs::write(&file, b"x").unwrap();
        let config = WatchConfig {
            debounce: Duration::from_millis(300),
            max_latency: Duration::from_millis(600),
            ..FAST
        };
        let (_watcher, rx) = Watcher::start(vec![dir.path().to_path_buf()], config).unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer = {
            let (file, stop) = (file.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut len = 1;
                while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                    len += 1;
                    fs::write(&file, vec![b'x'; len]).unwrap();
                    std::thread::sleep(Duration::from_millis(10));
                }
            })
        };
        let started = Instant::now();
        let first = rx.recv_timeout(Duration::from_secs(3));
        let waited = started.elapsed();
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        writer.join().unwrap();
        let batch = first.expect("a batch although the writes never paused");
        assert!(batch.paths.contains(&file));
        assert!(waited < Duration::from_millis(1500), "{waited:?}");
    }

    #[test]
    fn the_max_latency_does_not_cut_a_debounce_short() {
        let dir = TempDir::new();
        let config = WatchConfig {
            debounce: Duration::from_millis(300),
            max_latency: Duration::from_secs(5),
            ..FAST
        };
        let (_watcher, rx) = Watcher::start(vec![dir.path().to_path_buf()], config).unwrap();
        fs::write(dir.path().join("f"), b"x").unwrap();
        let started = Instant::now();
        until_seen(&rx, &dir.path().join("f"));
        assert!(started.elapsed() >= Duration::from_millis(280));
    }

    #[test]
    fn without_polling_there_is_a_watcher_only_where_the_system_sends_events() {
        let dir = TempDir::new();
        assert!(Watcher::start_without_polling(Vec::new(), FAST).is_none());
        let started = Watcher::start_without_polling(vec![dir.path().to_path_buf()], FAST);
        assert_eq!(started.is_some(), cfg!(target_os = "macos"));
        if let Some((_watcher, rx)) = started {
            fs::write(dir.path().join("f"), b"x").unwrap();
            until_seen(&rx, &dir.path().join("f"));
        }
    }

    #[test]
    fn dropping_the_watcher_stops_it_promptly() {
        let dir = TempDir::new();
        let slow = WatchConfig {
            poll: Duration::from_secs(30),
            debounce: Duration::from_secs(30),
            max_latency: Duration::from_secs(30),
            ..FAST
        };
        let (watcher, rx) = Watcher::start(vec![dir.path().to_path_buf()], slow).unwrap();
        let started = Instant::now();
        drop(watcher);
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(rx.recv_timeout(WAIT), Err(RecvTimeoutError::Disconnected));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_a_mac_the_kernel_says_what_changed() {
        let dir = TempDir::new();
        let (watcher, _rx) = Watcher::start(vec![dir.path().to_path_buf()], FAST).unwrap();
        assert!(matches!(watcher.stop, Some(Stop::Native(_))));
    }

    #[cfg(target_os = "macos")]
    fn handles_inside(dir: &Path) -> Vec<PathBuf> {
        use std::os::unix::ffi::OsStrExt;
        let real = fs::canonicalize(dir).unwrap();
        let top = unsafe { libc::getdtablesize() }.clamp(0, 1 << 16);
        (0..top)
            .filter_map(|fd| {
                let mut buf = [0u8; libc::PATH_MAX as usize];
                if unsafe { libc::fcntl(fd, libc::F_GETPATH, buf.as_mut_ptr()) } == -1 {
                    return None;
                }
                let len = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
                let path = PathBuf::from(std::ffi::OsStr::from_bytes(&buf[..len]));
                path.starts_with(&real).then_some(path)
            })
            .collect()
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn many_watchers_hold_no_handle_on_a_watched_folders_parents_and_none_once_dropped() {
        let dir = TempDir::new();
        let deep = dir.path().join("a/b/c/d/e/f");
        fs::create_dir_all(&deep).unwrap();
        let watchers: Vec<_> = (0..10)
            .map(|_| Watcher::start(vec![deep.clone()], FAST).unwrap())
            .collect();
        std::thread::sleep(Duration::from_millis(300));
        let real = fs::canonicalize(&deep).unwrap();
        let held = handles_inside(dir.path());
        let parents: Vec<_> = held.iter().filter(|p| **p != real).collect();
        assert!(parents.is_empty(), "handles on parents: {parents:?}");
        assert!(held.len() <= watchers.len(), "{held:?}");
        drop(watchers);
        let deadline = Instant::now() + WAIT;
        while !handles_inside(dir.path()).is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(handles_inside(dir.path()), Vec::<PathBuf>::new());
    }

    #[test]
    fn a_burst_is_coalesced_into_one_batch() {
        let dir = TempDir::new();
        let config = WatchConfig {
            debounce: Duration::from_millis(700),
            ..FAST
        };
        let (_watcher, rx) = Watcher::start(vec![dir.path().to_path_buf()], config).unwrap();
        std::thread::sleep(Duration::from_millis(400));
        let files: Vec<PathBuf> = (0..20).map(|i| dir.path().join(format!("f{i}"))).collect();
        for f in &files {
            fs::write(f, b"x").unwrap();
        }
        let batch = rx.recv_timeout(WAIT).unwrap();
        assert!(files.iter().all(|f| batch.paths.contains(f)), "{batch:?}");
        let extra = rx.recv_timeout(Duration::from_millis(300));
        assert!(extra.is_err(), "{extra:?}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn settling_reports_a_gap_change_once_and_an_event_change_once() {
        let dir = TempDir::new();
        let (idle, gap, evented) = (
            dir.path().join("idle"),
            dir.path().join("gap"),
            dir.path().join("evented"),
        );
        fs::write(&idle, b"x").unwrap();
        let first = scan(&[dir.path().to_path_buf()], false);
        fs::write(&gap, b"x").unwrap();
        fs::write(&evented, b"x").unwrap();
        let (event_tx, event_rx) = mpsc::channel();
        let (batch_tx, batch_rx) = mpsc::channel();
        event_tx
            .send(fsevents::Event {
                paths: vec![evented.clone()],
                rescan: false,
            })
            .unwrap();
        let folders = vec![dir.path().to_path_buf()];
        let thread = std::thread::spawn(move || {
            batch_events(folders, Some(first), FAST, event_rx, batch_tx)
        });
        let mut counts: BTreeMap<PathBuf, usize> = BTreeMap::new();
        let end = Instant::now() + Duration::from_millis(2500);
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            if let Ok(batch) = batch_rx.recv_timeout(left) {
                for path in batch.paths {
                    *counts.entry(path).or_default() += 1;
                }
            }
        }
        drop(event_tx);
        thread.join().unwrap();
        assert_eq!(counts.get(&gap), Some(&1), "{counts:?}");
        assert_eq!(counts.get(&evented), Some(&1), "{counts:?}");
        assert_eq!(counts.get(&idle), None, "{counts:?}");
    }

    #[test]
    fn a_vanished_folder_asks_for_a_rescan_and_the_others_still_report() {
        let dir = TempDir::new();
        let (gone, kept) = (dir.path().join("gone"), dir.path().join("kept"));
        fs::create_dir(&gone).unwrap();
        fs::create_dir(&kept).unwrap();
        fs::write(gone.join("f"), b"x").unwrap();
        let (_watcher, rx) = Watcher::start(vec![gone.clone(), kept.clone()], FAST).unwrap();
        fs::remove_dir_all(&gone).unwrap();
        let mut rescan = false;
        while !rescan {
            rescan = rx.recv_timeout(WAIT).unwrap().rescan;
        }
        let file = kept.join("after.txt");
        fs::write(&file, b"x").unwrap();
        assert!(!until_seen(&rx, &file).rescan);
    }

    #[test]
    fn dropping_the_watcher_stops_delivery() {
        let dir = TempDir::new();
        let config = WatchConfig {
            debounce: Duration::from_secs(30),
            max_latency: Duration::from_secs(60),
            ..FAST
        };
        let (watcher, rx) = Watcher::start(vec![dir.path().to_path_buf()], config).unwrap();
        fs::write(dir.path().join("f"), b"x").unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let started = Instant::now();
        drop(watcher);
        assert!(started.elapsed() < Duration::from_secs(5));
        fs::write(dir.path().join("g"), b"x").unwrap();
        assert_eq!(rx.recv_timeout(WAIT), Err(RecvTimeoutError::Disconnected));
    }

    #[test]
    fn the_polling_fallback_reports_changes_and_a_vanished_folder() {
        let dir = TempDir::new();
        let watched = dir.path().join("w");
        fs::create_dir(&watched).unwrap();
        let (_watcher, rx) = start_polling(vec![watched.clone()], FAST).unwrap();
        let file = watched.join("f.txt");
        fs::write(&file, b"hi").unwrap();
        until_seen(&rx, &file);
        fs::remove_dir_all(&watched).unwrap();
        assert!(rx.recv_timeout(WAIT).unwrap().rescan);
    }

    #[test]
    fn a_path_changing_again_keeps_the_batch_waiting_for_quiet() {
        let config = WatchConfig {
            poll: Duration::from_millis(10),
            debounce: Duration::from_millis(100),
            max_latency: Duration::from_secs(1),
            settle: false,
            shallow: false,
        };
        let t0 = Instant::now();
        let mut c = Collector::new();
        assert_eq!(c.due_at(&config), None);
        c.add([PathBuf::from("/a")], false, t0);
        c.add([PathBuf::from("/a")], false, t0 + Duration::from_millis(80));
        assert_eq!(
            c.due_at(&config),
            Some(t0 + Duration::from_millis(180)),
            "the second change restarts the quiet clock"
        );
        assert!(c
            .take_if_due(t0 + Duration::from_millis(150), &config)
            .is_none());
        for ms in (100..1200).step_by(50) {
            c.add([PathBuf::from("/a")], false, t0 + Duration::from_millis(ms));
        }
        assert_eq!(c.due_at(&config), Some(t0 + Duration::from_secs(1)));
        let batch = c.take_if_due(t0 + Duration::from_secs(1), &config).unwrap();
        assert_eq!(batch.paths.len(), 1);
        assert_eq!(c.due_at(&config), None);
        c.add(Vec::new(), false, t0);
        assert_eq!(c.due_at(&config), None, "nothing new is not a change");
    }
}
