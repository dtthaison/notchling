use super::agent::Agent;
use super::iso::parse_iso_ms;
use super::jobs::{agent_from_job, pid_of, rank, read_json, read_sessions, stale_busy, Rank};
use super::lanes::{config_dirs, Roots};
use super::monitor::Probes;
use crate::chrome::status::tasks_in_flight;
use crate::transcript::util::modified_secs;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

fn named(short_id: &str) -> bool {
    !(short_id.is_empty() || short_id.contains(['/', '\\']) || short_id.starts_with('.'))
}

pub fn job_row(roots: &Roots, probes: &Probes, short_id: &str) -> Option<Agent> {
    if !named(short_id) {
        return None;
    }
    let mut best = None;
    for config in config_dirs(roots) {
        let path = config.dir.join("jobs").join(short_id).join("state.json");
        let Some(job) = read_json(&path) else {
            continue;
        };
        let sessions = read_sessions(&config.dir, probes.is_alive);
        let live = sessions
            .iter()
            .find(|s| s.get("jobId").and_then(Value::as_str) == Some(short_id));
        let mut agent = agent_from_job(&job, short_id, live, &modified_secs);
        agent.config_dir = config.lane.as_ref().map(|l| l.path.clone());
        let this = rank(&job);
        if best.as_ref().is_none_or(|(top, _)| this > *top) {
            best = Some((this, agent));
        }
    }
    best.map(|(_, agent)| agent)
}

pub fn job_state(roots: &Roots, short_id: &str) -> Option<String> {
    if !named(short_id) {
        return None;
    }
    let mut found = false;
    let mut best = None;
    for config in config_dirs(roots) {
        let dir = config.dir.join("jobs").join(short_id);
        if !dir.is_dir() {
            continue;
        }
        found = true;
        let Some(job) = read_json(&dir.join("state.json")) else {
            continue;
        };
        let this = rank(&job);
        if best.as_ref().is_none_or(|(top, _)| this > *top) {
            let state = job.get("state").and_then(Value::as_str).unwrap_or("");
            best = Some((this, state.to_string()));
        }
    }
    best.map(|(_, state)| state)
        .or_else(|| found.then(String::new))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    No,
    Unknown,
    Stopped,
    Done,
    Vanished,
}

pub const MID_WRITE_MS: i64 = 10_000;
pub const START_SLACK_MS: i64 = 5_000;
pub const PROC_START_SLACK_MS: i64 = 2_000;
const FORGET_MS: i64 = 600_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Process {
    Gone,
    Other,
    Ours {
        started_ms: Option<i64>,
        ticks: Option<u64>,
    },
}

pub type ProcessOf = fn(u32) -> Process;

pub fn by_pid(pid: u32) -> Process {
    if (Probes::from_proc().is_alive)(pid) {
        Process::Ours {
            started_ms: None,
            ticks: None,
        }
    } else {
        Process::Gone
    }
}

type Stamp = Option<(u64, Option<SystemTime>)>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub path: PathBuf,
    pub stamp: Stamp,
}

