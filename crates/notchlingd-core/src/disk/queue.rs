use crate::contract::{self, Failure};
use crate::disk::folders::{self, Merged, Procs};
use crate::disk::{self, whole_gb, FreeSpace, Thresholds};
use notchling_engine::delegate::{build_target, options};
use notchling_locale::disk as words;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const WAITS: &str = "disk-waits";
pub const POLL: Duration = Duration::from_secs(10);
pub const STATE: &str = "waiting-for-disk";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Blocker {
    Space { free_gb: u64, need_gb: u64 },
    Folders { count: usize, cap: usize },
}

impl Blocker {
    pub fn text(&self) -> String {
        match self {
            Blocker::Space { free_gb, need_gb } => {
                words::waiting_space(&free_gb.to_string(), &need_gb.to_string())
            }
            Blocker::Folders { count, cap } => {
                words::waiting_folders(&count.to_string(), &cap.to_string())
            }
        }
    }
}

pub struct Gate<'a> {
    pub data_dir: &'a Path,
    pub settings_file: &'a Path,
    pub probe: &'a dyn FreeSpace,
    pub merged: &'a dyn Merged,
    pub procs: &'a dyn Procs,
    pub root: &'a Path,
}

impl Gate<'_> {
    pub fn blocker(&self, folder: &Path) -> Option<Blocker> {
        if let Some(space) = self.probe.space(folder) {
            let thresholds = Thresholds::read(self.settings_file);
            if thresholds.blocks_write(space) {
                return Some(Blocker::Space {
                    free_gb: whole_gb(space.free),
                    need_gb: thresholds.write_gb,
                });
            }
        }
        self.folders_blocker(folder)
    }

    pub fn claim(&self, folder: &Path, pid: u32) -> bool {
        let folder = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
        let Some(own) = build_target::dir_in(self.root, &folder) else {
            return false;
        };
        if std::fs::create_dir_all(&own).is_err() {
            return false;
        }
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or_default();
        folders::note_start(self.data_dir, &folder, now_ms, pid, self.root, self.procs)
    }

    fn folders_blocker(&self, folder: &Path) -> Option<Blocker> {
        let folder = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
        let own = build_target::dir_in(self.root, &folder)?;
        if own.is_dir() {
            return None;
        }
        let cap = disk::max_build_folders(self.settings_file);
        loop {
            let entries = folders::list(self.data_dir, self.root, self.merged, self.procs);
            if entries.len() < cap {
                return None;
            }
            let blocked = Blocker::Folders {
                count: entries.len(),
                cap,
            };
            let Some(oldest) = entries.iter().find(|e| e.why.can_go()) else {
                return Some(blocked);
            };
            if !folders::remove(self.data_dir, self.root, oldest) {
                return Some(blocked);
            }
        }
    }
}

pub trait Clock {
    fn elapsed(&self) -> Duration;
    fn sleep(&self, span: Duration);
}

pub struct SystemClock(Instant);

impl SystemClock {
    pub fn start() -> SystemClock {
        SystemClock(Instant::now())
    }
}

impl Clock for SystemClock {
    fn elapsed(&self) -> Duration {
        self.0.elapsed()
    }

    fn sleep(&self, span: Duration) {
        std::thread::sleep(span);
    }
}

pub fn wait_for_room(
    gate: &Gate,
    folder: &Path,
    deadline: Duration,
    clock: &dyn Clock,
    waiting: &mut dyn FnMut(&Blocker),
    resumed: &mut dyn FnMut(),
) -> Result<(), Blocker> {
    let mut was_blocked = false;
    loop {
        let Some(blocker) = gate.blocker(folder) else {
            if was_blocked {
                resumed();
            }
            return Ok(());
        };
        if deadline.is_zero() {
            return Err(blocker);
        }
        waiting(&blocker);
        was_blocked = true;
        if clock.elapsed() >= deadline {
            return Err(blocker);
        }
        clock.sleep(POLL.min(deadline.saturating_sub(clock.elapsed())));
    }
}

