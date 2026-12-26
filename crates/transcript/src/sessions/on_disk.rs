use super::agent::{Agent, AgentGroup, AgentTarget};
use super::fresh::{running_sessions, Process};
use super::jobs::{agent_from_job, rank, read_jobs, read_json};
use super::lanes::Roots;
use super::monitor::Monitor;
use crate::transcript::locate::find_transcript;
use crate::transcript::util::modified_secs;
use serde_json::Value;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

const EVERY_AGE_MS: i64 = i64::MAX / 4;
const ENDED: [&str; 5] = ["stopped", "done", "failed", "error", "exited"];

pub fn agents_on_disk(roots: &Roots, process: &dyn Fn(u32) -> Process) -> Vec<Agent> {
    let mut monitor = Monitor::default();
    monitor.completed_window_ms = EVERY_AGE_MS;
    let running = |dir: &Path| running_sessions(dir, process);
    let mut rows = monitor.poll_sessions(roots, &running, &|_| None, 0);
    for row in &mut rows {
        if matches!(row.target, AgentTarget::Job(_)) && row.transcript_path.is_none() {
            let dir = row
                .config_dir
                .as_deref()
                .map_or_else(|| roots.main_dir.clone(), PathBuf::from);
            row.transcript_path =
                conversation_file(&dir, std::slice::from_ref(&roots.main_dir), row);
        }
    }
    rows
}

fn conversation_file(dir: &Path, others: &[PathBuf], row: &Agent) -> Option<String> {
    let ids = [row.resume_session_id.as_deref(), Some(row.id.as_str())];
    std::iter::once(dir)
        .chain(others.iter().map(PathBuf::as_path))
        .map(|dir| dir.join("projects").to_string_lossy().into_owned())
        .find_map(|projects| {
            ids.into_iter()
                .flatten()
                .filter(|id| !id.is_empty())
                .find_map(|id| find_transcript(&projects, id, &row.cwd))
        })
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaneJob {
    pub id: String,
    pub state: Option<Value>,
    pub runs: bool,
    pub live: bool,
    pub going: bool,
}

impl LaneJob {
    pub fn name(&self) -> &str {
        self.state
            .as_ref()
            .and_then(|state| state.get("name"))
            .and_then(Value::as_str)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or(&self.id)
    }
}

fn jobs_named(sessions: &[Value], keys: &[&str]) -> BTreeSet<String> {
    sessions
        .iter()
        .flat_map(|session| keys.iter().filter_map(|key| session.get(*key)))
        .filter_map(|id| id.as_str().map(str::to_string))
        .collect()
}

pub fn live_jobs(dir: &Path, process: &dyn Fn(u32) -> Process) -> BTreeSet<String> {
    jobs_named(&running_sessions(dir, process), &["jobId", "parkedJobId"])
}

pub fn terminal_runs(dir: &Path, process: &dyn Fn(u32) -> Process) -> bool {
    running_sessions(dir, process)
        .iter()
        .any(|session| session.get("jobId").and_then(Value::as_str).is_none())
}

fn unfinished(dir: &Path, others: &[PathBuf], id: &str, state: &Value) -> bool {
    let word = state.get("state").and_then(Value::as_str);
    if word.is_some_and(|word| ENDED.contains(&word)) {
        return false;
    }
    let row = agent_from_job(state, id, None, &modified_secs);
    row.group != AgentGroup::Completed
        && (row.command.is_some()
            || row.transcript_path.is_some()
            || conversation_file(dir, others, &row).is_some())
}

fn session_of(state: &Value) -> Option<&str> {
    state
        .get("sessionId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
}

pub fn same_session(a: &Value, b: &Value) -> bool {
    session_of(a).is_some_and(|id| session_of(b) == Some(id))
}

pub fn lane_jobs(
    lane_path: &str,
    others: &[PathBuf],
    process: &dyn Fn(u32) -> Process,
) -> io::Result<Vec<LaneJob>> {
    let base = Path::new(lane_path);
    let mut found: BTreeMap<String, bool> = BTreeMap::new();
    match std::fs::read_dir(base.join("jobs")) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry?;
                if entry.file_type()?.is_dir() {
                    let id = entry.file_name().to_string_lossy().into_owned();
                    found.insert(id, false);
                }
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let sessions = running_sessions(base, process);
    let running = jobs_named(&sessions, &["jobId"]);
    let live = jobs_named(&sessions, &["jobId", "parkedJobId"]);
    found.extend(live.into_iter().map(|id| (id, true)));
    let elsewhere: OnceCell<Vec<(String, Value)>> = OnceCell::new();
    let went_on = |id: &str, state: &Value| {
        elsewhere
            .get_or_init(|| {
                let dirs = others.iter().filter(|dir| *dir != base);
                dirs.flat_map(|dir| read_jobs(dir)).collect()
            })
            .iter()
            .any(|(other_id, other)| {
                (other_id == id || same_session(state, other)) && rank(other) > rank(state)
            })
    };
    Ok(found
        .into_iter()
        .map(|(id, live)| {
            let state = read_json(&base.join("jobs").join(&id).join("state.json"));
            let going = live
                || state.as_ref().is_some_and(|state| {
                    unfinished(base, others, &id, state) && !went_on(&id, state)
                });
            LaneJob {
                runs: running.contains(&id),
                id,
                state,
                live,
                going,
            }
        })
        .collect())
}

#[cfg(test)]
#[path = "on_disk_tests.rs"]
mod tests;
