pub use super::autonomy_level::Level;
use super::config::Config;
use notchling_engine::store;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const DOC: &str = "daemon/autonomy";
pub const KEEP: usize = 200;
pub const TIERED_PHASE: u8 = 3;
pub const FULL_PHASE: u8 = 4;
const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Same,
    Lower,
    Raise,
}

pub fn direction(from: Level, to: Level) -> Direction {
    match to.cmp(&from) {
        std::cmp::Ordering::Equal => Direction::Same,
        std::cmp::Ordering::Less => Direction::Lower,
        std::cmp::Ordering::Greater => Direction::Raise,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Condition {
    GatePinned,
    MergeSwitchOn,
    ShadowCompared,
}

impl Condition {
    pub const ALL: [Condition; 3] = [
        Condition::GatePinned,
        Condition::MergeSwitchOn,
        Condition::ShadowCompared,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Condition::GatePinned => "gatePinned",
            Condition::MergeSwitchOn => "mergeSwitchOn",
            Condition::ShadowCompared => "shadowCompared",
        }
    }

    pub fn title(self) -> &'static str {
        use notchling_locale::settings as words;
        match self {
            Condition::GatePinned => words::autonomy_condition_gate_pinned(),
            Condition::MergeSwitchOn => words::autonomy_condition_merge_switch_on(),
            Condition::ShadowCompared => words::autonomy_condition_shadow_compared(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Conditions {
    pub gate_pinned: bool,
    pub merge_switch_on: bool,
    pub shadow_compared: bool,
}

impl Conditions {
    pub fn met(&self, condition: Condition) -> bool {
        match condition {
            Condition::GatePinned => self.gate_pinned,
            Condition::MergeSwitchOn => self.merge_switch_on,
            Condition::ShadowCompared => self.shadow_compared,
        }
    }

    pub fn missing(&self) -> Vec<Condition> {
        Condition::ALL
            .into_iter()
            .filter(|c| !self.met(*c))
            .collect()
    }
}

pub fn from_config(config: &Config, conditions: &Conditions) -> Level {
    repo_level(config.phase, conditions)
}

pub fn repo_level(phase: u8, conditions: &Conditions) -> Level {
    if conditions.missing().is_empty() {
        from_phase(phase)
    } else {
        Level::Ask
    }
}

pub fn one_down(level: Level) -> Level {
    match level {
        Level::Full => Level::Tiered,
        Level::Tiered | Level::Ask => Level::Ask,
    }
}

pub fn after_revert(effective: Level, local: Level) -> Level {
    one_down(effective).min(local)
}

pub fn from_phase(phase: u8) -> Level {
    if phase >= FULL_PHASE {
        Level::Full
    } else if phase >= TIERED_PHASE {
        Level::Tiered
    } else {
        Level::Ask
    }
}

pub fn effective(repo: Option<Level>, local: Level) -> Level {
    repo.unwrap_or_default().min(local)
}

pub fn key(project: &str) -> String {
    project.trim().to_ascii_lowercase()
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub level: Level,
    pub at: u64,
    pub by: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub project: String,
    pub from: Level,
    pub to: Level,
    pub by: String,
    pub at: u64,
}

#[derive(Serialize, Deserialize)]
struct Doc {
    version: u32,
    projects: BTreeMap<String, Entry>,
    log: Vec<Change>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetError {
    Stale(Level),
    Store(String),
}

fn parse(text: Option<&str>) -> Result<Doc, String> {
    let Some(text) = text else {
        return Ok(Doc {
            version: VERSION,
            projects: BTreeMap::new(),
            log: Vec::new(),
        });
    };
    let doc: Doc = serde_json::from_str(text)
        .map_err(|e| format!("the kept Autonomy levels can't be read: {e}"))?;
    if doc.version != VERSION {
        return Err(format!(
            "the kept Autonomy levels are version {}, this Notchling reads {VERSION}",
            doc.version
        ));
    }
    Ok(doc)
}

pub fn local(data_dir: &Path, project: &str) -> Result<Option<Entry>, String> {
    let text = store::doc(data_dir, DOC)?;
    Ok(parse(text.as_deref())?.projects.remove(&key(project)))
}

pub fn local_level(data_dir: &Path, project: &str) -> Result<Level, String> {
    Ok(local(data_dir, project)?
        .map(|e| e.level)
        .unwrap_or_default())
}

pub fn set_local(
    data_dir: &Path,
    project: &str,
    to: Level,
    expected: Option<Level>,
    by: &str,
    at: u64,
) -> Result<Change, SetError> {
    let name = key(project);
    let mut made: Option<Change> = None;
    let mut stale: Option<Level> = None;
    store::update_doc(data_dir, DOC, |old| {
        let mut doc = parse(old.as_deref())?;
        let from = doc.projects.get(&name).map(|e| e.level).unwrap_or_default();
        if expected.is_some_and(|want| want != from) {
            stale = Some(from);
            return Ok(old);
        }
        doc.projects.insert(
            name.clone(),
            Entry {
                level: to,
                at,
                by: by.to_string(),
            },
        );
        let change = Change {
            project: name.clone(),
            from,
            to,
            by: by.to_string(),
            at,
        };
        doc.log.push(change.clone());
        let extra = doc.log.len().saturating_sub(KEEP);
        doc.log.drain(..extra);
        made = Some(change);
        serde_json::to_string(&doc)
            .map(Some)
            .map_err(|e| e.to_string())
    })
    .map_err(SetError::Store)?;
    if let Some(now) = stale {
        return Err(SetError::Stale(now));
    }
    made.ok_or_else(|| SetError::Store("nothing was kept".to_string()))
}

pub fn drop_once(
    data_dir: &Path,
    project: &str,
    repo: Level,
    by: &str,
    at: u64,
) -> Result<Option<Change>, SetError> {
    let name = key(project);
    let mut made: Option<Change> = None;
    store::update_doc(data_dir, DOC, |old| {
        let mut doc = parse(old.as_deref())?;
        if doc.log.iter().any(|c| c.project == name && c.by == by) {
            return Ok(old);
        }
        let from = doc.projects.get(&name).map(|e| e.level).unwrap_or_default();
        let to = after_revert(effective(Some(repo), from), from);
        if to != from {
            doc.projects.insert(
                name.clone(),
                Entry {
                    level: to,
                    at,
                    by: by.to_string(),
                },
            );
        }
        let change = Change {
            project: name.clone(),
            from,
            to,
            by: by.to_string(),
            at,
        };
        doc.log.push(change.clone());
        let extra = doc.log.len().saturating_sub(KEEP);
        doc.log.drain(..extra);
        made = Some(change);
        serde_json::to_string(&doc)
            .map(Some)
            .map_err(|e| e.to_string())
    })
    .map_err(SetError::Store)?;
    Ok(made)
}

pub fn history(data_dir: &Path, project: Option<&str>) -> Result<Vec<Change>, String> {
    let text = store::doc(data_dir, DOC)?;
    let wanted = project.map(key);
    let mut log = parse(text.as_deref())?.log;
    log.retain(|c| wanted.as_deref().is_none_or(|p| c.project == p));
    log.reverse();
    Ok(log)
}
