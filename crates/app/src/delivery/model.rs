use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

use super::tiering::{self, Tiering};

pub const T0: &str = "tiers.t0";
pub const T0_NEW_ONLY: &str = "tiers.t0NewOnly";
pub const T2: &str = "tiers.t2";
pub const OSES: [&str; 3] = ["linux", "windows", "macos"];
pub const SIZE_KEYS: [&str; 4] = [
    "size.t0Lines",
    "size.t1Lines",
    "size.t1Files",
    "size.t1Commits",
];
pub const GITHUB: &str = "github";
pub const REVIEWER: &str = "reviewerApp";
pub const BATCH: &str = "train.batch";
pub const PHASE: &str = "phase";
pub const PHASES: u8 = 5;
pub const MAX_JOBS: &str = "runners.maxJobs";
pub const ADOPT_KEY: &str = "size.t0Lines";
pub const APPROVERS: &str = "approvers";
const ALREADY: &str = "already_proposed";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub key: String,
    pub value: Value,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Base {
    Missing,
    Valid,
    Broken(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Load {
    Idle,
    Loading,
    Failed(String),
    Ready,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    No,
    Already,
    Opened { number: u64, url: String },
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub key: String,
    pub from: Value,
    pub to: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Preview {
    Idle,
    Checking,
    Ready(Vec<Line>),
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct Ask {
    pub id: u64,
    pub project: String,
}

#[derive(Clone, Debug)]
pub struct Proposal {
    pub id: u64,
    pub project: String,
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug)]
pub struct PreviewJob {
    pub id: u64,
    pub project: String,
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Numbers {
    pub at: u64,
    pub days: u32,
    pub merged: u32,
    pub main_red: u32,
    pub flake_rate: Option<f64>,
    pub follow_up_rate: Option<f64>,
    pub complete: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Health {
    Idle,
    Loading,
    Failed(String),
    Empty,
    Ready(Numbers),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Train {
    pub on: bool,
    pub landed: u64,
    pub held: usize,
    pub ejected: usize,
}

#[derive(Clone, Debug)]
pub struct DeliveryModel {
    pub projects: Vec<(String, String)>,
    pub project: Option<String>,
    pub load: Load,
    pub base: Base,
    config: Value,
    draft: BTreeMap<String, Value>,
    pub saved: Saved,
    pub preview: Preview,
    preview_id: u64,
    tiering: Option<(u64, Tiering)>,
    load_id: u64,
    health_id: u64,
    train_id: u64,
    release_id: u64,
    propose_id: u64,
    proposing: bool,
    submitted: Vec<Change>,
    pub train_failed: Option<String>,
    pub release: Option<bool>,
    pub release_failed: Option<String>,
    pub health: Health,
    pub train: Option<Train>,
    bad: BTreeSet<String>,
}

impl Default for DeliveryModel {
    fn default() -> DeliveryModel {
        DeliveryModel {
            projects: Vec::new(),
            project: None,
            load: Load::Idle,
            base: Base::Missing,
            config: Value::Null,
            draft: BTreeMap::new(),
            saved: Saved::No,
            preview: Preview::Idle,
            preview_id: 0,
            tiering: None,
            load_id: 0,
            health_id: 0,
            train_id: 0,
            release_id: 0,
            propose_id: 0,
            proposing: false,
            submitted: Vec::new(),
            train_failed: None,
            release: None,
            release_failed: None,
            health: Health::Idle,
            train: None,
            bad: BTreeSet::new(),
        }
    }
}

fn texts(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

pub fn show(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Array(items) => items.iter().map(show).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

fn lookup<'a>(config: &'a Value, key: &str) -> &'a Value {
    key.split('.')
        .fold(config, |node, part| node.get(part).unwrap_or(&Value::Null))
}

impl DeliveryModel {
    pub fn set_projects(&mut self, reply: &Value) {
        let rows = reply
            .get("projects")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        self.projects = rows
            .iter()
            .filter_map(|row| {
                let name = row.get("name").or_else(|| row.get("project"))?.as_str()?;
                let repo = row.get("repo")?.as_str().filter(|r| !r.is_empty())?;
                Some((name.to_string(), repo.to_string()))
            })
            .collect();
        self.projects.sort();
        self.projects.dedup_by(|a, b| a.1 == b.1);
        if self.project.is_none() && matches!(self.load, Load::Failed(_)) {
            self.load = Load::Idle;
        }
    }

    pub fn choose(&mut self, repo: &str) {
        if self.project.as_deref() == Some(repo) {
            return;
        }
        self.project = Some(repo.to_string());
        self.load = Load::Loading;
        self.config = Value::Null;
        self.draft.clear();
        self.bad.clear();
        self.saved = Saved::No;
        self.preview = Preview::Idle;
        self.preview_id += 1;
        self.health = Health::Idle;
        self.train = None;
        self.train_failed = None;
        self.load_id += 1;
        self.health_id += 1;
        self.train_id += 1;
        self.propose_id += 1;
        self.proposing = false;
        self.submitted.clear();
    }

    pub fn projects_failed(&mut self, message: &str) {
        self.projects.clear();
        self.load = Load::Failed(message.to_string());
    }

    pub fn load_id(&self) -> u64 {
        self.load_id
    }

    pub fn begin_load(&mut self) -> Option<Ask> {
        let project = self.project.clone()?;
        self.load_id += 1;
        Some(Ask {
            id: self.load_id,
            project,
        })
    }

    pub fn finish(&mut self, id: u64, reply: Result<Value, String>) {
        if id != self.load_id {
            return;
        }
        match reply {
            Err(message) => self.load = Load::Failed(message),
            Ok(reply) => {
                self.base = match reply.get("state").and_then(Value::as_str) {
                    Some("valid") => Base::Valid,
                    Some("broken") => Base::Broken(
                        reply
                            .get("problem")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                    ),
                    _ => Base::Missing,
                };
                self.config = reply.get("config").cloned().unwrap_or(Value::Null);
                let config = self.config.clone();
                self.draft
                    .retain(|key, value| lookup(&config, key) != value);
                if self.draft.is_empty() {
                    self.bad.clear();
                    self.preview = Preview::Idle;
                    self.preview_id += 1;
                }
                self.load = Load::Ready;
            }
        }
    }

    pub fn adopting(&self) -> bool {
        self.base == Base::Missing && self.load == Load::Ready
    }

    pub fn value(&self, key: &str) -> Value {
        match self.draft.get(key) {
            Some(value) => value.clone(),
            None => lookup(&self.config, key).clone(),
        }
    }

    pub fn paths(&self, key: &str) -> Vec<String> {
        texts(&self.value(key))
    }

    fn put(&mut self, key: &str, value: Value) {
        if lookup(&self.config, key) == &value {
            self.draft.remove(key);
        } else {
            self.draft.insert(key.to_string(), value);
        }
        self.saved = Saved::No;
    }

    pub fn add_path(&mut self, key: &str, path: &str) -> bool {
        let path = path.trim();
        let mut paths = self.paths(key);
        let same = |p: &String| {
            if key == APPROVERS {
                p.eq_ignore_ascii_case(path)
            } else {
                p == path
            }
        };
        if path.is_empty() || paths.iter().any(same) {
            return false;
        }
        paths.push(path.to_string());
        self.put(key, json!(paths));
        true
    }

    pub fn remove_path(&mut self, key: &str, path: &str) {
        let mut paths = self.paths(key);
        paths.retain(|p| p != path);
        self.put(key, json!(paths));
    }

    pub fn set_number(&mut self, key: &str, text: &str) -> bool {
        match text.trim().parse::<u32>() {
            Ok(n) => {
                self.bad.remove(key);
                self.put(key, json!(n));
                true
            }
            Err(_) => {
                self.bad.insert(key.to_string());
                false
            }
        }
    }

    pub fn is_bad(&self, key: &str) -> bool {
        self.bad.contains(key)
    }

    pub fn text(&self, key: &str) -> String {
        show(&self.value(key))
    }

    pub fn editable_text(&self, key: &str) -> Option<String> {
        if self.bad.contains(key) {
            None
        } else {
            Some(self.text(key))
        }
    }

    pub fn phase(&self) -> u8 {
        self.value(PHASE)
            .as_u64()
            .map_or(0, |n| n.min(u64::from(PHASES - 1)) as u8)
    }

    pub fn set_phase(&mut self, phase: u8) {
        self.put(PHASE, json!(phase.min(PHASES - 1)));
    }

    pub fn set_reviewer(&mut self, text: &str) {
        let text = text.trim();
        let value = if text.is_empty() {
            Value::Null
        } else {
            json!(text)
        };
        self.put(REVIEWER, value);
    }

    pub fn runner_key(os: &str) -> String {
        format!("runners.{os}")
    }

    pub fn hosted(&self, os: &str) -> bool {
        self.paths(&DeliveryModel::runner_key(os)) == [GITHUB]
    }

    pub fn set_hosted(&mut self, os: &str, hosted: bool, own_labels: &[String]) {
        let labels = if hosted {
            vec![GITHUB.to_string()]
        } else if own_labels.is_empty() {
            vec!["self-hosted".to_string(), os.to_string()]
        } else {
            own_labels.to_vec()
        };
        self.put(&DeliveryModel::runner_key(os), json!(labels));
    }

    pub fn changes(&self) -> Vec<Change> {
        self.draft
            .iter()
            .map(|(key, value)| Change {
                key: key.clone(),
                value: value.clone(),
            })
            .collect()
    }

    pub fn can_save(&self) -> bool {
        self.load == Load::Ready
            && !self.adopting()
            && self.project.is_some()
            && !self.draft.is_empty()
            && self.bad.is_empty()
            && !self.proposing
            && !matches!(self.preview, Preview::Failed(_))
    }

    pub fn needs_approver(&self) -> bool {
        self.adopting() && !self.draft.is_empty() && self.paths(APPROVERS).is_empty()
    }

    pub fn can_discard(&self) -> bool {
        !self.draft.is_empty() && !self.proposing
    }

    pub fn adopt_changes(&self) -> Vec<Change> {
        let changes = self.changes();
        if !changes.is_empty() {
            return changes;
        }
        vec![Change {
            key: ADOPT_KEY.to_string(),
            value: self.value(ADOPT_KEY),
        }]
    }

    pub fn begin_preview(&mut self) -> Option<PreviewJob> {
        self.preview_id += 1;
        let project = self.project.clone()?;
        let changes = self.changes();
        let unfinished = self.adopting() && self.paths(APPROVERS).is_empty();
        if changes.is_empty() || !self.bad.is_empty() || unfinished {
            self.preview = Preview::Idle;
            return None;
        }
        self.preview = Preview::Checking;
        Some(PreviewJob {
            id: self.preview_id,
            project,
            changes,
        })
    }

    pub fn finish_preview(&mut self, id: u64, reply: Result<Value, String>) {
        if id != self.preview_id {
            return;
        }
        self.preview = match reply {
            Err(message) => Preview::Failed(message),
            Ok(reply) => Preview::Ready(
                reply
                    .get("changes")
                    .and_then(Value::as_array)
                    .map(|rows| {
                        rows.iter()
                            .filter_map(|row| {
                                Some(Line {
                                    key: row.get("key")?.as_str()?.to_string(),
                                    from: row.get("from").cloned().unwrap_or(Value::Null),
                                    to: row.get("to").cloned().unwrap_or(Value::Null),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
        };
    }

    pub fn begin_tiering(&mut self) -> Option<PreviewJob> {
        if self.preview != Preview::Checking {
            return None;
        }
        let project = self.project.clone()?;
        self.tiering = Some((self.preview_id, Tiering::Checking));
        Some(PreviewJob {
            id: self.preview_id,
            project,
            changes: self.changes(),
        })
    }

    pub fn finish_tiering(&mut self, id: u64, reply: Result<Value, String>) {
        if id != self.preview_id {
            return;
        }
        let found = match reply {
            Err(message) => Tiering::Failed(message),
            Ok(reply) => Tiering::Ready(tiering::parse(&reply)),
        };
        self.tiering = Some((id, found));
    }

    pub fn tiering(&self) -> Option<&Tiering> {
        match &self.tiering {
            Some((id, found))
                if *id == self.preview_id && matches!(self.preview, Preview::Ready(_)) =>
            {
                Some(found)
            }
            _ => None,
        }
    }

    pub fn begin_health(&mut self) -> Option<Ask> {
        let project = self.project.clone()?;
        self.health = Health::Loading;
        self.health_id += 1;
        Some(Ask {
            id: self.health_id,
            project,
        })
    }

    pub fn can_measure(&self) -> bool {
        self.project.is_some() && self.load == Load::Ready && self.health != Health::Loading
    }

    pub fn finish_health(&mut self, ask: &Ask, reply: Result<Value, String>, fresh: bool) {
        if ask.id != self.health_id || self.project.as_deref() != Some(ask.project.as_str()) {
            return;
        }
        self.health = match reply {
            Err(message) => Health::Failed(message),
            Ok(reply) => {
                let snapshot = if fresh {
                    reply.pointer("/projects/0")
                } else {
                    reply.pointer("/projects/0/last")
                };
                match snapshot.and_then(numbers) {
                    Some(numbers) => Health::Ready(numbers),
                    None => Health::Empty,
                }
            }
        };
    }

    pub fn begin_release(&mut self) -> u64 {
        self.release_id += 1;
        self.release_id
    }

    pub fn release_toggled(&mut self, id: u64, reply: Result<Value, String>) -> bool {
        if id != self.release_id {
            return false;
        }
        self.release_failed = reply.err();
        true
    }

    pub fn finish_release(&mut self, id: u64, reply: Result<Value, String>) {
        if id != self.release_id {
            return;
        }
        self.release = reply
            .ok()
            .and_then(|reply| reply.get("switchOn").and_then(Value::as_bool));
    }

    pub fn begin_train(&mut self) -> Option<Ask> {
        let project = self.project.clone()?;
        self.train_id += 1;
        Some(Ask {
            id: self.train_id,
            project,
        })
    }

    pub fn train_toggled(&mut self, ask: &Ask, reply: Result<Value, String>) -> bool {
        if ask.id != self.train_id || self.project.as_deref() != Some(ask.project.as_str()) {
            return false;
        }
        self.train_failed = reply.err();
        true
    }

    pub fn finish_train(&mut self, ask: &Ask, reply: Result<Value, String>) {
        if ask.id != self.train_id || self.project.as_deref() != Some(ask.project.as_str()) {
            return;
        }
        self.train = reply.ok().map(|reply| {
            let row = reply.pointer("/projects/0").cloned().unwrap_or(Value::Null);
            let count = |path: &str| {
                row.pointer(path)
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len)
            };
            Train {
                on: reply.get("on").and_then(Value::as_bool).unwrap_or(false),
                landed: row.get("landed").and_then(Value::as_u64).unwrap_or(0),
                held: count("/held/prs"),
                ejected: row
                    .get("ejected")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len),
            }
        });
    }

    pub fn can_adopt(&self) -> bool {
        self.adopting()
            && self.project.is_some()
            && self.bad.is_empty()
            && !self.proposing
            && !self.paths(APPROVERS).is_empty()
            && !matches!(self.preview, Preview::Checking | Preview::Failed(_))
            && !matches!(self.saved, Saved::Opened { .. } | Saved::Already)
    }

    pub fn proposing(&self) -> bool {
        self.proposing
    }

    pub fn propose_current(&self, id: u64) -> bool {
        id == self.propose_id
    }

    pub fn begin_propose(&mut self, adopt: bool) -> Option<Proposal> {
        let allowed = if adopt {
            self.can_adopt()
        } else {
            self.can_save()
        };
        if !allowed {
            return None;
        }
        let project = self.project.clone()?;
        let changes = if adopt {
            self.adopt_changes()
        } else {
            self.changes()
        };
        self.propose_id += 1;
        self.proposing = true;
        self.saved = Saved::No;
        self.submitted = changes.clone();
        Some(Proposal {
            id: self.propose_id,
            project,
            changes,
        })
    }

    pub fn discard(&mut self) {
        self.draft.clear();
        self.bad.clear();
        self.saved = Saved::No;
        self.preview = Preview::Idle;
        self.preview_id += 1;
    }

    pub fn landed_failure(&mut self, id: u64, message: &str, data: Option<&Value>) {
        if id != self.propose_id {
            return;
        }
        self.proposing = false;
        let reason = data
            .and_then(|data| data.get("reason"))
            .and_then(Value::as_str);
        self.saved = if reason == Some(ALREADY) {
            Saved::Already
        } else {
            Saved::Failed(message.to_string())
        };
    }

    pub fn landed(&mut self, id: u64, reply: Result<Value, String>) {
        if id != self.propose_id {
            return;
        }
        self.proposing = false;
        self.saved = match reply {
            Ok(reply) => Saved::Opened {
                number: reply
                    .pointer("/pull/number")
                    .and_then(Value::as_u64)
                    .unwrap_or_default(),
                url: reply
                    .pointer("/pull/url")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            },
            Err(message) => Saved::Failed(message),
        };
        if matches!(self.saved, Saved::Opened { .. }) {
            let sent = std::mem::take(&mut self.submitted);
            for change in sent {
                if self.draft.get(&change.key) == Some(&change.value) {
                    self.draft.remove(&change.key);
                }
            }
            if self.draft.is_empty() {
                self.preview_id += 1;
                self.preview = Preview::Idle;
            }
        }
    }
}

fn numbers(snapshot: &Value) -> Option<Numbers> {
    let metrics = snapshot.get("metrics")?;
    let count = |value: Option<&Value>| value.and_then(Value::as_u64).unwrap_or(0) as u32;
    Some(Numbers {
        at: snapshot.get("at").and_then(Value::as_u64).unwrap_or(0),
        days: count(snapshot.get("days")),
        merged: count(metrics.get("merged")),
        main_red: count(metrics.pointer("/mainRed/count")),
        flake_rate: metrics.pointer("/flake/rate").and_then(Value::as_f64),
        follow_up_rate: metrics.pointer("/followUps/rate").and_then(Value::as_f64),
        complete: snapshot
            .get("complete")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}
