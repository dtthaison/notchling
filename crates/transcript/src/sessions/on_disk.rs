use super::agent::{Agent, AgentTarget};
use super::jobs::{rank, read_json, read_sessions};
use super::lanes::Roots;
use super::monitor::{Monitor, Probes};
use crate::transcript::locate::find_transcript;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

const EVERY_AGE_MS: i64 = i64::MAX / 4;
const ENDED: [&str; 5] = ["stopped", "done", "failed", "error", "exited"];

pub fn agents_on_disk(roots: &Roots, probes: &Probes) -> Vec<Agent> {
    let mut monitor = Monitor::default();
    monitor.completed_window_ms = EVERY_AGE_MS;
    let mut rows = monitor.poll(roots, probes, 0);
    for row in &mut rows {
        if matches!(row.target, AgentTarget::Job(_)) && row.transcript_path.is_none() {
            row.transcript_path = conversation_file(roots, row);
        }
    }
    rows
}

fn conversation_file(roots: &Roots, row: &Agent) -> Option<String> {
    let dir = row
        .config_dir
        .as_deref()
        .map_or_else(|| roots.main_dir.clone(), PathBuf::from);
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

fn state_file(dir: &Path, id: &str) -> PathBuf {
    dir.join("jobs").join(id).join("state.json")
}

pub fn lane_jobs(
    lane_path: &str,
    others: &[PathBuf],
    alive: &dyn Fn(u32) -> bool,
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
    for session in read_sessions(base, alive) {
        for key in ["jobId", "parkedJobId"] {
            if let Some(id) = session.get(key).and_then(Value::as_str) {
                found.insert(id.to_string(), true);
            }
        }
    }
    Ok(found
        .into_iter()
        .map(|(id, live)| {
            let file = state_file(base, &id);
            let state = read_json(&file);
            let going = live
                || match &state {
                    Some(state) => {
                        let word = state.get("state").and_then(Value::as_str);
                        !word.is_some_and(|word| ENDED.contains(&word))
                            && !others.iter().filter(|dir| *dir != base).any(|dir| {
                                read_json(&state_file(dir, &id))
                                    .is_some_and(|other| rank(&other) > rank(state))
                            })
                    }
                    None => file.exists(),
                };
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
