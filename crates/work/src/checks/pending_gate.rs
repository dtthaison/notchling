use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE: &str = "checks/pending_gate.json";
pub const MAX_PENDING: usize = 2_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingGate {
    pub sets: BTreeMap<String, String>,
    pub gate: Value,
    #[serde(default)]
    pub hook: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub no_hook: bool,
}

fn is_false(value: &bool) -> bool {
    !value
}

pub struct PendingGates {
    path: PathBuf,
    lock: Mutex<()>,
}

impl PendingGates {
    pub fn new(data_dir: &Path) -> PendingGates {
        PendingGates {
            path: data_dir.join(FILE),
            lock: Mutex::new(()),
        }
    }

    fn read(&self) -> BTreeMap<String, PendingGate> {
        std::fs::read(&self.path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn write(&self, rows: &BTreeMap<String, PendingGate>) -> Result<(), String> {
        let dir = self
            .path
            .parent()
            .ok_or_else(|| "no folder for pending gates".to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(rows).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }

    pub fn get(&self, project: &str) -> Option<PendingGate> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.read().remove(project)
    }

    pub fn put(&self, project: &str, pending: PendingGate) -> Result<(), String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read();
        if !rows.contains_key(project) && rows.len() >= MAX_PENDING {
            return Err("too many projects waiting for a gate".to_string());
        }
        rows.insert(project.to_string(), pending);
        self.write(&rows)
    }

    pub fn remove(&self, project: &str) -> Result<bool, String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read();
        let removed = rows.remove(project).is_some();
        if removed {
            self.write(&rows)?;
        }
        Ok(removed)
    }

    pub fn all(&self) -> BTreeMap<String, PendingGate> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.read()
    }

    pub fn keys(&self) -> Vec<String> {
        self.all().into_keys().collect()
    }
}
