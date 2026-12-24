use super::autonomy::TIERED_PHASE;
use super::config::Config;
use super::shadow::DAY;
use super::train::github::gate_app;
use super::train::history::{Event, Kind};
use super::train::landed::Ground;
use super::train::types::Member;
use notchling_engine::store;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const DOC: &str = "daemon/delivery-reverts";
pub const KEEP: usize = 200;
pub const WINDOW: u64 = 2 * DAY;
const VERSION: u32 = 1;
const PATIENCE: u64 = 4;
const ASKS: u32 = 5;
pub const BRANCH_PREFIX: &str = "agent/delivery-revert-";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Seen {
    #[default]
    Watching,
    Rerun,
    Broken,
    Reverted,
    Green,
    Left,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Watch {
    pub mark: u64,
    pub names: Vec<String>,
    pub wanted: Vec<String>,
    pub asked_at: u64,
    pub asks: u32,
    pub once: Vec<String>,
    pub once_at: u64,
    pub tip: String,
    pub tip_at: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Work {
    pub hold: Option<String>,
    pub held: bool,
    pub dropped: bool,
    pub logged: bool,
    pub told: bool,
    pub asked: Vec<String>,
    pub undo: Option<String>,
    pub start: Option<String>,
    pub head: Option<String>,
    pub number: Option<u64>,
    pub person: bool,
    pub late: u32,
    pub blocked: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Revert {
    pub project: String,
    pub sha: String,
    pub base: String,
    pub prs: Vec<u64>,
    pub at: u64,
    #[serde(default)]
    pub heads: Vec<String>,
    #[serde(default)]
    pub seen: Seen,
    #[serde(default)]
    pub ground: Ground,
    #[serde(default)]
    pub watch: Watch,
    #[serde(default)]
    pub failed: Vec<String>,
    #[serde(default)]
    pub broken_at: u64,
    #[serde(default)]
    pub proven: bool,
    #[serde(default)]
    pub work: Work,
}

impl Revert {
    pub fn new(project: &str, sha: &str, base: &str, members: &[(u64, String)], at: u64) -> Revert {
        Revert {
            project: project.to_string(),
            sha: sha.to_string(),
            base: base.to_string(),
            prs: members.iter().map(|(number, _)| *number).collect(),
            at,
            heads: members.iter().map(|(_, head)| head.clone()).collect(),
            seen: Seen::default(),
            ground: Ground::default(),
            watch: Watch::default(),
            failed: Vec::new(),
            broken_at: 0,
            proven: false,
            work: Work::default(),
        }
    }

    pub fn on(mut self, ground: Ground) -> Revert {
        self.watch.mark = ground.mark;
        self.ground = ground;
        self
    }

    pub fn members(&self) -> Vec<Member> {
        if self.heads.len() != self.prs.len() {
            return Vec::new();
        }
        self.prs
            .iter()
            .zip(&self.heads)
            .map(|(number, head)| Member {
                number: *number,
                head: head.clone(),
            })
            .collect()
    }

    pub fn undecided(&self) -> bool {
        matches!(self.seen, Seen::Watching | Seen::Rerun) && !self.members().is_empty()
    }

    pub fn failed_once(&self) -> bool {
        !self.watch.once.is_empty()
    }

    pub fn overdue(&self, now: u64, timeout: u64) -> bool {
        let since = if self.failed_once() {
            self.watch.once_at
        } else {
            self.at
        };
        now.saturating_sub(since) >= PATIENCE * timeout
    }

    pub fn may_ask(&self, now: u64, timeout: u64) -> bool {
        self.watch.asks < ASKS && !self.overdue(now, timeout)
    }

    pub fn holds_up(&self, now: u64, timeout: u64) -> bool {
        self.undecided() && (self.failed_once() || now.saturating_sub(self.at) < timeout)
    }

    pub fn stuck(&self, now: u64, timeout: u64) -> bool {
        self.work.blocked.is_none()
            && self.work.asked.is_empty()
            && now.saturating_sub(self.broken_at) >= PATIENCE * timeout
    }

    pub fn recent(&self, now: u64) -> bool {
        now.saturating_sub(self.at) <= WINDOW
    }

    pub fn wants_work(&self, now: u64) -> bool {
        let open = self.recent(now) || self.work.blocked.is_none() || !self.work.told;
        self.seen == Seen::Broken && open
    }

    pub fn shown(&self, now: u64) -> bool {
        let watched = self.ground.mark != 0 || self.seen != Seen::Watching;
        watched && (self.recent(now) || self.wants_work(now))
    }
}

pub fn branch_of(prs: &[u64]) -> String {
    let newest = prs.iter().copied().max().unwrap_or(0);
    format!("{BRANCH_PREFIX}{newest}")
}

pub fn runs(config: &Config) -> bool {
    config.phase >= TIERED_PHASE && gate_app(config).is_some() && config.delivery_app_key.is_some()
}

#[derive(Default, Serialize, Deserialize)]
struct Doc {
    version: u32,
    #[serde(default)]
    ready: Vec<Revert>,
}

fn parse(text: Option<&str>) -> Result<Doc, String> {
    let Some(text) = text else {
        return Ok(Doc {
            version: VERSION,
            ..Doc::default()
        });
    };
    let doc: Doc = serde_json::from_str(text).map_err(|e| format!("{DOC} can't be read: {e}"))?;
    if doc.version != VERSION {
        return Err(format!("{DOC} has version {}, not {VERSION}", doc.version));
    }
    Ok(doc)
}

fn write(doc: &Doc) -> Result<Option<String>, String> {
    serde_json::to_string(doc)
        .map(Some)
        .map_err(|e| e.to_string())
}

pub fn arm(data_dir: &Path, revert: Revert) -> Result<(), String> {
    store::update_doc(data_dir, DOC, |old| {
        let mut doc = parse(old.as_deref())?;
        if doc
            .ready
            .iter()
            .any(|r| r.project == revert.project && r.sha == revert.sha)
        {
            return Ok(old);
        }
        doc.ready.push(revert);
        let over = doc.ready.len().saturating_sub(KEEP);
        doc.ready.drain(..over);
        write(&doc)
    })
    .map(|_| ())
}

pub fn change(
    data_dir: &Path,
    project: &str,
    sha: &str,
    change: impl FnOnce(&mut Revert),
) -> Result<(), String> {
    let mut found = false;
    store::update_doc(data_dir, DOC, |old| {
        let mut doc = parse(old.as_deref())?;
        let Some(revert) = doc
            .ready
            .iter_mut()
            .find(|r| r.project == project && r.sha == sha)
        else {
            return Ok(old);
        };
        change(revert);
        found = true;
        write(&doc)
    })?;
    if found {
        Ok(())
    } else {
        Err(format!("{DOC} no longer keeps the landing"))
    }
}

pub fn ready(data_dir: &Path, project: &str) -> Result<Vec<Revert>, String> {
    let text = store::doc(data_dir, DOC)?;
    Ok(parse(text.as_deref())?
        .ready
        .into_iter()
        .filter(|r| r.project == project)
        .collect())
}

pub fn armed(data_dir: &Path, project: &str, events: &[Event], now: u64) -> bool {
    let Ok(kept) = ready(data_dir, project) else {
        return false;
    };
    let since = now.saturating_sub(7 * DAY);
    events
        .iter()
        .filter(|e| e.kind == Kind::Landed && e.unattended && e.project == project && e.at > since)
        .all(|e| {
            e.sha
                .as_deref()
                .is_some_and(|sha| kept.iter().any(|r| r.sha == sha))
        })
}
