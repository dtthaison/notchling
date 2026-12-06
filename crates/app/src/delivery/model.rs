use serde_json::{json, Value};
use std::collections::BTreeMap;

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
    Opened { number: u64, url: String },
    Failed(String),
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
    }

    pub fn choose(&mut self, repo: &str) {
        if self.project.as_deref() == Some(repo) {
            return;
        }
        self.project = Some(repo.to_string());
        self.load = Load::Loading;
        self.config = Value::Null;
        self.draft.clear();
        self.saved = Saved::No;
    }

    pub fn finish(&mut self, reply: Result<Value, String>) {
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
                self.draft.clear();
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
        if path.is_empty() || paths.iter().any(|p| p == path) {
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
                self.put(key, json!(n));
                true
            }
            Err(_) => false,
        }
    }

    pub fn set_reviewer(&mut self, text: &str) {
        let text = text.trim();
        let value = if text.is_empty() {
            Value::Null
        } else {
            json!(text)
        };
        self.put("reviewerApp", value);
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
        self.load == Load::Ready && self.project.is_some() && !self.draft.is_empty()
    }

    pub fn can_adopt(&self) -> bool {
        self.adopting() && self.project.is_some()
    }

    pub fn discard(&mut self) {
        self.draft.clear();
        self.saved = Saved::No;
    }

    pub fn landed(&mut self, reply: Result<Value, String>) {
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
            self.draft.clear();
        }
    }
}
