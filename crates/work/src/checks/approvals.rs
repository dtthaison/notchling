use super::config;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE: &str = "checks/approvals.json";
pub const MAX_APPROVALS: usize = 2_000;
pub const MAX_CONTENTS: usize = 16;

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

impl Approval {
    fn is_for(&self, project: &str, set: &str) -> bool {
        self.project == project && self.set == set
    }
}

pub fn best_of<'a>(rows: impl Iterator<Item = &'a Approval>, hash: &str) -> Option<&'a Approval> {
    let mut newest = None;
    for row in rows {
        if row.hash == hash {
            return Some(row);
        }
        newest = newest.or(Some(row));
    }
    newest
}

fn take_contents(rows: &mut Vec<Approval>, project: &str, set: &str) -> Vec<Approval> {
    let (held, others) = std::mem::take(rows)
        .into_iter()
        .partition(|a| a.is_for(project, set));
    *rows = others;
    held
}

fn drop_oldest(rows: &mut Vec<Approval>, project: &str, set: &str) {
    let loaded = config::load(Path::new(project));
    let found = loaded.sets.iter().flatten().find(|(s, _)| s.name == set);
    let now = found.map(|(_, hash)| hash);
    let last = |any: bool| {
        rows.iter()
            .rposition(|a| a.is_for(project, set) && (any || Some(&a.hash) != now))
    };
    if let Some(at) = last(false).or_else(|| last(true)) {
        rows.remove(at);
    }
}

fn trim(rows: &mut Vec<Approval>) {
    while rows.len() > MAX_APPROVALS {
        let Some(first) = rows.first().cloned() else {
            return;
        };
        drop_oldest(rows, &first.project, &first.set);
    }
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

    pub fn get(&self, project: &str, set: &str, hash: &str) -> Option<Approval> {
        let rows = self.all();
        best_of(rows.iter().filter(|a| a.is_for(project, set)), hash).cloned()
    }

    pub fn put(&self, approval: Approval) -> Result<(), String> {
        let _held = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read();
        let (project, set) = (approval.project.clone(), approval.set.clone());
        let mut held = take_contents(&mut rows, &project, &set);
        held.retain(|a| a.hash != approval.hash);
        held.insert(0, approval);
        if held.len() > MAX_CONTENTS {
            drop_oldest(&mut held, &project, &set);
        }
        rows.append(&mut held);
        trim(&mut rows);
        self.write(&rows)
    }

    pub fn used(&self, project: &str, set: &str, hash: &str) -> Result<bool, String> {
        let _held = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read();
        let mut held = take_contents(&mut rows, project, set);
        let at = held.iter().position(|a| a.hash == hash);
        let Some(at) = at.filter(|at| *at > 0) else {
            return Ok(false);
        };
        held[..=at].rotate_right(1);
        rows.append(&mut held);
        self.write(&rows).map(|()| true)
    }

    pub fn fold(&self, home_of: &dyn Fn(&str) -> Option<String>) -> Result<usize, String> {
        let homes: HashMap<String, String> = self
            .all()
            .into_iter()
            .map(|a| a.project)
            .collect::<std::collections::HashSet<String>>()
            .into_iter()
            .filter_map(|project| home_of(&project).map(|home| (project, home)))
            .collect();
        if homes.is_empty() {
            return Ok(0);
        }
        let _held = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let (moving, mut rows): (Vec<Approval>, Vec<Approval>) = self
            .read()
            .into_iter()
            .partition(|a| homes.contains_key(&a.project));
        let count = moving.len();
        for mut row in moving {
            if let Some(home) = homes.get(&row.project) {
                row.project.clone_from(home);
            }
            row.from = row.from.filter(|from| *from != row.project);
            let (project, set) = (row.project.clone(), row.set.clone());
            let mut held = take_contents(&mut rows, &project, &set);
            if held.iter().all(|a| a.hash != row.hash) {
                let older = held.iter().position(|a| a.at < row.at);
                held.insert(older.unwrap_or(held.len()), row);
            }
            if held.len() > MAX_CONTENTS {
                drop_oldest(&mut held, &project, &set);
            }
            rows.append(&mut held);
        }
        trim(&mut rows);
        self.write(&rows).map(|()| count)
    }

    pub fn remove(&self, project: &str, set: &str) -> Result<bool, String> {
        let _held = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read();
        let before = rows.len();
        rows.retain(|a| !a.is_for(project, set));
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
