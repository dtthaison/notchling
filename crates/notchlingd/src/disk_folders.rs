use notchling_engine::delegate::build_target;
use notchling_platform::files;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const FOLDER: &str = "build-targets";
const MAX_JOBS: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub pid: u32,
    pub start: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recorded {
    pub target: String,
    pub worktree: String,
    pub branch: Option<String>,
    pub recorded_ms: i64,
    #[serde(default)]
    pub jobs: Vec<Job>,
}

pub trait Procs: Send + Sync {
    fn alive(&self, job: &Job) -> bool;
}

pub struct SystemProcs;

const TELLS_START: bool = cfg!(any(target_os = "macos", target_os = "linux"));

fn same_process(tells_start: bool, now: Option<u64>, job: &Job) -> bool {
    !tells_start || now.is_some_and(|now| Some(now) == job.start)
}

impl Procs for SystemProcs {
    fn alive(&self, job: &Job) -> bool {
        same_process(TELLS_START, crate::process_facts::start_time(job.pid), job)
    }
}

pub trait Merged: Send + Sync {
    fn merged(&self, worktree: &Path, branch: &str) -> bool;
}

pub struct GitMerged;

impl GitMerged {
    fn git(worktree: &Path, args: &[&str]) -> Option<(bool, String)> {
        let out = Command::new("git")
            .arg("-C")
            .arg(worktree)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        Some((
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).trim().to_string(),
        ))
    }

    fn default_branch(worktree: &Path) -> String {
        match Self::git(
            worktree,
            &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
        ) {
            Some((true, name)) if !name.is_empty() => name,
            _ => "origin/main".to_string(),
        }
    }
}

impl Merged for GitMerged {
    fn merged(&self, worktree: &Path, branch: &str) -> bool {
        if !matches!(
            Self::git(worktree, &["status", "--porcelain"]),
            Some((true, changes)) if changes.is_empty()
        ) {
            return false;
        }
        let base = Self::default_branch(worktree);
        if matches!(
            Self::git(worktree, &["merge-base", "--is-ancestor", branch, &base]),
            Some((true, _))
        ) {
            return true;
        }
        let Some((true, merged)) = Self::git(
            worktree,
            &["merge-tree", "--write-tree", "--no-messages", &base, branch],
        ) else {
            return false;
        };
        let tree = merged.lines().next().unwrap_or_default();
        let Some((true, theirs)) = Self::git(worktree, &["rev-parse", &format!("{base}^{{tree}}")])
        else {
            return false;
        };
        !tree.is_empty() && tree == theirs
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Gone,
    Merged,
    Open,
    Running,
    Unknown,
}

impl Why {
    pub fn can_go(self) -> bool {
        matches!(self, Why::Gone | Why::Merged)
    }

    pub fn name(self) -> &'static str {
        match self {
            Why::Gone => "gone",
            Why::Merged => "merged",
            Why::Open => "open",
            Why::Running => "running",
            Why::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub record: Recorded,
    pub size: u64,
    pub why: Why,
}

fn file_of(dir: &Path, target: &str) -> PathBuf {
    let name = Path::new(target)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    dir.join(FOLDER).join(format!("{name}.json"))
}

fn alive_only(jobs: &[Job], procs: &dyn Procs) -> Vec<Job> {
    jobs.iter()
        .filter(|job| procs.alive(job))
        .cloned()
        .collect()
}

pub fn read_all(dir: &Path) -> Vec<Recorded> {
    let Ok(entries) = std::fs::read_dir(dir.join(FOLDER)) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| std::fs::read(e.path()).ok())
        .filter_map(|bytes| serde_json::from_slice::<Recorded>(&bytes).ok())
        .collect()
}

pub fn write(dir: &Path, record: &Recorded) -> bool {
    let path = file_of(dir, &record.target);
    let Some(parent) = path.parent() else {
        return false;
    };
    if files::ensure_private_dir(parent).is_err() {
        return false;
    }
    serde_json::to_vec_pretty(record)
        .ok()
        .is_some_and(|bytes| files::write_private(&path, &bytes).is_ok())
}

pub fn forget(dir: &Path, target: &str) {
    let _ = std::fs::remove_file(file_of(dir, target));
}

pub struct Started<'a> {
    pub target: &'a Path,
    pub worktree: &'a Path,
    pub branch: Option<String>,
    pub now_ms: i64,
    pub pid: u32,
    pub start: Option<u64>,
}

