use crate::checks::repo::{is_repo_key, main_root, repo_of};
use notchling_engine::contract::{Capability, Registry, Tool};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub const FILE: &str = "checks/rules.json";
pub const MAX_PROJECTS: usize = 2_000;
pub const HARD_RULE: &str = "agents_never_merge";
pub const BOT_ON_LEVEL: &str = "review_only";
pub const BOT_OFF_LEVEL: &str = "off";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rule {
    Proven,
    Person,
    Grader,
    Doors,
    Corrections,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    GateOnStop,
    Reviewer,
    Verifier,
    DeliveryTiers,
    MistakeLog,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Turn(Capability),
    PullRequest,
}

impl Rule {
    pub const ALL: [Rule; 5] = [
        Rule::Proven,
        Rule::Person,
        Rule::Grader,
        Rule::Doors,
        Rule::Corrections,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Rule::Proven => "proven",
            Rule::Person => "person",
            Rule::Grader => "grader",
            Rule::Doors => "doors",
            Rule::Corrections => "corrections",
        }
    }

    pub fn number(self) -> u8 {
        match self {
            Rule::Proven => 1,
            Rule::Person => 2,
            Rule::Grader => 3,
            Rule::Doors => 4,
            Rule::Corrections => 5,
        }
    }

    pub fn parse(text: &str) -> Option<Rule> {
        let word = text.trim().to_ascii_lowercase();
        Rule::ALL
            .into_iter()
            .find(|r| r.id() == word || r.number().to_string() == word)
    }

    pub fn feature(self) -> Feature {
        match self {
            Rule::Proven => Feature::GateOnStop,
            Rule::Person => Feature::Reviewer,
            Rule::Grader => Feature::Verifier,
            Rule::Doors => Feature::DeliveryTiers,
            Rule::Corrections => Feature::MistakeLog,
        }
    }

    pub fn reach(self) -> Reach {
        match self {
            Rule::Proven | Rule::Corrections => Reach::Turn(Capability::TurnGate),
            Rule::Person | Rule::Grader | Rule::Doors => Reach::PullRequest,
        }
    }

    pub fn settable(self) -> bool {
        self.feature() != Feature::DeliveryTiers
    }

    pub fn agent_turns_on(self) -> bool {
        matches!(self, Rule::Proven | Rule::Corrections)
    }

    pub fn free(self, on: bool) -> bool {
        on && self.agent_turns_on()
    }
}

impl Feature {
    pub fn id(self) -> &'static str {
        match self {
            Feature::GateOnStop => "gate_on_stop",
            Feature::Reviewer => "reviewer",
            Feature::Verifier => "verifier",
            Feature::DeliveryTiers => "delivery_tiers",
            Feature::MistakeLog => "mistake_log",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inputs {
    pub gate_on: bool,
    pub reviewer: Option<String>,
    pub verifier: Option<String>,
    pub doors: bool,
    pub mistakes: Option<bool>,
    pub mistakes_broken: bool,
    pub reviewer_expired: bool,
    pub verifier_expired: bool,
}

pub const GRANT_EXPIRED: &str = "grant_expired";

pub fn bot_of(rule: Rule) -> Option<&'static str> {
    match rule {
        Rule::Person => Some("reviewer"),
        Rule::Grader => Some("verifier"),
        _ => None,
    }
}

pub fn bot_on(level: Option<&str>) -> bool {
    matches!(level, Some("active") | Some("review_only"))
}

pub fn mistakes_on(mistakes: Option<bool>) -> bool {
    mistakes != Some(false)
}

impl Inputs {
    pub fn on(&self, rule: Rule) -> bool {
        match rule {
            Rule::Proven => self.gate_on,
            Rule::Person => bot_on(self.reviewer.as_deref()),
            Rule::Grader => bot_on(self.verifier.as_deref()),
            Rule::Doors => self.doors,
            Rule::Corrections => !self.mistakes_broken && mistakes_on(self.mistakes),
        }
    }

    pub fn broken(&self, rule: Rule) -> bool {
        rule == Rule::Corrections && self.mistakes_broken
    }

