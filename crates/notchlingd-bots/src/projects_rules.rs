use super::{bad, ChecksAsks, KEY_REUSED};
use crate::checks_ops::{project_path, ChecksOps};
use crate::consent_ops::{options, retry_of, Opening};
use crate::setup_cards::{dry_run, fact, forbidden, session_of, shown};
use notchling_engine::consent::{Consent, CHECKS_APPROVE};
use notchling_engine::contract::Registry;
use notchling_local_api::{ops, AgentIdentity, ApiError, Caller};
use notchling_work::bots::{templates, BotStore, Level};
use notchling_work::checks::gate::ProjectGate;
use notchling_work::checks::rules::{
    self, Inputs, ProjectRules, Replay, Rule, RulesStore, BOT_OFF_LEVEL, BOT_ON_LEVEL, HARD_RULE,
};
use notchling_work::checks::turn_gate_judge::modes;
use notchling_work::delivery::config;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, OnceLock};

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
const SETUP_GONE: &str =
    "Checks for this project aren't approved any more, so set them up again first.";
const NO_BOT: &str =
    "That bot isn't set up for this project. Add it with notchling bot install first.";

const NO_INSTALL: &str = "Bots can't be added right now. Try again when Notchling has started.";

pub type Installer = Arc<dyn Fn(&str, &str) -> Result<(), String> + Send + Sync>;

pub trait RulesBots: Send + Sync {
    fn find(&self, project: &str, folder: Option<&str>) -> Option<(String, Option<String>)>;
    fn level(&self, project: &str, bot: &str) -> Option<String>;
    fn set_level(&self, project: &str, bot: &str, level: &str) -> Result<usize, String>;
    fn install(&self, project: &str, bot: &str) -> Result<(), String>;
    fn grant_live(&self, project: &str, bot: &str) -> bool;
    fn set_triggers(&self, _project: &str, _bot: &str, _on: bool) -> Result<(), String> {
        Ok(())
    }
}

pub struct StoreBots {
    pub store: Arc<BotStore>,
    pub installer: OnceLock<Installer>,
}

impl StoreBots {
    pub fn new(store: Arc<BotStore>) -> StoreBots {
        StoreBots {
            store,
            installer: OnceLock::new(),
        }
    }

    pub fn bind_installer(&self, installer: Installer) {
        let _ = self.installer.set(installer);
    }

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

    fn install(&self, project: &str, bot: &str) -> Result<(), String> {
        let installer = self.installer.get().ok_or_else(|| NO_INSTALL.to_string())?;
        installer(project, bot)
    }

    fn grant_live(&self, project: &str, bot: &str) -> bool {
        self.store
            .live_grants(bot, project, crate::acting_ops::now_ms())
            .map(|grants| !grants.is_empty())
            .unwrap_or(true)
    }

    fn set_triggers(&self, project: &str, bot: &str, on: bool) -> Result<(), String> {
        let Some(spec) = templates::TEMPLATES
            .iter()
            .flat_map(|t| t.bots.iter())
            .find(|b| b.bot == bot)
        else {
            return Ok(());
        };
        let have = self
            .store
            .list_triggers(bot, project)
            .map_err(|e| format!("{e:?}"))?;
        for trigger in spec.triggers(project, crate::acting_ops::now_ms()) {
            let same: Vec<_> = have.iter().filter(|t| t.recipe == trigger.recipe).collect();
            if same.is_empty() && on {
                self.store
                    .add_trigger(&trigger)
                    .map_err(|e| format!("{e:?}"))?;
            }
            for found in same.into_iter().filter(|t| t.on != on) {
                self.store
                    .set_trigger_on(&found.id, on)
                    .map_err(|e| format!("{e:?}"))?;
            }
        }
        Ok(())
    }
}

pub fn inside_app() -> Caller {
    Caller {
        tier: notchling_local_api::Tier::App,
        client: notchling_local_api::ClientKind::App,
        peer: None,
        pid: Some(std::process::id()),
    }
}

pub fn missing_bot(inputs: &Inputs, rule: Rule) -> Option<&'static str> {
    let level = match rule {
        Rule::Person => inputs.reviewer.as_ref(),
        Rule::Grader => inputs.verifier.as_ref(),
        _ => return None,
    };
    level.is_none().then(|| rules::bot_of(rule)).flatten()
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

