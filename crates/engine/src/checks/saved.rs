use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE: &str = "checks/saved.json";
pub const MIN_HISTORY: usize = 3;
pub const MAX_SAMPLES: usize = 200;
pub const MAX_PROJECTS: usize = 2_000;
pub const WEEK_MS: i64 = 7 * 86_400_000;
pub const METHOD: &str = "median tokens of a fix-after-CI-failure turn in this project, minus the tokens of each gate fix turn, summed over the last 7 days";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    pub at_ms: i64,
    pub tokens: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    #[serde(default)]
    pub ci_fixes: Vec<Sample>,
    #[serde(default)]
    pub gate_fixes: Vec<Sample>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Estimate {
    pub tokens: u64,
    pub fixes: usize,
    pub baseline: u64,
    pub estimate: bool,
    pub method: &'static str,
}

pub fn median(values: &[u64]) -> Option<u64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let mid = sorted.len() / 2;
    Some(if sorted.len().is_multiple_of(2) {
        (sorted[mid - 1] + sorted[mid]) / 2
    } else {
        sorted[mid]
    })
}

pub fn estimate(history: &History, now_ms: i64) -> Option<Estimate> {
    if history.ci_fixes.len() < MIN_HISTORY {
        return None;
    }
    let baseline = median(
        &history
            .ci_fixes
            .iter()
            .map(|s| s.tokens)
            .collect::<Vec<_>>(),
    )?;
    let recent: Vec<&Sample> = history
        .gate_fixes
        .iter()
        .filter(|s| s.at_ms <= now_ms && now_ms - s.at_ms < WEEK_MS)
        .collect();
    if recent.is_empty() {
        return None;
    }
    let tokens = recent
        .iter()
        .map(|s| baseline.saturating_sub(s.tokens))
        .sum();
    Some(Estimate {
        tokens,
        fixes: recent.len(),
        baseline,
        estimate: true,
        method: METHOD,
    })
}

pub fn short(tokens: u64) -> String {
    match tokens {
        0..=999 => tokens.to_string(),
        1_000..=999_999 => format!("{}k", tokens / 1_000),
        _ => format!("{:.1}M", tokens as f64 / 1_000_000.0),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    CiFix,
    GateFix,
}

pub struct SavedStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl SavedStore {
    pub fn new(data_dir: &Path) -> SavedStore {
        SavedStore {
            path: data_dir.join(FILE),
            lock: Mutex::new(()),
        }
    }

    fn read(&self) -> BTreeMap<String, History> {
        std::fs::read(&self.path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn history(&self, project: &str) -> History {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.read().remove(project).unwrap_or_default()
    }

    pub fn record(&self, project: &str, kind: Kind, sample: Sample) -> Result<(), String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read();
        if !rows.contains_key(project) && rows.len() >= MAX_PROJECTS {
            return Err("too many projects with saved-token history".to_string());
        }
        let history = rows.entry(project.to_string()).or_default();
        let list = match kind {
            Kind::CiFix => &mut history.ci_fixes,
            Kind::GateFix => &mut history.gate_fixes,
        };
        list.push(sample);
        if list.len() > MAX_SAMPLES {
            let cut = list.len() - MAX_SAMPLES;
            list.drain(..cut);
        }
        let dir = self
            .path
            .parent()
            .ok_or_else(|| "no folder for saved tokens".to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(&rows).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
#[path = "saved_tests.rs"]
mod saved_tests;
