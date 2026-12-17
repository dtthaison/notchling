use super::{bad, ChecksAsks};
use crate::checks_ops::{project_path, ChecksOps};
use crate::consent_ops::{retry_of, Opening};
use crate::setup_cards::{dry_run, fact, forbidden, session_of};
use notchling_engine::bots::{BotStore, Level};
use notchling_engine::checks::gate::ProjectGate;
use notchling_engine::checks::rules::{
    self, Inputs, ProjectRules, Rule, RulesStore, BOT_OFF_LEVEL, BOT_ON_LEVEL, HARD_RULE,
};
use notchling_engine::checks::turn_gate::modes;
use notchling_engine::consent::{Consent, CHECKS_APPROVE};
use notchling_engine::contract::Registry;
use notchling_engine::delivery::config;
use notchling_local_api::{ops, AgentIdentity, ApiError, Caller};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

pub const REVIEWER: &str = "reviewer";
pub const VERIFIER: &str = "verifier";
pub const USAGE: &str =
    "projects.rules takes {\"project\": a project's name or an absolute project folder}";
pub const SET_USAGE: &str = "projects.rules.request_set takes {\"project\", \"rule\": proven, person, grader, doors or corrections (or 1 to 5), \"on\": true or false, \"expected\"?: true or false, \"reason\"?, \"key\"?, \"dryRun\"?}";
pub const HARD: &str = "Agents never merge, deploy or touch production. That rule has no switch.";
const UNKNOWN: &str =
    "There is no such rule. The rules are proven, person, grader, doors and corrections (1 to 5).";
const NO_PROJECT: &str =
    "There is no such project. Give a project's name or an absolute project folder.";
const NO_FOLDER: &str = "That rule needs the project's folder, and this project has none.";
const NO_BOTS: &str = "That rule needs the project's bots, and this project has none.";
const DOORS: &str = "One-way doors live in the repository's .notchling/delivery.json. Change them with notchling delivery config propose.";
const NO_CHANGE: &str = "That rule is set that way already, so there is nothing to change.";
const STALE: &str = "That rule changed while this was asked. Read it again and retry.";
const NO_BOT: &str =
    "That bot isn't set up for this project. Add it with notchling bot install first.";

pub trait RulesBots: Send + Sync {
    fn find(&self, project: &str, folder: Option<&str>) -> Option<(String, Option<String>)>;
    fn level(&self, project: &str, bot: &str) -> Option<String>;
    fn set_level(&self, project: &str, bot: &str, level: &str) -> Result<usize, String>;
}

pub struct StoreBots {
    pub store: Arc<BotStore>,
}

impl StoreBots {
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .store
            .list_instances(None, None)
            .unwrap_or_default()
            .into_iter()
            .map(|i| i.project)
            .collect();
        names.sort();
        names.dedup();
        names
    }

    fn root(&self, name: &str) -> Option<String> {
        self.store
            .project_repo(name)
            .ok()
            .flatten()
            .map(|r| r.root)
            .filter(|r| !r.is_empty())
    }
}

impl RulesBots for StoreBots {
    fn find(&self, project: &str, folder: Option<&str>) -> Option<(String, Option<String>)> {
        let names = self.names();
        match folder {
            Some(folder) => names.into_iter().find_map(|name| {
                let root = self.root(&name)?;
                same_folder(&root, folder).then_some((name, Some(root)))
            }),
            None => names.into_iter().find(|n| n == project).map(|name| {
                let root = self.root(&name);
                (name, root)
            }),
        }
    }

    fn level(&self, project: &str, bot: &str) -> Option<String> {
        self.store
            .list_instances(Some(project), None)
            .ok()?
            .into_iter()
            .find(|i| i.bot == bot)
            .map(|i| i.level.as_str().to_string())
    }

    fn set_level(&self, project: &str, bot: &str, level: &str) -> Result<usize, String> {
        let level = Level::parse(level).ok_or_else(|| format!("no level {level}"))?;
        self.store
            .set_level(Some(bot), project, level)
            .map_err(|e| format!("{e:?}"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub label: String,
    pub folder: Option<String>,
    pub bots: Option<String>,
}

fn canonical(path: &str) -> String {
    std::fs::canonicalize(path)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| path.to_string())
}

fn same_folder(a: &str, b: &str) -> bool {
    canonical(a) == canonical(b)
}

fn on_word(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
}

pub fn is_hard(text: &str) -> bool {
    let word = text.trim().to_ascii_lowercase().replace('-', "_");
    word == HARD_RULE
        || ["0", "never_merge", "merge", "deploy", "production", "hard"].contains(&word.as_str())
}

pub fn rule_of(args: &Value) -> Result<Rule, ApiError> {
    let text = match args.get("rule") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => return Err(bad(SET_USAGE)),
    };
    if let Some(rule) = Rule::parse(&text) {
        return Ok(rule);
    }
    if is_hard(&text) {
        return Err(forbidden(HARD, "hard_rule"));
    }
    Err(bad(UNKNOWN).with_reason("unknown_rule"))
}

pub fn on_of(args: &Value, field: &str) -> Result<Option<bool>, ApiError> {
    match args.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(on)) => Ok(Some(*on)),
        Some(Value::String(s)) if s == "on" => Ok(Some(true)),
        Some(Value::String(s)) if s == "off" => Ok(Some(false)),
        Some(_) => Err(bad(SET_USAGE)),
    }
}

