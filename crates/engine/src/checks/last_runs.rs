use super::config::sha256_hex;
use super::runner::{RunResult, Verdict};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const DIR: &str = "checks/runs";
pub const MAX_SETS: usize = 32;
pub const MAX_BYTES: u64 = 64 * 1024;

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

    fn read(&self, project: &str) -> ProjectRuns {
        let path = self.file_for(project);
        let small = std::fs::metadata(&path).is_ok_and(|m| m.len() <= MAX_BYTES);
        let runs: Option<ProjectRuns> = small
            .then(|| std::fs::read(&path).ok())
            .flatten()
            .and_then(|b| serde_json::from_slice(&b).ok());
        match runs {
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
        let mut runs = self.read(project);
        runs.sets.insert(set.to_string(), run);
        while runs.sets.len() > MAX_SETS {
            let oldest = runs
                .sets
                .iter()
                .min_by(|a, b| a.1.at.cmp(&b.1.at))
                .map(|(k, _)| k.clone());
            match oldest {
                Some(k) => runs.sets.remove(&k),
                None => break,
            };
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let path = self.file_for(project);
        let text = serde_json::to_vec_pretty(&runs).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
#[path = "last_runs_tests.rs"]
mod last_runs_tests;
