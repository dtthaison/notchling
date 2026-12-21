use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE: &str = "checks/approvals.json";
pub const MAX_APPROVALS: usize = 2_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    pub project: String,
    pub set: String,
    pub hash: String,
    pub by: String,
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

pub struct Approvals {
    path: PathBuf,
    gate: Mutex<()>,
}

impl Approvals {
    pub fn new(data_dir: &Path) -> Approvals {
        Approvals {
            path: data_dir.join(FILE),
            gate: Mutex::new(()),
        }
    }

    fn read(&self) -> Vec<Approval> {
        std::fs::read(&self.path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn all(&self) -> Vec<Approval> {
        let _held = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        self.read()
    }

    pub fn get(&self, project: &str, set: &str) -> Option<Approval> {
        self.all()
            .into_iter()
            .find(|a| a.project == project && a.set == set)
    }

    pub fn put(&self, approval: Approval) -> Result<(), String> {
        let _held = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read();
        rows.retain(|a| !(a.project == approval.project && a.set == approval.set));
        rows.push(approval);
        if rows.len() > MAX_APPROVALS {
            let cut = rows.len() - MAX_APPROVALS;
            rows.drain(..cut);
        }
        self.write(&rows)
    }

    pub fn remove(&self, project: &str, set: &str) -> Result<bool, String> {
        let _held = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read();
        let before = rows.len();
        rows.retain(|a| !(a.project == project && a.set == set));
        if rows.len() == before {
            return Ok(false);
        }
        self.write(&rows).map(|_| true)
    }

    pub fn remove_where<F: Fn(&Approval) -> bool>(&self, drop: F) -> Result<usize, String> {
        let _held = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read();
        let before = rows.len();
        rows.retain(|a| !drop(a));
        let removed = before - rows.len();
        if removed == 0 {
            return Ok(0);
        }
        self.write(&rows).map(|_| removed)
    }

    fn write(&self, rows: &[Approval]) -> Result<(), String> {
        let dir = self
            .path
            .parent()
            .ok_or_else(|| "no folder for approvals".to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(rows).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetState {
    Approved,
    Changed,
    NotApproved,
}

impl SetState {
    pub fn of(approved: Option<&Approval>, hash: &str) -> SetState {
        match approved {
            None => SetState::NotApproved,
            Some(a) if a.hash == hash => SetState::Approved,
            Some(_) => SetState::Changed,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            SetState::Approved => "approved",
            SetState::Changed => "changed",
            SetState::NotApproved => "not_approved",
        }
    }

    pub fn parse(text: &str) -> Option<SetState> {
        match text {
            "approved" => Some(SetState::Approved),
            "changed" => Some(SetState::Changed),
            "not_approved" => Some(SetState::NotApproved),
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "approvals_tests.rs"]
mod approvals_tests;