pub fn record(dir: &Path, started: Started, procs: &dyn Procs) -> bool {
    let target = started.target.to_string_lossy().into_owned();
    let before = read_all(dir)
        .into_iter()
        .find(|r| r.target == target)
        .map(|r| alive_only(&r.jobs, procs))
        .unwrap_or_default();
    let mut jobs: Vec<Job> = before
        .into_iter()
        .filter(|j| j.pid != started.pid)
        .collect();
    jobs.push(Job {
        pid: started.pid,
        start: started.start,
    });
    if jobs.len() > MAX_JOBS {
        jobs.drain(..jobs.len() - MAX_JOBS);
    }
    write(
        dir,
        &Recorded {
            target,
            worktree: started.worktree.to_string_lossy().into_owned(),
            branch: started.branch,
            recorded_ms: started.now_ms,
            jobs,
        },
    )
}

pub fn branch_of(worktree: &Path) -> Option<String> {
    let git = worktree.join(".git");
    let head = if git.is_dir() {
        git.join("HEAD")
    } else {
        let pointer = std::fs::read_to_string(&git).ok()?;
        let dir = pointer.trim().strip_prefix("gitdir:")?.trim();
        let dir = Path::new(dir);
        let dir = if dir.is_absolute() {
            dir.to_path_buf()
        } else {
            worktree.join(dir)
        };
        dir.join("HEAD")
    };
    let text = std::fs::read_to_string(head).ok()?;
    text.trim()
        .strip_prefix("ref: refs/heads/")
        .map(str::to_string)
}

pub fn note_start(
    dir: &Path,
    folder: &Path,
    now_ms: i64,
    pid: u32,
    root: &Path,
    procs: &dyn Procs,
) -> bool {
    let folder = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let worktree = build_target::worktree_of(&folder);
    let Some(target) = build_target::dir_in(root, &folder) else {
        return false;
    };
    record(
        dir,
        Started {
            target: &target,
            worktree: &worktree,
            branch: branch_of(&worktree),
            now_ms,
            pid,
            start: crate::process_facts::start_time(pid),
        },
        procs,
    )
}

pub fn used_bytes(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_symlink() {
        return 0;
    }
    #[cfg(unix)]
    let own = {
        use std::os::unix::fs::MetadataExt;
        meta.blocks().saturating_mul(512)
    };
    #[cfg(not(unix))]
    let own = meta.len();
    if !meta.is_dir() {
        return own;
    }
    let Ok(children) = std::fs::read_dir(path) else {
        return own;
    };
    children.filter_map(Result::ok).fold(own, |sum, child| {
        sum.saturating_add(used_bytes(&child.path()))
    })
}

pub fn within(root: &Path, target: &Path) -> bool {
    target.parent() == Some(root) && target.file_name().is_some()
}

pub fn list(dir: &Path, root: &Path, merged: &dyn Merged, procs: &dyn Procs) -> Vec<Entry> {
    let mut found: Vec<Entry> = read_all(dir)
        .into_iter()
        .filter_map(|mut record| {
            let target = PathBuf::from(&record.target);
            if !within(root, &target) {
                return None;
            }
            record.jobs = alive_only(&record.jobs, procs);
            if !target.is_dir() {
                if record.jobs.is_empty() {
                    forget(dir, &record.target);
                }
                return None;
            }
            let why = if !record.jobs.is_empty() {
                Why::Running
            } else if !Path::new(&record.worktree).exists() {
                Why::Gone
            } else {
                match record.branch.as_deref() {
                    None => Why::Unknown,
                    Some(branch) if merged.merged(Path::new(&record.worktree), branch) => {
                        Why::Merged
                    }
                    Some(_) => Why::Open,
                }
            };
            let size = used_bytes(&target);
            Some(Entry { record, size, why })
        })
        .collect();
    found.sort_by(|a, b| {
        (a.record.recorded_ms, &a.record.target).cmp(&(b.record.recorded_ms, &b.record.target))
    });
    found
}

pub fn remove(dir: &Path, root: &Path, entry: &Entry) -> bool {
    let target = Path::new(&entry.record.target);
    if !within(root, target) || !entry.why.can_go() {
        return false;
    }
    let gone = match std::fs::symlink_metadata(target) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(target).is_ok(),
        Ok(_) => false,
        Err(_) => true,
    };
    if gone {
        forget(dir, &entry.record.target);
    }
    gone
}

pub fn size_text(bytes: u64) -> String {
    let tenths = bytes / (crate::disk::GB / 10);
    format!("{}.{}", tenths / 10, tenths % 10)
}

pub fn running_jobs(dir: &Path, procs: &dyn Procs) -> Vec<u32> {
    let mut pids: Vec<u32> = read_all(dir)
        .iter()
        .flat_map(|record| alive_only(&record.jobs, procs))
        .map(|job| job.pid)
        .collect();
    pids.sort_unstable();
    pids.dedup();
    pids
}

#[cfg(test)]
#[path = "disk_folders_tests.rs"]
mod tests;