pub fn doors_on(folder: &str) -> bool {
    let text = std::fs::read_to_string(Path::new(folder).join(config::FILE)).ok();
    let loaded = config::load(text.as_deref());
    loaded.state == config::State::Valid && !loaded.config.tiers.t2.is_empty()
}

fn owns(who: &AgentIdentity, folder: &str) -> bool {
    who.folder
        .as_deref()
        .filter(|f| Path::new(f).is_absolute())
        .and_then(|f| {
            crate::checks_gate::project_of(Path::new(f)).or_else(|| std::fs::canonicalize(f).ok())
        })
        .is_some_and(|root| same_folder(&root.display().to_string(), folder))
}

impl ChecksOps {
    pub fn link_rules_bots(&self, bots: Arc<dyn RulesBots>) {
        let _ = self.rules_bots.set(bots);
    }

    fn rules_store(&self) -> Option<RulesStore> {
        self.mistakes.data_dir.as_deref().map(RulesStore::new)
    }

    pub(crate) fn rules_place(&self, args: &Value) -> Result<Place, ApiError> {
        let text = args
            .get("project")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| bad(USAGE))?;
        let bots = self.rules_bots.get();
        if Path::new(text).is_absolute() {
            let folder = project_path(&json!({ "path": text }))?.map(|p| p.display().to_string());
            let found = folder
                .as_deref()
                .and_then(|f| bots.and_then(|b| b.find(text, Some(f))));
            return Ok(Place {
                label: folder.clone().unwrap_or_else(|| text.to_string()),
                folder,
                bots: found.map(|(name, _)| name),
            });
        }
        let (name, root) = bots
            .and_then(|b| b.find(text, None))
            .ok_or_else(|| bad(NO_PROJECT).with_reason("no_project"))?;
        let folder = root
            .filter(|r| Path::new(r).is_absolute())
            .map(|r| canonical(&r));
        Ok(Place {
            label: name.clone(),
            folder,
            bots: Some(name),
        })
    }

    fn rules_gate(&self, place: &Place) -> Result<Option<ProjectGate>, ApiError> {
        match &place.folder {
            Some(folder) => self.gate_settings_of(folder).map(Some),
            None => Ok(None),
        }
    }

    pub(crate) fn rules_inputs(&self, place: &Place) -> Result<Inputs, ApiError> {
        let gate = self.rules_gate(place)?.unwrap_or_default();
        let mistakes = match (&place.folder, self.rules_store()) {
            (Some(folder), Some(store)) => store.get(folder).mistakes,
            _ => None,
        };
        let level = |bot: &str| {
            let project = place.bots.as_deref()?;
            self.rules_bots.get()?.level(project, bot)
        };
        Ok(Inputs {
            gate_on: gate.on,
            reviewer: level(REVIEWER),
            verifier: level(VERIFIER),
            doors: place.folder.as_deref().is_some_and(doors_on),
            mistakes,
        })
    }

    pub(crate) fn rules_read(&self, args: &Value) -> Result<Value, ApiError> {
        let place = self.rules_place(args)?;
        let inputs = self.rules_inputs(&place)?;
        let gate = self.rules_gate(&place)?;
        Ok(json!({
            "project": place.label,
            "folder": place.folder,
            "botProject": place.bots,
            "rules": rules::rows(&inputs, &Registry::standard()),
            "hardRule": {"id": HARD_RULE, "on": true, "switch": false},
            "gateTools": modes(gate.as_ref()),
        }))
    }

    pub(crate) fn rules_set(&self, args: &Value) -> Result<Value, ApiError> {
        let place = self.rules_place(args)?;
        let rule = rule_of(args)?;
        let on = on_of(args, "on")?.ok_or_else(|| bad(SET_USAGE))?;
        let before = self.rules_inputs(&place)?;
        if let Some(was) = on_of(args, "was")? {
            if before.on(rule) != was {
                return Err(bad(STALE).with_reason("stale"));
            }
        }
        self.flip(&place, rule, on)?;
        let after = self.rules_inputs(&place)?;
        Ok(json!({
            "project": place.label,
            "rule": rules::row(rule, &after, &Registry::standard()),
        }))
    }

    fn flip(&self, place: &Place, rule: Rule, on: bool) -> Result<(), ApiError> {
        let folder = || {
            place
                .folder
                .clone()
                .ok_or_else(|| bad(NO_FOLDER).with_reason("not_linked"))
        };
        match rule {
            Rule::Proven => {
                let folder = folder()?;
                let before = self.gate_settings_of(&folder)?;
                self.gate_set_if(&folder, &before, &json!({"path": folder, "on": on}))
                    .map(|_| ())
            }
            Rule::Corrections => {
                let folder = folder()?;
                let store = self
                    .rules_store()
                    .ok_or_else(|| ApiError::internal("checks has no data folder"))?;
                let before = store.get(&folder);
                let next = ProjectRules { mistakes: Some(on) };
                if store
                    .put_if(&folder, before, next)
                    .map_err(ApiError::internal)?
                {
                    Ok(())
                } else {
                    Err(bad(STALE).with_reason("stale"))
                }
            }
            Rule::Person | Rule::Grader => {
                let project = place
                    .bots
                    .clone()
                    .ok_or_else(|| bad(NO_BOTS).with_reason("not_linked"))?;
                let bots = self
                    .rules_bots
                    .get()
                    .ok_or_else(|| bad(NO_BOTS).with_reason("not_linked"))?;
                let bot = if rule == Rule::Person {
                    REVIEWER
                } else {
                    VERIFIER
                };
                let level = if on { BOT_ON_LEVEL } else { BOT_OFF_LEVEL };
                match bots
                    .set_level(&project, bot, level)
                    .map_err(ApiError::internal)?
                {
                    0 => Err(bad(NO_BOT).with_reason("no_bot")),
                    _ => Ok(()),
                }
            }
            Rule::Doors => Err(bad(DOORS).with_reason("not_settable")),
        }
    }
}