pub fn failure_of(blocker: &Blocker, folder: &str) -> Failure {
    match blocker {
        Blocker::Space { free_gb, need_gb } => {
            let mut failure = Failure::new(contract::BUSY, "busy", words::write_refused());
            failure.retry_after_ms = Some(disk::RETRY_AFTER_MS);
            failure.human = Some(words::write_refused_detail(
                &free_gb.to_string(),
                folder,
                &need_gb.to_string(),
            ));
            failure
        }
        Blocker::Folders { count, cap } => {
            let mut failure = Failure::new(contract::BUSY, "busy", words::folders_refused());
            failure.retry_after_ms = Some(disk::RETRY_AFTER_MS);
            failure.human = Some(words::folders_refused_detail(
                &count.to_string(),
                &cap.to_string(),
            ));
            failure
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
    pub pid: u32,
    pub tool: String,
    pub folder: String,
    pub free_gb: Option<u64>,
    pub need_gb: Option<u64>,
    pub count: Option<u64>,
    pub cap: Option<u64>,
}

impl Waiting {
    pub fn of(pid: u32, tool: &str, folder: &str, blocker: &Blocker) -> Waiting {
        let (free_gb, need_gb, count, cap) = match blocker {
            Blocker::Space { free_gb, need_gb } => (Some(*free_gb), Some(*need_gb), None, None),
            Blocker::Folders { count, cap } => (None, None, Some(*count as u64), Some(*cap as u64)),
        };
        Waiting {
            pid,
            tool: tool.to_string(),
            folder: folder.to_string(),
            free_gb,
            need_gb,
            count,
            cap,
        }
    }

    pub fn text(&self) -> String {
        match (self.free_gb, self.need_gb, self.count, self.cap) {
            (Some(free), Some(need), _, _) => {
                words::waiting_space(&free.to_string(), &need.to_string())
            }
            (_, _, Some(count), Some(cap)) => {
                words::waiting_folders(&count.to_string(), &cap.to_string())
            }
            _ => String::new(),
        }
    }

    pub fn row(&self) -> Value {
        json!({
            "session": null,
            "tool": self.tool,
            "model": null,
            "folder": self.folder,
            "description": self.text(),
            "state": STATE,
            "review": null,
            "freeGb": self.free_gb,
            "needGb": self.need_gb,
            "buildFolders": self.count,
            "maxBuildFolders": self.cap,
        })
    }
}

fn file_of(data_dir: &Path, pid: u32) -> PathBuf {
    data_dir.join(WAITS).join(format!("{pid}.json"))
}

pub fn post(data_dir: &Path, waiting: &Waiting) -> bool {
    let path = file_of(data_dir, waiting.pid);
    let Some(parent) = path.parent() else {
        return false;
    };
    notchling_platform::files::ensure_private_dir(parent).is_ok()
        && serde_json::to_vec(waiting)
            .ok()
            .is_some_and(|bytes| notchling_platform::files::write_private(&path, &bytes).is_ok())
}

pub fn withdraw(data_dir: &Path, pid: u32) {
    let _ = std::fs::remove_file(file_of(data_dir, pid));
}

pub fn read_all(data_dir: &Path, alive: &dyn Fn(u32) -> bool) -> Vec<Waiting> {
    let Ok(entries) = std::fs::read_dir(data_dir.join(WAITS)) else {
        return Vec::new();
    };
    let mut found: Vec<Waiting> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let bytes = std::fs::read(e.path()).ok()?;
            let waiting = serde_json::from_slice::<Waiting>(&bytes).ok()?;
            if alive(waiting.pid) {
                Some(waiting)
            } else {
                let _ = std::fs::remove_file(e.path());
                None
            }
        })
        .collect();
    found.sort_by_key(|w| w.pid);
    found
}

struct Posted<'a> {
    data_dir: &'a Path,
    pid: u32,
}

impl Drop for Posted<'_> {
    fn drop(&mut self) {
        withdraw(self.data_dir, self.pid);
    }
}

pub fn hold(
    args: &[String],
    cwd: &Path,
    home: &Path,
    data_dir: &Path,
    gate: &Gate,
    clock: &dyn Clock,
) -> Option<Failure> {
    let parsed = options::parse(args, cwd, Some(home)).ok()?;
    if !parsed.options.write {
        return None;
    }
    let folder = parsed.options.folder.clone();
    let tool = args.first().cloned().unwrap_or_default();
    let pid = std::process::id();
    let _posted = Posted { data_dir, pid };
    let mut told = false;
    let result = wait_for_room(
        gate,
        Path::new(&folder),
        parsed.disk_wait,
        clock,
        &mut |blocker| {
            post(data_dir, &Waiting::of(pid, &tool, &folder, blocker));
            if !told {
                told = true;
                let _ = writeln!(std::io::stderr(), "{}", blocker.text());
            }
        },
        &mut || withdraw(data_dir, pid),
    );
    match result {
        Ok(()) => {
            gate.claim(Path::new(&folder), pid);
            None
        }
        Err(blocker) => Some(failure_of(&blocker, &folder)),
    }
}

pub fn hold_in_daemon_data(
    args: &[String],
    cwd: &Path,
    home: &Path,
    data_dir: &Path,
) -> Option<Failure> {
    let settings = data_dir.join("settings.json");
    let root = build_target::shared_root();
    let gate = Gate {
        data_dir,
        settings_file: &settings,
        probe: &disk::Statvfs,
        merged: &folders::GitMerged,
        procs: &folders::SystemProcs,
        root: &root,
    };
    hold(args, cwd, home, data_dir, &gate, &SystemClock::start())
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
