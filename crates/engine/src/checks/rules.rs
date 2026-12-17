use crate::contract::{Capability, Registry, Tool};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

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
}

pub fn bot_on(level: Option<&str>) -> bool {
    matches!(level, Some("active") | Some("review_only"))
}

pub fn mistakes_on(gate_on: bool, mistakes: Option<bool>) -> bool {
    mistakes.unwrap_or(gate_on)
}

impl Inputs {
    pub fn on(&self, rule: Rule) -> bool {
        match rule {
            Rule::Proven => self.gate_on,
            Rule::Person => bot_on(self.reviewer.as_deref()),
            Rule::Grader => bot_on(self.verifier.as_deref()),
            Rule::Doors => self.doors,
            Rule::Corrections => mistakes_on(self.gate_on, self.mistakes),
        }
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
    RuleRow {
        rule,
        number: rule.number(),
        on: inputs.on(rule),
        feature: rule.feature(),
        settable: rule.settable(),
        agent_turns_on: rule.agent_turns_on(),
        coverage: coverage(rule, registry),
    }
}

pub fn rows(inputs: &Inputs, registry: &Registry) -> Vec<RuleRow> {
    Rule::ALL
        .into_iter()
        .map(|rule| row(rule, inputs, registry))
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRules {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mistakes: Option<bool>,
}

pub struct RulesStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl RulesStore {
    pub fn new(data_dir: &Path) -> RulesStore {
        RulesStore {
            path: data_dir.join(FILE),
            lock: Mutex::new(()),
        }
    }

    fn read(&self) -> BTreeMap<String, ProjectRules> {
        std::fs::read(&self.path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn get(&self, project: &str) -> ProjectRules {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.read().remove(project).unwrap_or_default()
    }

    pub fn put_if(
        &self,
        project: &str,
        expected: ProjectRules,
        next: ProjectRules,
    ) -> Result<bool, String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read();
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
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path)
            .map(|()| true)
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
#[path = "rules_tests.rs"]
mod rules_tests;
