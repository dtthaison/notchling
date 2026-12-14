use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE: &str = "checks/warm.json";
pub const QUIET_MS: i64 = 10_000;
pub const MAX_WATCHED: usize = 512;
pub const MAX_PROJECTS: usize = 2_000;
pub const MIN_STOPS: u32 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub row: String,
    pub cwd: String,
    pub size: u64,
    pub modified_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Step {
    pub quiet: Vec<String>,
    pub changed: Vec<String>,
}

#[derive(Debug, Clone, Copy)]
struct Row {
    size: u64,
    modified_ms: i64,
    changed_at: i64,
    due: bool,
}

#[derive(Debug, Default)]
pub struct WarmWatch {
    rows: HashMap<String, Row>,
}

fn push_once(list: &mut Vec<String>, cwd: &str) {
    if !list.iter().any(|c| c == cwd) {
        list.push(cwd.to_string());
    }
}

impl WarmWatch {
    pub fn watched(&self) -> usize {
        self.rows.len()
    }

    pub fn step(&mut self, seen: &[Seen], now_ms: i64) -> Step {
        let listed: HashSet<&str> = seen.iter().map(|s| s.row.as_str()).collect();
        self.rows.retain(|row, _| listed.contains(row.as_str()));
        let mut step = Step::default();
        for s in seen {
            let Some(row) = self.rows.get_mut(&s.row) else {
                if self.rows.len() < MAX_WATCHED {
                    self.rows.insert(
                        s.row.clone(),
                        Row {
                            size: s.size,
                            modified_ms: s.modified_ms,
                            changed_at: now_ms,
                            due: false,
                        },
                    );
                }
                continue;
            };
            if row.size != s.size || row.modified_ms != s.modified_ms {
                row.size = s.size;
                row.modified_ms = s.modified_ms;
                row.changed_at = now_ms;
                row.due = true;
                push_once(&mut step.changed, &s.cwd);
            } else if row.due && now_ms.saturating_sub(row.changed_at) >= QUIET_MS {
                row.due = false;
                push_once(&mut step.quiet, &s.cwd);
            }
        }
        step.quiet.retain(|cwd| !step.changed.contains(cwd));
        step
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Started,
    Ready,
    Joined,
    Missed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WarmStats {
    #[serde(default)]
    pub started: u32,
    #[serde(default)]
    pub ready: u32,
    #[serde(default)]
    pub joined: u32,
    #[serde(default)]
    pub missed: u32,
    #[serde(default)]
    pub cancelled: u32,
}

impl WarmStats {
    pub fn add(&mut self, event: Event) {
        let count = match event {
            Event::Started => &mut self.started,
            Event::Ready => &mut self.ready,
            Event::Joined => &mut self.joined,
            Event::Missed => &mut self.missed,
            Event::Cancelled => &mut self.cancelled,
        };
        *count = count.saturating_add(1);
    }

    pub fn stops(&self) -> u32 {
        self.ready
            .saturating_add(self.joined)
            .saturating_add(self.missed)
    }

    pub fn hit_rate(&self) -> Option<u32> {
        let stops = self.stops();
        if stops < MIN_STOPS {
            return None;
        }
        Some((u64::from(self.ready) * 100 / u64::from(stops)) as u32)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    pub warm: bool,
    pub same_tree: bool,
    pub finished: bool,
}

pub fn classify(found: Option<Found>) -> Event {
    match found {
        Some(Found {
            warm: true,
            same_tree: true,
            finished: true,
        }) => Event::Ready,
        Some(Found {
            warm: true,
            same_tree: true,
            finished: false,
        }) => Event::Joined,
        _ => Event::Missed,
    }
}

pub fn stale(running_tree: Option<&str>, tree: Option<&str>) -> bool {
    matches!((running_tree, tree), (Some(a), Some(b)) if a != b)
}

pub struct WarmStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl WarmStore {
    pub fn new(data_dir: &Path) -> WarmStore {
        WarmStore {
            path: data_dir.join(FILE),
            lock: Mutex::new(()),
        }
    }

    fn read(&self) -> Result<BTreeMap<String, WarmStats>, String> {
        match std::fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn stats(&self, project: &str) -> Option<WarmStats> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.read().ok().and_then(|mut rows| rows.remove(project))
    }

    pub fn record(&self, project: &str, event: Event) -> Result<WarmStats, String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read()?;
        if !rows.contains_key(project) && rows.len() >= MAX_PROJECTS {
            return Err("too many projects with warm-start numbers".to_string());
        }
        let stats = rows.entry(project.to_string()).or_default();
        stats.add(event);
        let stats = *stats;
        let dir = self
            .path
            .parent()
            .ok_or_else(|| "no folder for warm-start numbers".to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(&rows).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())?;
        Ok(stats)
    }
}

#[cfg(test)]
#[path = "warm_tests.rs"]
mod warm_tests;
