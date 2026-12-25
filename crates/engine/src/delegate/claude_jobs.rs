use crate::sessions::fresh::{running_sessions, Process};
use crate::sessions::jobs::pid_of;
use crate::sessions::lane_jobs;
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE_NAME: &str = "delegate-claude-jobs.json";
pub const MARGIN_SECS: f64 = 300.0;
pub const JOB_VARIABLE: &str = "NOTCHLING_DELEGATE_JOB";
pub const FORMAT: u32 = 2;

static WRITE: Mutex<()> = Mutex::new(());

pub trait Pids: Send + Sync {
    fn start_of(&self, pid: u32) -> Option<u64>;
    fn process(&self, pid: u32) -> Process {
        match self.start_of(pid) {
            Some(_) => Process::Ours {
                started_ms: None,
                ticks: None,
            },
            None => Process::Gone,
        }
    }
    fn group_alive(&self, pgid: u32) -> bool;
    fn parent_of(&self, pid: u32) -> Option<u32>;
    fn scan(&self) -> Option<Vec<Seen>>;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub pid: u32,
    pub config_dir: Option<String>,
    pub job: Option<String>,
    pub unreadable: bool,
}

impl Seen {
    pub fn unreadable(pid: u32) -> Seen {
        Seen {
            pid,
            unreadable: true,
            ..Seen::default()
        }
    }

    pub fn from_env<S: AsRef<str>>(pid: u32, entries: impl IntoIterator<Item = S>) -> Seen {
        let mut seen = Seen {
            pid,
            ..Seen::default()
        };
        for entry in entries {
            let Some((key, value)) = entry.as_ref().split_once('=') else {
                continue;
            };
            if key == crate::lanes::VARIABLE {
                seen.config_dir = Some(value.to_string());
            } else if key == JOB_VARIABLE {
                seen.job = Some(value.to_string());
            }
        }
        seen
    }

    pub fn matters(&self) -> bool {
        self.config_dir.is_some() || self.job.is_some() || self.unreadable
    }
}

fn plain_dir(dir: &str) -> &str {
    dir.trim().trim_end_matches('/')
}

fn last_part(dir: &str) -> Option<&str> {
    Path::new(dir).file_name().and_then(|n| n.to_str())
}

#[cfg(unix)]
fn identity(path: &str) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn identity(_path: &str) -> Option<(u64, u64)> {
    None
}

fn canonical(path: &str) -> String {
    let full = std::fs::canonicalize(path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string());
    let full = plain_dir(&full).to_string();
    if cfg!(target_os = "macos") {
        full.to_lowercase()
    } else {
        full
    }
}

pub fn same_dir(value: &str, lane: &str) -> bool {
    let (value, lane) = (plain_dir(value), plain_dir(lane));
    if value.is_empty() || lane.is_empty() {
        return false;
    }
    if !Path::new(value).is_absolute() {
        return last_part(value).is_some() && last_part(value) == last_part(lane);
    }
    match (identity(value), identity(lane)) {
        (Some(a), Some(b)) => a == b,
        _ => canonical(value) == canonical(lane),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    Pid(u32),
    Unknown,
}

impl Holder {
    pub fn pid(self) -> Option<u32> {
        match self {
            Holder::Pid(pid) => Some(pid),
            Holder::Unknown => None,
        }
    }
}

pub struct Scan<'a> {
    pids: &'a dyn Pids,
    seen: OnceCell<Option<Vec<Seen>>>,
}