    pub fn expired(&self, rule: Rule) -> bool {
        let expired = match rule {
            Rule::Person => self.reviewer_expired,
            Rule::Grader => self.verifier_expired,
            _ => false,
        };
        expired && self.on(rule)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Coverage {
    pub tool: &'static str,
    pub title: &'static str,
    pub kind: &'static str,
    pub line: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleRow {
    pub rule: Rule,
    pub number: u8,
    pub on: bool,
    pub feature: Feature,
    pub settable: bool,
    pub agent_turns_on: bool,
    pub broken: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renew: Option<&'static str>,
    pub coverage: Vec<Coverage>,
}

pub fn coverage(rule: Rule, registry: &Registry) -> Vec<Coverage> {
    Tool::PROVIDERS
        .into_iter()
        .map(|tool| match rule.reach() {
            Reach::Turn(capability) => {
                let support = registry.support(tool, capability);
                Coverage {
                    tool: tool.name(),
                    title: tool.title(),
                    kind: support.kind().name(),
                    line: support.line(),
                }
            }
            Reach::PullRequest => Coverage {
                tool: tool.name(),
                title: tool.title(),
                kind: "pull_request",
                line: "",
            },
        })
        .collect()
}

pub fn row(rule: Rule, inputs: &Inputs, registry: &Registry) -> RuleRow {
    let expired = inputs.expired(rule);
    RuleRow {
        rule,
        number: rule.number(),
        on: inputs.on(rule),
        feature: rule.feature(),
        settable: rule.settable(),
        agent_turns_on: rule.agent_turns_on(),
        broken: inputs.broken(rule) || expired,
        why: expired.then_some(GRANT_EXPIRED),
        renew: if expired { bot_of(rule) } else { None },
        coverage: coverage(rule, registry),
    }
}

pub fn rows(inputs: &Inputs, registry: &Registry) -> Vec<RuleRow> {
    Rule::ALL
        .into_iter()
        .map(|rule| row(rule, inputs, registry))
        .collect()
}

pub fn root_key(folder: &str) -> Option<String> {
    let folder = folder.trim();
    let trimmed = folder.trim_end_matches(['/', '\\']);
    let path = Path::new(if trimmed.is_empty() { folder } else { trimmed });
    if !path.is_absolute() {
        return None;
    }
    let root = main_root(path).unwrap_or_else(|| path.to_path_buf());
    Some(
        std::fs::canonicalize(&root)
            .unwrap_or(root)
            .display()
            .to_string(),
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRules {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mistakes: Option<bool>,
}

pub const MAX_KEYS: usize = 512;
pub const BROKEN: &str =
    "The project rules file is damaged, so rules can't change until it is fixed or removed";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Replay {
    New,
    Same(serde_json::Value),
    Reused,
}

#[derive(Default)]
struct Held {
    keys: std::collections::VecDeque<(String, serde_json::Value, serde_json::Value)>,
}

pub struct RulesStore {
    path: PathBuf,
    lock: Mutex<Held>,
}

static STORES: std::sync::OnceLock<Mutex<BTreeMap<PathBuf, Arc<RulesStore>>>> =
    std::sync::OnceLock::new();
static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

impl RulesStore {
    fn new(data_dir: &Path) -> RulesStore {
        RulesStore {
            path: data_dir.join(FILE),
            lock: Mutex::new(Held::default()),
        }
    }

    pub fn at(data_dir: &Path) -> Arc<RulesStore> {
        let dir = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
        let stores = STORES.get_or_init(|| Mutex::new(BTreeMap::new()));
        let mut stores = stores.lock().unwrap_or_else(|e| e.into_inner());
        stores
            .entry(dir.clone())
            .or_insert_with(|| Arc::new(RulesStore::new(&dir)))
            .clone()
    }

    fn read(&self) -> Result<BTreeMap<String, ProjectRules>, String> {
        match std::fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{BROKEN}: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn all(&self) -> Result<BTreeMap<String, ProjectRules>, String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.read()
    }

    pub fn get(&self, project: &str) -> Result<ProjectRules, String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        Ok(self.read()?.remove(project).unwrap_or_default())
    }

    pub fn put_if(
        &self,
        project: &str,
        expected: ProjectRules,
        next: ProjectRules,
    ) -> Result<bool, String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read()?;
        if rows.get(project).copied().unwrap_or_default() != expected {
            return Ok(false);
        }
        if next == ProjectRules::default() {
            rows.remove(project);
        } else {
            rows.insert(project.to_string(), next);
        }
        if rows.len() > MAX_PROJECTS {
            return Err("too many projects with rules".to_string());
        }
        let dir = self
            .path
            .parent()
            .ok_or_else(|| "no folder for the rules".to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(&rows).map_err(|e| e.to_string())?;
        let tmp = dir.join(format!(
            ".rules.{}.{}.tmp",
            std::process::id(),
            NEXT_TMP.fetch_add(1, Ordering::Relaxed)
        ));
        let written = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &self.path));
        if let Err(e) = written {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.to_string());
        }
        Ok(true)
    }

    pub fn logs(&self, project: &str) -> bool {
        let Ok(rows) = self.all() else {
            return false;
        };
        let mut off = rows
            .into_iter()
            .filter(|(_, r)| r.mistakes == Some(false))
            .map(|(k, _)| k);
        match root_key(project) {
            Some(root) => !off.any(|k| k == root),
            None if is_repo_key(project) => {
                let slug = project.to_ascii_lowercase();
                !off.any(|k| repo_of(Path::new(&k)).is_some_and(|r| r.to_ascii_lowercase() == slug))
            }
            None => true,
        }
    }

    pub fn replayed(&self, who: &str, key: &str, request: &serde_json::Value) -> Replay {
        let held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let id = format!("{who}\u{1f}{key}");
        match held.keys.iter().find(|(k, _, _)| *k == id) {
            Some((_, first, reply)) if first == request => Replay::Same(reply.clone()),
            Some(_) => Replay::Reused,
            None => Replay::New,
        }
    }

    pub fn remember(
        &self,
        who: &str,
        key: &str,
        request: &serde_json::Value,
        reply: &serde_json::Value,
    ) {
        let mut held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let id = format!("{who}\u{1f}{key}");
        if held.keys.iter().any(|(k, _, _)| *k == id) {
            return;
        }
        if held.keys.len() >= MAX_KEYS {
            held.keys.pop_front();
        }
        held.keys.push_back((id, request.clone(), reply.clone()));
    }
}

#[cfg(test)]
#[path = "rules_tests.rs"]
mod rules_tests;