fn refuse_broken(inputs: &Inputs, rule: Rule) -> Result<(), ApiError> {
    if inputs.broken(rule) {
        return Err(bad(rules::BROKEN).with_reason("broken"));
    }
    Ok(())
}

fn owns(who: &AgentIdentity, folder: &str) -> bool {
    who.folder
        .as_deref()
        .filter(|f| Path::new(f).is_absolute())
        .and_then(|f| {
            crate::checks_gate::project_of(Path::new(f)).or_else(|| std::fs::canonicalize(f).ok())
        })
        .map(|found| crate::checks_projects::project_root(&found))
        .is_some_and(|root| same_folder(&root.display().to_string(), folder))
}

impl ChecksOps {
    pub fn link_rules_bots(&self, bots: Arc<dyn RulesBots>) {
        let _ = self.rules_bots.set(bots);
    }

    fn rules_store(&self) -> Option<Arc<RulesStore>> {
        self.mistakes.rules.clone()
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
        let key = place.folder.as_deref().and_then(rules::root_key);
        let stored = match (key, self.rules_store()) {
            (Some(key), Some(store)) => store.get(&key).map(|r| r.mistakes),
            _ => Ok(None),
        };
        let mistakes_broken = stored.is_err();
        let mistakes = stored.unwrap_or(None);
        let level = |bot: &str| {
            let project = place.bots.as_deref()?;
            self.rules_bots.get()?.level(project, bot)
        };
        let reviewer = level(REVIEWER);
        let verifier = level(VERIFIER);
        let expired = |bot: &str, level: &Option<String>| {
            let (Some(project), Some(bots)) = (place.bots.as_deref(), self.rules_bots.get()) else {
                return false;
            };
            rules::bot_on(level.as_deref()) && !bots.grant_live(project, bot)
        };
        Ok(Inputs {
            gate_on: gate.on,
            reviewer_expired: expired(REVIEWER, &reviewer),
            verifier_expired: expired(VERIFIER, &verifier),
            reviewer,
            verifier,
            doors: place.folder.as_deref().is_some_and(doors_on),
            mistakes,
            mistakes_broken,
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
        refuse_broken(&before, rule)?;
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
                let key = rules::root_key(&folder)
                    .ok_or_else(|| bad(NO_FOLDER).with_reason("not_linked"))?;
                let store = self
                    .rules_store()
                    .ok_or_else(|| ApiError::internal("checks has no data folder"))?;
                let before = store.get(&key).map_err(ApiError::internal)?;
                let next = ProjectRules {
                    mistakes: (!on).then_some(false),
                };
                if store
                    .put_if(&key, before, next)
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
                let mut changed = bots
                    .set_level(&project, bot, level)
                    .map_err(ApiError::internal)?;
                if changed == 0 && on {
                    bots.install(&project, bot)
                        .map_err(|e| bad(&e).with_reason("install_failed"))?;
                    changed = bots
                        .set_level(&project, bot, level)
                        .map_err(ApiError::internal)?;
                }
                if changed == 0 {
                    return Err(bad(NO_BOT).with_reason("no_bot"));
                }
                if rule == Rule::Grader {
                    bots.set_triggers(&project, bot, on)
                        .map_err(ApiError::internal)?;
                }
                Ok(())
            }
            Rule::Doors => Err(bad(DOORS).with_reason("not_settable")),
        }
    }
}

impl ChecksAsks {
    fn rules_replayed(
        &self,
        caller: &Caller,
        who: &str,
        key: Option<&str>,
        request: &Value,
        folder: &str,
    ) -> Result<Option<Value>, ApiError> {
        let Some(key) = key.filter(|k| !k.is_empty()) else {
            return Ok(None);
        };
        if let Some(store) = self.checks.rules_store() {
            match store.replayed(who, key, request) {
                Replay::Same(reply) => return Ok(Some(reply)),
                Replay::Reused => return Err(bad(KEY_REUSED).with_reason("key_reused")),
                Replay::New => {}
            }
        }
        let wants_setup = request["rule"] == Rule::Proven.id() && request["on"] == true;
        let setup = format!("{folder}#setup");
        match self.consent.earlier(caller, CHECKS_APPROVE, key)? {
            Some(first) if first.request == *request || (wants_setup && first.target == setup) => {
                Ok(Some(shown(&self.consent, &first)))
            }
            Some(_) => Err(bad(KEY_REUSED).with_reason("key_reused")),
            None => Ok(None),
        }
    }