impl ChecksAsks {
    pub(super) fn rules_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        session_of(&who)?;
        let rule = rule_of(args)?;
        let on = on_of(args, "on")?.ok_or_else(|| bad(SET_USAGE))?;
        let place = self.checks.rules_place(args)?;
        if !rule.settable() {
            return Err(bad(DOORS).with_reason("not_settable"));
        }
        let before = self.checks.rules_inputs(&place)?.on(rule);
        if let Some(expected) = on_of(args, "expected")? {
            if expected != before {
                return Err(bad(STALE).with_reason("stale"));
            }
        }
        if before == on {
            return Err(bad(NO_CHANGE).with_reason("no_change"));
        }
        let project = args["project"].clone();
        let inner = json!({"project": project, "rule": rule.id(), "on": on, "was": before});
        let row = json!({
            "rule": rule.id(),
            "number": rule.number(),
            "feature": rule.feature().id(),
            "from": on_word(before),
            "to": on_word(on),
        });
        let own = place.folder.as_deref().is_some_and(|f| owns(&who, f));
        if rule.free(on) && own {
            if dry_run(args) {
                return Ok(
                    json!({"dryRun": true, "op": ops::PROJECTS_RULES_REQUEST_SET,
                    "would": "apply", "change": row, "error": null}),
                );
            }
            let reply = self.checks.rules_set(&inner)?;
            return Ok(json!({"free": true, "state": "applied", "change": row,
                "rule": reply["rule"]}));
        }
        let request = json!({"op": ops::PROJECTS_RULES_REQUEST_SET, "project": place.label,
            "rule": rule.id(), "on": on});
        let line = if on {
            "consent-checks-rule-on"
        } else {
            "consent-checks-rule-off"
        };
        self.open_card(
            caller,
            args,
            ops::PROJECTS_RULES_REQUEST_SET,
            Opening {
                parts: None,
                kind: CHECKS_APPROVE,
                target: format!("{}#rule-{}", place.label, rule.id()),
                request,
                change: json!({
                    "action": "rule_set",
                    "project": place.label,
                    "place": project,
                    "rule": rule.id(),
                    "before": before,
                    "changes": [row],
                    "apply": {"op": ops::PROJECTS_RULES_SET, "args": inner},
                }),
                facts: json!([fact(
                    line,
                    json!({"project": place.label, "rule": rule.id()})
                )]),
                reason: None,
                expires_in_ms: None,
                key: None,
                retry_of: retry_of(args),
            },
        )
    }

    pub(super) fn rule_set_fits(&self, row: &Consent) -> Result<(), String> {
        let rule = row.change["rule"]
            .as_str()
            .and_then(Rule::parse)
            .ok_or("that is not a rule request")?;
        let place = self
            .checks
            .rules_place(&json!({"project": row.change["place"]}))
            .map_err(|e| e.message)?;
        let now = self
            .checks
            .rules_inputs(&place)
            .map_err(|e| e.message)?
            .on(rule);
        if json!(now) == row.change["before"] {
            Ok(())
        } else {
            Err("the rule changed since the card was shown".to_string())
        }
    }
}

#[cfg(test)]
#[path = "projects_rules_tests.rs"]
mod projects_rules_tests;