impl Mark {
    pub fn of(path: &Path) -> Mark {
        Mark {
            path: path.to_path_buf(),
            stamp: std::fs::metadata(path)
                .ok()
                .map(|meta| (meta.len(), meta.modified().ok())),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopId {
    At(i64),
    File(Mark),
}

pub fn job_stop(roots: &Roots, short_id: &str) -> Option<StopId> {
    if !named(short_id) {
        return None;
    }
    let mut best: Option<(Rank, PathBuf)> = None;
    for config in config_dirs(roots) {
        let path = config.dir.join("jobs").join(short_id).join("state.json");
        let Some(job) = read_json(&path) else {
            continue;
        };
        let this = rank(&job);
        if best.as_ref().is_none_or(|(top, _)| this > *top) {
            best = Some((this, path));
        }
    }
    let (top, path) = best.filter(|(top, _)| !top.live)?;
    Some(match top.updated_ms {
        i64::MIN => StopId::File(Mark::of(&path)),
        at => StopId::At(at),
    })
}

struct Sight {
    stamp: Stamp,
    since_ms: i64,
    last_ms: i64,
}

#[derive(Default)]
pub struct Watch {
    seen: HashMap<PathBuf, Sight>,
}

impl Watch {
    pub fn settled(&mut self, mark: &Mark, now_ms: i64) -> bool {
        self.seen
            .retain(|_, sight| now_ms - sight.last_ms < FORGET_MS);
        match self.seen.get_mut(&mark.path) {
            Some(sight) if sight.stamp == mark.stamp => {
                sight.last_ms = now_ms;
                now_ms - sight.since_ms >= MID_WRITE_MS
            }
            _ => {
                let sight = Sight {
                    stamp: mark.stamp,
                    since_ms: now_ms,
                    last_ms: now_ms,
                };
                self.seen.insert(mark.path.clone(), sight);
                false
            }
        }
    }
}

pub struct Look<'a> {
    pub process: &'a dyn Fn(u32) -> Process,
    pub settled: &'a dyn Fn(&Mark) -> bool,
}

pub(crate) fn session_runs(session: &Value, process: &dyn Fn(u32) -> Process) -> bool {
    let Some(pid) = pid_of(session) else {
        return false;
    };
    let Process::Ours { started_ms, ticks } = process(pid) else {
        return false;
    };
    let token = session
        .get("procStart")
        .and_then(Value::as_str)
        .map(str::trim);
    let counted = token.and_then(|token| token.parse::<u64>().ok());
    let dated = token.and_then(lstart_ms);
    let written = session.get("startedAt").and_then(ms_of);
    let same: Vec<bool> = [
        ticks.zip(counted).map(|(now, then)| now == then),
        started_ms
            .zip(dated)
            .map(|(now, then)| now.abs_diff(then) <= PROC_START_SLACK_MS.unsigned_abs()),
        started_ms
            .zip(written)
            .map(|(began, written)| began <= written.saturating_add(START_SLACK_MS)),
    ]
    .into_iter()
    .flatten()
    .collect();
    same.is_empty() || same.contains(&true)
}

pub fn running_sessions(base: &Path, process: &dyn Fn(u32) -> Process) -> Vec<Value> {
    let mut sessions = read_sessions(base, &|_| true);
    sessions.retain(|session| session_runs(session, process));
    sessions
}

pub fn job_runs(roots: &Roots, process: &dyn Fn(u32) -> Process, short_id: &str) -> bool {
    named(short_id)
        && config_dirs(roots).iter().any(|config| {
            running_sessions(&config.dir, process)
                .iter()
                .any(|s| s.get("jobId").and_then(Value::as_str) == Some(short_id))
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessId {
    pub pid: u32,
    pub start: Option<u64>,
}

impl ProcessId {
    pub fn is_other(self, than: ProcessId) -> bool {
        let starts = self.start.zip(than.start);
        self.pid != than.pid || starts.is_some_and(|(this, that)| this != that)
    }

    pub fn is_surely(self, that: ProcessId) -> bool {
        self.start.is_some() && self == that
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    Runs {
        process: ProcessId,
        since_ms: Option<i64>,
    },
    Unread,
    Gone,
}

impl Holder {
    pub fn queue_since(self) -> Option<i64> {
        match self {
            Holder::Runs { since_ms, .. } => since_ms,
            Holder::Unread => None,
            Holder::Gone => Some(i64::MAX),
        }
    }

    pub fn process(self) -> Option<ProcessId> {
        match self {
            Holder::Runs { process, .. } => Some(process),
            Holder::Unread | Holder::Gone => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub holder: Holder,
    pub status: Option<String>,
}

struct Own {
    process: ProcessId,
    since_ms: Option<i64>,
    dir: PathBuf,
    session: Value,
}

pub fn job_held(roots: &Roots, look: &Look, short_id: &str) -> Held {
    let nothing = |holder| Held {
        holder,
        status: None,
    };
    if !named(short_id) {
        return nothing(Holder::Unread);
    }
    let mut unread = false;
    let mut oldest: Option<Own> = None;
    for config in config_dirs(roots) {
        let Some(files) = session_files(&config.dir) else {
            unread = true;
            continue;
        };
        for path in files {
            let Some(session) = read_json(&path) else {
                unread |= look.holds(&path);
                continue;
            };
            let ours = session.get("jobId").and_then(Value::as_str) == Some(short_id);
            let Some(pid) = pid_of(&session).filter(|_| ours && look.runs(&session)) else {
                continue;
            };
            let (started_ms, ticks) = match (look.process)(pid) {
                Process::Ours { started_ms, ticks } => (started_ms, ticks),
                Process::Gone | Process::Other => (None, None),
            };
            let began = [started_ms, session.get("startedAt").and_then(ms_of)];
            let since_ms = began.into_iter().flatten().min();
            let start = ticks.or_else(|| started_ms.and_then(|ms| u64::try_from(ms).ok()));
            let own = Own {
                process: ProcessId { pid, start },
                since_ms: since_ms.map(|ms| ms.saturating_sub(START_SLACK_MS)),
                dir: config.dir.clone(),
                session,
            };
            let order = |own: &Own| (own.since_ms, own.process.pid);
            if oldest.as_ref().is_none_or(|top| order(&own) < order(top)) {
                oldest = Some(own);
            }
        }
    }
    match oldest {
        Some(own) => Held {
            holder: Holder::Runs {
                process: own.process,
                since_ms: own.since_ms,
            },
            status: status_in(&own.dir, short_id, &own.session),
        },
        None if unread => nothing(Holder::Unread),
        None => nothing(Holder::Gone),
    }
}

pub fn conversation_runs(roots: &Roots, process: &dyn Fn(u32) -> Process, id: &str) -> bool {
    !id.is_empty()
        && config_dirs(roots).iter().any(|config| {
            running_sessions(&config.dir, process)
                .iter()
                .any(|s| s.get("sessionId").and_then(Value::as_str) == Some(id))
        })
}

impl Look<'_> {
    fn runs(&self, session: &Value) -> bool {
        session_runs(session, self.process)
    }

    fn holds(&self, path: &Path) -> bool {
        let mark = Mark::of(path);
        if mark.stamp.is_none() {
            return false;
        }
        let pid = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| stem.parse::<u32>().ok());
        match pid.map(|pid| (self.process)(pid)) {
            Some(Process::Ours { .. }) => true,
            Some(_) => false,
            None => !(self.settled)(&mark),
        }
    }
}

pub fn job_ended(roots: &Roots, look: &Look, short_id: &str) -> Ended {
    if !named(short_id) {
        return Ended::No;
    }
    let configs = config_dirs(roots);
    let mut found = false;
    let mut held = false;
    let mut best: Option<(Rank, String, Vec<String>)> = None;
    for config in &configs {
        let dir = config.dir.join("jobs").join(short_id);
        if !dir.is_dir() {
            continue;
        }
        found = true;
        let path = dir.join("state.json");
        let Some(job) = read_json(&path) else {
            held |= !(look.settled)(&Mark::of(&path));
            continue;
        };
        let this = rank(&job);
        if best.as_ref().is_none_or(|(top, _, _)| this > *top) {
            let state = job.get("state").and_then(Value::as_str).unwrap_or("");
            best = Some((this, state.to_string(), conversations_of(&job)));
        }
    }
    if !found {
        return Ended::No;
    }
    let (state, talks) = best.map_or((None, Vec::new()), |(_, state, talks)| (Some(state), talks));
    let mut live = false;
    let mut elsewhere = false;
    for config in &configs {
        let Some(files) = session_files(&config.dir) else {
            held = true;
            continue;
        };
        for path in files {
            match read_json(&path) {
                Some(session) => {
                    let ours = session.get("jobId").and_then(Value::as_str) == Some(short_id);
                    let talk = session.get("sessionId").and_then(Value::as_str);
                    let same = talk.is_some_and(|id| talks.iter().any(|own| own == id));
                    let runs = (ours || same) && look.runs(&session);
                    live |= ours && runs;
                    elsewhere |= !ours && runs;
                }
                None => held |= look.holds(&path),
            }
        }
    }
    match (state.as_deref(), live, held) {
        (Some("stopped"), true, _) => Ended::Unknown,
        (_, true, _) => Ended::No,
        (None, false, _) => Ended::Unknown,
        (Some("stopped" | "done"), false, true) => Ended::Unknown,
        (Some("stopped"), false, false) => Ended::Stopped,
        (Some("done"), false, false) => Ended::Done,
        (Some(_), false, false) if !elsewhere => Ended::Vanished,
        (Some(_), false, _) => Ended::No,
    }
}

fn conversations_of(job: &Value) -> Vec<String> {
    ["sessionId", "resumeSessionId"]
        .iter()
        .filter_map(|key| job.get(key).and_then(Value::as_str))
        .filter(|id| !id.is_empty())
        .map(String::from)
        .collect()
}

fn session_files(base: &Path) -> Option<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(base.join("sessions")) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    Some(files)
}

pub(crate) fn lstart_ms(text: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut parts = text.split_whitespace().skip(1);
    let name = parts.next()?;
    let month = MONTHS.iter().position(|m| *m == name)? + 1;
    let day: u32 = parts.next()?.parse().ok()?;
    let clock = parts.next()?;
    let year: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    parse_iso_ms(&format!("{year:04}-{month:02}-{day:02}T{clock}Z"))
}

fn ms_of(at: &Value) -> Option<i64> {
    at.as_i64()
        .or_else(|| at.as_f64().map(|f| f as i64))
        .or_else(|| at.as_str().and_then(parse_iso_ms))
}

fn live_file(
    roots: &Roots,
    alive: &dyn Fn(u32) -> bool,
    short_id: &str,
) -> Option<(PathBuf, Value)> {
    if !named(short_id) {
        return None;
    }
    config_dirs(roots).into_iter().find_map(|config| {
        let live = read_sessions(&config.dir, alive)
            .into_iter()
            .find(|s| s.get("jobId").and_then(Value::as_str) == Some(short_id))?;
        Some((config.dir, live))
    })
}

pub fn job_status(roots: &Roots, probes: &Probes, short_id: &str) -> Option<String> {
    let (dir, live) = live_file(roots, probes.is_alive, short_id)?;
    status_in(&dir, short_id, &live)
}

fn status_in(dir: &Path, short_id: &str, live: &Value) -> Option<String> {
    let status = live.get("status").and_then(Value::as_str)?;
    if status == "busy" {
        let job = read_json(&dir.join("jobs").join(short_id).join("state.json"));
        if job.is_some_and(|j| stale_busy(&j, Some(live))) {
            return Some("idle".to_string());
        }
    }
    Some(status.to_string())
}

pub fn job_process(roots: &Roots, probes: &Probes, short_id: &str) -> Option<(u32, Option<i64>)> {
    let (_, live) = live_file(roots, probes.is_alive, short_id)?;
    let pid = live.get("pid").and_then(|n| {
        n.as_u64()
            .or_else(|| n.as_f64().map(|f| f as u64))
            .and_then(|p| u32::try_from(p).ok())
    })?;
    Some((pid, live.get("startedAt").and_then(ms_of)))
}

pub fn job_tasks(roots: &Roots, probes: &Probes, short_id: &str, state: &Path) -> Option<u32> {
    let tasks = tasks_in_flight(state)?;
    if tasks > 0 && job_process(roots, probes, short_id).is_none() {
        return Some(0);
    }
    Some(tasks)
}

#[cfg(test)]
#[path = "fresh_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "fresh_ended_tests.rs"]
mod ended_tests;

#[cfg(test)]
#[path = "fresh_trailing_tests.rs"]
mod trailing_tests;
