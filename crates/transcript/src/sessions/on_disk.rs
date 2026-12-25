use super::agent::{Agent, AgentGroup, AgentTarget};
use super::fresh::{running_sessions, session_runs, Process};
use super::jobs::{agent_from_job, pid_of, rank, read_jobs, read_json, read_sessions};
use super::lanes::{config_dirs, Roots};
use super::monitor::{Monitor, Probes};
use crate::transcript::locate::find_transcript;
use crate::transcript::util::modified_secs;
use serde_json::Value;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io;
use std::path::{Path, PathBuf};

const EVERY_AGE_MS: i64 = i64::MAX / 4;
const ENDED: [&str; 5] = ["stopped", "done", "failed", "error", "exited"];

pub fn agents_on_disk(roots: &Roots, process: &dyn Fn(u32) -> Process) -> Vec<Agent> {
    let running = running_pids(roots, process);
    let probes = Probes {
        is_alive: &|pid| running.contains(&pid),
        host_app: &|_| None,
    };
    let mut monitor = Monitor::default();
    monitor.completed_window_ms = EVERY_AGE_MS;
    let mut rows = monitor.poll(roots, &probes, 0);
    for row in &mut rows {
        if matches!(row.target, AgentTarget::Job(_)) && row.transcript_path.is_none() {
            let dir = row
                .config_dir
                .as_deref()
                .map_or_else(|| roots.main_dir.clone(), PathBuf::from);
            row.transcript_path = conversation_file(&dir, row);
        }
    }
    rows
}

fn running_pids(roots: &Roots, process: &dyn Fn(u32) -> Process) -> HashSet<u32> {
    config_dirs(roots)
        .iter()
        .flat_map(|config| read_sessions(&config.dir, &|_| true))
        .filter(|session| session_runs(session, process))
        .filter_map(|session| pid_of(&session))
        .collect()
}

fn conversation_file(dir: &Path, row: &Agent) -> Option<String> {
    let projects = dir.join("projects").to_string_lossy().into_owned();
    [row.resume_session_id.as_deref(), Some(row.id.as_str())]
        .into_iter()
        .flatten()
        .filter(|id| !id.is_empty())
        .find_map(|id| find_transcript(&projects, id, &row.cwd))
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaneJob {
    pub id: String,
    pub state: Option<Value>,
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

pub fn live_jobs(dir: &Path, process: &dyn Fn(u32) -> Process) -> BTreeSet<String> {
    running_sessions(dir, process)
        .iter()
        .flat_map(|session| ["jobId", "parkedJobId"].map(|key| session.get(key).cloned()))
        .flatten()
        .filter_map(|id| id.as_str().map(str::to_string))
        .collect()
}

fn unfinished(dir: &Path, id: &str, state: &Value) -> bool {
    let word = state.get("state").and_then(Value::as_str);
    if word.is_some_and(|word| ENDED.contains(&word)) {
        return false;
    }
    let row = agent_from_job(state, id, None, &modified_secs);
    row.group != AgentGroup::Completed
        && (row.command.is_some()
            || row.transcript_path.is_some()
            || conversation_file(dir, &row).is_some())
}

fn session_of(state: &Value) -> Option<&str> {
    state
        .get("sessionId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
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
    found.extend(live_jobs(base, process).into_iter().map(|id| (id, true)));
    let elsewhere: OnceCell<Vec<(String, Value)>> = OnceCell::new();
    let went_on = |id: &str, state: &Value| {
        elsewhere
            .get_or_init(|| {
                let dirs = others.iter().filter(|dir| *dir != base);
                dirs.flat_map(|dir| read_jobs(dir)).collect()
            })
            .iter()
            .any(|(other_id, other)| {
                let same = other_id == id
                    || session_of(state).is_some_and(|mine| session_of(other) == Some(mine));
                same && rank(other) > rank(state)
            })
    };
    Ok(found
        .into_iter()
        .map(|(id, live)| {
            let state = read_json(&base.join("jobs").join(&id).join("state.json"));
            let going = live
                || state
                    .as_ref()
                    .is_some_and(|state| unfinished(base, &id, state) && !went_on(&id, state));
            LaneJob {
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