impl<'a> Scan<'a> {
    pub fn new(pids: &'a dyn Pids) -> Scan<'a> {
        Scan {
            pids,
            seen: OnceCell::new(),
        }
    }

    pub fn pids(&self) -> &dyn Pids {
        self.pids
    }

    fn seen(&self) -> Option<&[Seen]> {
        self.seen.get_or_init(|| self.pids.scan()).as_deref()
    }

    pub fn complete(&self) -> bool {
        self.seen().is_some()
    }

    pub fn cut(&self) -> bool {
        matches!(self.seen.get(), Some(None))
    }

    pub fn marks(&self, job: &str) -> bool {
        if job.is_empty() {
            return false;
        }
        match self.seen() {
            Some(seen) => seen.iter().any(|s| s.job.as_deref() == Some(job)),
            None => true,
        }
    }

    pub fn holder(&self, dir: &str) -> Option<Holder> {
        if plain_dir(dir).is_empty() {
            return None;
        }
        let Some(seen) = self.seen() else {
            return Some(Holder::Unknown);
        };
        seen.iter()
            .find(|s| s.config_dir.as_deref().is_some_and(|d| same_dir(d, dir)))
            .or_else(|| seen.iter().find(|s| s.unreadable))
            .map(|s| Holder::Pid(s.pid))
    }

    pub fn uses(&self, dir: &str) -> bool {
        self.holder(dir).is_some()
    }
}

pub fn lane_holder(scan: &Scan, path: &str) -> Option<Holder> {
    let dir = plain_dir(path);
    if dir.is_empty() {
        return None;
    }
    let process = |pid: u32| scan.pids().process(pid);
    match running_sessions(Path::new(dir), &process).first() {
        Some(session) => Some(pid_of(session).map_or(Holder::Unknown, Holder::Pid)),
        None => scan.holder(dir).or_else(|| {
            let jobs = lane_jobs(dir, &[], &process);
            let holds = jobs.map_or(true, |jobs| jobs.iter().any(|job| job.going));
            holds.then_some(Holder::Unknown)
        }),
    }
}

pub fn lane_in_use(scan: &Scan, path: &str) -> bool {
    lane_holder(scan, path).is_some()
}

pub const ADOPT_SLACK_SECS: f64 = 60.0;

pub fn lane_predates(path: &str, started: f64) -> bool {
    let Ok(meta) = std::fs::metadata(plain_dir(path)) else {
        return false;
    };
    let Ok(made) = meta.created().or_else(|_| meta.modified()) else {
        return false;
    };
    let Ok(since) = made.duration_since(std::time::UNIX_EPOCH) else {
        return true;
    };
    since.as_secs_f64() <= started + ADOPT_SLACK_SECS
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Proc {
    pub pid: u32,
    #[serde(default)]
    pub start: Option<u64>,
}

impl Proc {
    pub fn of(pids: &dyn Pids, pid: u32) -> Proc {
        Proc {
            pid,
            start: pids.start_of(pid),
        }
    }

    fn same(&self, now: Option<u64>) -> Option<bool> {
        let now = now?;
        Some(self.start.is_none_or(|start| start == now))
    }

    pub fn alive(&self, pids: &dyn Pids) -> bool {
        self.same(pids.start_of(self.pid)).unwrap_or(false)
    }

    pub fn group_alive(&self, pids: &dyn Pids) -> bool {
        match self.same(pids.start_of(self.pid)) {
            Some(same) => same,
            None => pids.group_alive(self.pid),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    pub account: String,
    pub email: String,
    pub lane: Option<String>,
    pub started: f64,
    pub deadline: f64,
    #[serde(default)]
    pub cli: Option<Proc>,
    #[serde(default)]
    pub child: Option<Proc>,
    #[serde(default)]
    pub finished: bool,
    #[serde(default)]
    pub opened: bool,
    #[serde(default)]
    pub format: u32,
}

impl Job {
    pub fn live(&self, pids: &dyn Pids) -> bool {
        self.live_in(&Scan::new(pids))
    }

    pub fn live_in(&self, scan: &Scan) -> bool {
        let pids = scan.pids();
        let cli = !self.finished && self.cli.is_some_and(|p| p.alive(pids));
        if cli {
            return true;
        }
        match self.child {
            Some(child) => child.group_alive(pids),
            None => scan.marks(&self.id),
        }
    }

    pub fn ended(&self, now: f64, pids: &dyn Pids) -> bool {
        self.ended_in(now, &Scan::new(pids))
    }

    pub fn ended_in(&self, now: f64, scan: &Scan) -> bool {
        let over = self.child.is_some() || self.finished || now > self.deadline + MARGIN_SECS;
        over && !self.live_in(scan)
    }

    pub fn legacy_owner(&self) -> Option<&str> {
        (self.format < FORMAT && self.opened)
            .then_some(self.lane.as_deref())
            .flatten()
    }

    pub fn from_caller(&self, pid: Option<u32>) -> bool {
        match self.cli {
            Some(cli) => pid == Some(cli.pid),
            None => true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub close: Vec<(String, Vec<String>)>,
    pub drop: Vec<String>,
}

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE_NAME)
}

pub fn new_id() -> Option<String> {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0u8; 16];
    SystemRandom::new().fill(&mut bytes).ok()?;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Some(format!("dj-{hex}"))
}

pub fn load(file: &Path) -> Vec<Job> {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn try_load(file: &Path) -> std::io::Result<Vec<Job>> {
    match std::fs::read(file) {
        Ok(text) => serde_json::from_slice(&text).map_err(std::io::Error::other),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

fn save(file: &Path, jobs: &[Job]) -> std::io::Result<()> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string(jobs).map_err(std::io::Error::other)?;
    let temp = file.with_extension("json.tmp");
    std::fs::write(&temp, text)?;
    std::fs::rename(&temp, file)
}

fn guard() -> std::sync::MutexGuard<'static, ()> {
    WRITE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn begin(file: &Path, job: Job) -> std::io::Result<()> {
    let _guard = guard();
    let mut jobs = load(file);
    jobs.push(job);
    save(file, &jobs)
}

pub fn change(file: &Path, id: &str, edit: impl FnOnce(&mut Job)) -> std::io::Result<Option<Job>> {
    let _guard = guard();
    let mut jobs = load(file);
    let Some(job) = jobs.iter_mut().find(|j| j.id == id) else {
        return Ok(None);
    };
    edit(job);
    let changed = job.clone();
    save(file, &jobs)?;
    Ok(Some(changed))
}

pub fn remove(file: &Path, ids: &[String]) -> std::io::Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let _guard = guard();
    let mut jobs = load(file);
    let before = jobs.len();
    jobs.retain(|j| !ids.contains(&j.id));
    if jobs.len() == before {
        return Ok(());
    }
    save(file, &jobs)
}

pub fn plan(jobs: &[Job], temporary: &[String], now: f64, pids: &dyn Pids) -> Plan {
    plan_in(jobs, temporary, now, &Scan::new(pids))
}

pub fn plan_in(jobs: &[Job], temporary: &[String], now: f64, scan: &Scan) -> Plan {
    let mut plan = Plan::default();
    for lane in temporary {
        let on: Vec<&Job> = jobs
            .iter()
            .filter(|j| j.lane.as_ref() == Some(lane))
            .collect();
        if on.iter().all(|j| j.ended_in(now, scan)) {
            let ids = on.iter().map(|j| j.id.clone()).collect();
            plan.close.push((lane.clone(), ids));
        }
    }
    for job in jobs {
        let temp = job.lane.as_ref().is_some_and(|l| temporary.contains(l));
        if !temp && job.ended_in(now, scan) {
            plan.drop.push(job.id.clone());
        }
    }
    plan
}

pub fn main_login_busy(file: &Path, now: f64, pids: &dyn Pids) -> bool {
    let scan = Scan::new(pids);
    load(file)
        .iter()
        .any(|j| j.lane.is_none() && !j.ended_in(now, &scan))
}

#[cfg(test)]
#[path = "claude_jobs_tests.rs"]
mod tests;
