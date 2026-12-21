use super::config::sha256_hex;
use super::runner::{RunResult, Verdict};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const DIR: &str = "checks/runs";
pub const MAX_SETS: usize = 32;
pub const MAX_BYTES: u64 = 64 * 1024;
pub const READ_LIMIT: u64 = 1024 * 1024;
pub const MAX_STEPS: usize = 200;
pub const MAX_ID: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepRun {
    pub id: String,
    pub verdict: String,
    pub ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastRun {
    pub at: String,
    pub hash: String,
    pub verdict: String,
    pub ms: u64,
    pub sandboxed: bool,
    pub steps: Vec<StepRun>,
}

fn verdict_name(v: Verdict) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

impl LastRun {
    pub fn of(at: &str, hash: &str, result: &RunResult) -> LastRun {
        LastRun {
            at: at.to_string(),
            hash: hash.to_string(),
            verdict: verdict_name(result.verdict),
            ms: result.ms,
            sandboxed: result.sandboxed,
            steps: result
                .steps
                .iter()
                .map(|s| StepRun {
                    id: s.id.clone(),
                    verdict: verdict_name(s.verdict),
                    ms: s.ms,
                })
                .collect(),
        }
    }
}

fn trimmed(mut run: LastRun) -> LastRun {
    run.steps.truncate(MAX_STEPS);
    for step in &mut run.steps {
        if step.id.len() > MAX_ID {
            let mut end = MAX_ID;
            while !step.id.is_char_boundary(end) {
                end -= 1;
            }
            step.id.truncate(end);
        }
    }
    run
}

fn oldest_other(runs: &ProjectRuns, keep: &str) -> Option<String> {
    runs.sets
        .iter()
        .filter(|(k, _)| k.as_str() != keep)
        .min_by(|a, b| a.1.at.cmp(&b.1.at))
        .map(|(k, _)| k.clone())
}

fn fit(runs: &mut ProjectRuns, keep: &str) -> Result<Vec<u8>, String> {
    loop {
        let text = serde_json::to_vec_pretty(&*runs).map_err(|e| e.to_string())?;
        let over = runs.sets.len() > MAX_SETS || text.len() as u64 > MAX_BYTES;
        if !over {
            return Ok(text);
        }
        if let Some(k) = oldest_other(runs, keep) {
            runs.sets.remove(&k);
            continue;
        }
        match runs.sets.get_mut(keep) {
            Some(run) if !run.steps.is_empty() => {
                let half = run.steps.len() / 2;
                run.steps.truncate(half);
            }
            _ => return Err("the last run is too large to keep".to_string()),
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectRuns {
    project: String,
    sets: BTreeMap<String, LastRun>,
}

pub struct LastRuns {
    dir: PathBuf,
    gate: Mutex<()>,
}

impl LastRuns {
    pub fn new(data_dir: &Path) -> LastRuns {
        LastRuns {
            dir: data_dir.join(DIR),
            gate: Mutex::new(()),
        }
    }

    pub fn file_for(&self, project: &str) -> PathBuf {
        let id = sha256_hex(project.as_bytes());
        self.dir.join(format!("{}.json", &id[..16]))
    }

    fn parsed(&self, project: &str) -> Option<ProjectRuns> {
        let path = self.file_for(project);
        let readable = std::fs::metadata(&path).is_ok_and(|m| m.len() <= READ_LIMIT);
        readable
            .then(|| std::fs::read(&path).ok())
            .flatten()
            .and_then(|b| serde_json::from_slice(&b).ok())
    }

    fn read(&self, project: &str) -> ProjectRuns {
        match self.parsed(project) {
            Some(r) if r.project == project => r,
            _ => ProjectRuns {
                project: project.to_string(),
                sets: BTreeMap::new(),
            },
        }
    }

    pub fn get(&self, project: &str, set: &str) -> Option<LastRun> {
        let _held = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        self.read(project).sets.get(set).cloned()
    }

    pub fn all(&self, project: &str) -> BTreeMap<String, LastRun> {
        let _held = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        self.read(project).sets
    }

    pub fn put(&self, project: &str, set: &str, run: LastRun) -> Result<(), String> {
        let _held = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.file_for(project);
        if path.exists() && self.parsed(project).is_none() {
            std::fs::rename(&path, path.with_extension("json.bad")).map_err(|e| e.to_string())?;
        }
        let mut runs = self.read(project);
        runs.sets.insert(set.to_string(), trimmed(run));
        let text = fit(&mut runs, set)?;
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
#[path = "last_runs_tests.rs"]
mod last_runs_tests;