    fn setup_ready(&self, root: &Path) -> Result<bool, ApiError> {
        let (loaded, _) = self.checks.nightly.configuration(root);
        let missing = self.missing(root, &loaded, None, None)?;
        Ok(missing.sets.is_empty() && !missing.hook)
    }

    pub(super) fn rules_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        session_of(&who)?;
        let rule = rule_of(args)?;
        let on = on_of(args, "on")?.ok_or_else(|| bad(SET_USAGE))?;
        let place = self.checks.rules_place(args)?;
        if !rule.settable() {
            return Err(bad(DOORS).with_reason("not_settable"));
        }
        let folder = place
            .folder
            .clone()
            .ok_or_else(|| bad(NO_FOLDER).with_reason("not_linked"))?;
        let request = json!({"op": ops::PROJECTS_RULES_REQUEST_SET, "project": folder,
            "rule": rule.id(), "on": on});
        let (_, _, key) = options(args);
        let by = who.session.clone().unwrap_or_default();
        if !dry_run(args) {
            if let Some(first) =
                self.rules_replayed(caller, &by, key.as_deref(), &request, &folder)?
            {
                return Ok(first);
            }
        }
        let inputs = self.checks.rules_inputs(&place)?;
        refuse_broken(&inputs, rule)?;
        let before = inputs.on(rule);
        if let Some(expected) = on_of(args, "expected")? {
            if expected != before {
                return Err(bad(STALE).with_reason("stale"));
            }
        }
        if before == on {
            return Err(bad(NO_CHANGE).with_reason("no_change"));
        }
        let root = Path::new(&folder);
        let ready = rule != Rule::Proven || !on || self.setup_ready(root)?;
        if !ready {
            let (loaded, _) = self.checks.nightly.configuration(root);
            return self.setup_for(caller, args, root, &loaded);
        }
        let inner = json!({"project": folder, "rule": rule.id(), "on": on, "was": before});
        let row = json!({
            "rule": rule.id(),
            "number": rule.number(),
            "feature": rule.feature().id(),
            "from": on_word(before),
            "to": on_word(on),
        });
        if rule.free(on) && owns(&who, &folder) {
            if dry_run(args) {
                return Ok(
                    json!({"dryRun": true, "op": ops::PROJECTS_RULES_REQUEST_SET,
                    "would": "apply", "change": row, "error": null}),
                );
            }
            let reply = self.checks.rules_set(&inner)?;
            let reply = json!({"free": true, "state": "applied", "change": row,
                "folder": folder, "rule": reply["rule"]});
            if let (Some(store), Some(key)) = (
                self.checks.rules_store(),
                key.as_deref().filter(|k| !k.is_empty()),
            ) {
                store.remember(&by, key, &request, &reply);
            }
            return Ok(reply);
        }
        let line = if on {
            "consent-checks-rule-on"
        } else {
            "consent-checks-rule-off"
        };
        let adds = on.then(|| missing_bot(&inputs, rule)).flatten();
        let mut facts = vec![fact(
            line,
            json!({"project": place.label, "rule": rule.id()}),
        )];
        if let Some(bot) = adds {
            facts.push(fact(
                "consent-checks-rule-adds-bot",
                json!({"project": place.label, "bot": bot}),
            ));
        }
        self.open_card(
            caller,
            args,
            ops::PROJECTS_RULES_REQUEST_SET,
            Opening {
                parts: None,
                kind: CHECKS_APPROVE,
                target: format!("{folder}#rule-{}", rule.id()),
                request,
                change: json!({
                    "action": "rule_set",
                    "project": place.label,
                    "folder": folder,
                    "place": folder,
                    "rule": rule.id(),
                    "on": on,
                    "before": before,
                    "changes": [row],
                    "installs": adds.map(|bot| vec![bot]).unwrap_or_default(),
                    "apply": {"op": ops::PROJECTS_RULES_SET, "args": inner},
                }),
                facts: Value::Array(facts),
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
        if json!(now) != row.change["before"] {
            return Err("the rule changed since the card was shown".to_string());
        }
        let turns_on = row.change["on"].as_bool() == Some(true);
        if rule == Rule::Proven && turns_on {
            let folder = place.folder.as_deref().ok_or(NO_FOLDER)?;
            if !self.setup_ready(Path::new(folder)).map_err(|e| e.message)? {
                return Err(SETUP_GONE.to_string());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "projects_rules_tests.rs"]
mod projects_rules_tests;
