use crate::bots_locked as locked;
use crate::bots_ops::{bad, need, store_error, text_of, BotsOps};
use crate::bots_verify_repro::remote::project_organization;
use change_asks::{bare, changed_meanwhile, no_trigger, on_word, power, Widening};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::organizations::PERSONAL_ID;
use notchling_local_api::{ops, ApiError, Caller, Tier};
use notchling_work::bots::issue_policy::Policy;
use notchling_work::bots::review_state::ProjectRepo;
use notchling_work::bots::templates::{self, GRANT_TTL_MS};
use notchling_work::bots::{
    ActiveHours, CatchUp, Level, Overlap, Trigger, TriggerKind, MAX_TRIGGERS,
};
use notchling_work::github::Repo;
use serde_json::{json, Value};

#[path = "change_asks.rs"]
pub(crate) mod change_asks;

const STOP_USAGE: &str = "bots.stop takes {\"project\": text} or {\"all\": true}";
const INSTALL_USAGE: &str = "bots.install takes {\"template\": text, \"project\": text, \"only\": [text]?, \"schedule\": {\"expr\": text, \"tz\": text?}?}";
const TRIGGER_USAGE: &str = "bots.trigger.add takes {\"bot\": text, \"project\": text, \"recipe\": text, \"kind\": \"cron\"|\"at\"|\"event\"|\"manual\", \"expr\": text?, \"tz\": text?, \"at\": ms?, \"event\": text?, \"share\": number?, \"hours\": {\"start\": 0-24, \"end\": 0-24}?}";
const LEVEL_USAGE: &str = "bots.level.set takes {\"project\": text, \"level\": \"active\"|\"review_only\"|\"watch\"|\"off\", \"bot\": text?}";
const SET_USAGE: &str = "projects.set takes {\"project\": text, \"priority\": \"high\"|\"normal\"|\"low\"?, \"level\": text?, \"paused\": bool?, \"repo\": \"owner/name\"?, \"root\": absolute path?, \"issuePolicy\": \"ask\"|\"small\"|\"off\"? (the app only)}";
pub const PRIORITIES: [&str; 3] = ["high", "normal", "low"];
const PROJECT_MAX: usize = 400;

pub(crate) fn project_of(args: &Value, usage: &str) -> Result<String, ApiError> {
    let project = need(args, "project", usage)?;
    if project.chars().count() > PROJECT_MAX {
        return Err(bad("That project name is too long."));
    }
    Ok(project.to_string())
}

pub(crate) fn only_of(args: &Value) -> Result<Vec<String>, ApiError> {
    match args.get("only") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(list)) => list
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| bad(INSTALL_USAGE))
            })
            .collect(),
        Some(_) => Err(bad(INSTALL_USAGE)),
    }
}

pub(crate) fn schedule_trigger(
    bot: &str,
    project: &str,
    recipe: &str,
    schedule: &Value,
    now: i64,
) -> Result<Trigger, ApiError> {
    let (expr, tz) = schedule_parts(schedule);
    let trigger = Trigger {
        id: format!("{project}:{bot}:{recipe}"),
        bot: bot.to_string(),
        project: project.to_string(),
        kind: TriggerKind::Cron { expr, tz },
        recipe: recipe.to_string(),
        active_hours: None,
        overlap: Overlap::Skip,
        catch_up: CatchUp::Merge,
        budget_share: 0,
        on: true,
        since: now,
    };
    notchling_work::bots::validate_trigger(&trigger)
        .map_err(|e| bad(&e.to_string()).with_reason("bad_trigger"))?;
    Ok(trigger)
}

fn schedule_parts(schedule: &Value) -> (String, String) {
    let expr = match schedule {
        Value::String(text) => text.trim().to_string(),
        other => text_of(other, "expr").unwrap_or_default().to_string(),
    };
    let tz = text_of(schedule, "tz").unwrap_or("UTC").to_string();
    (expr, tz)
}

pub(crate) fn normalized_schedule(
    bot: &str,
    project: &str,
    recipe: &str,
    schedule: &Value,
    now: i64,
) -> Result<Value, ApiError> {
    schedule_trigger(bot, project, recipe, schedule, now)?;
    let (expr, tz) = schedule_parts(schedule);
    Ok(json!({"expr": expr, "tz": tz}))
}

fn kind_words(kind: &TriggerKind) -> String {
    match kind {
        TriggerKind::Cron { expr, tz } => format!("cron {expr} {tz}"),
        TriggerKind::OneOff { at } => format!("at {at}"),
        TriggerKind::Event { name } => format!("event {name}"),
        TriggerKind::Manual => "manual".to_string(),
    }
}

pub(crate) fn trigger_words(trigger: &Trigger) -> String {
    let mut words = kind_words(&trigger.kind);
    if trigger.budget_share > 0 {
        words.push_str(&format!(", share {}%", trigger.budget_share));
    }
    if let Some(hours) = trigger.active_hours {
        words.push_str(&format!(
            ", hours {:02}–{:02}",
            hours.start_hour, hours.end_hour
        ));
    }
    words
}

fn trigger_id(bot: &str, project: &str, recipe: &str, now: i64) -> String {
    let digest = sha256_hex(format!("{bot}\0{project}\0{recipe}\0{now}").as_bytes());
    format!("t-{}", &digest[..10])
}

impl BotsOps {
    pub(crate) fn stop(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let all = args.get("all").and_then(Value::as_bool) == Some(true);
        let project = text_of(args, "project");
        match (all, project, self.organization(caller)) {
            (true, None, None) => {
                let count = self.store.set_paused(None, true).map_err(store_error)?;
                let was_on = self.switch.set(false);
                Ok(json!({"stopped": count, "switch": "off", "changed": was_on}))
            }
            (true, None, Some(organization)) => {
                let mut projects: Vec<String> = self
                    .store
                    .list_instances(None, None)
                    .map_err(store_error)?
                    .into_iter()
                    .map(|i| i.project)
                    .collect();
                projects.sort();
                projects.dedup();
                let (mut count, mut cancelled) = (0, 0);
                for project in projects {
                    if self.sees(caller, &project)? {
                        let (paused, ended) = self.stop_one(&project)?;
                        count += paused;
                        cancelled += ended;
                    }
                }
                Ok(json!({
                    "stopped": count,
                    "organization": organization,
                    "cancelled": cancelled,
                }))
            }
            (false, Some(project), _) => {
                self.visible(caller, project)?;
                let (count, cancelled) = self.stop_one(project)?;
                Ok(json!({"stopped": count, "project": project, "cancelled": cancelled}))
            }
            _ => Err(bad(STOP_USAGE)),
        }
    }

    fn stop_one(&self, project: &str) -> Result<(usize, usize), ApiError> {
        let count = self
            .store
            .set_paused(Some(project), true)
            .map_err(store_error)?;
        let cancelled = self
            .stopper
            .get()
            .map(|s| s.stop_project(project))
            .unwrap_or(0);
        Ok((count, cancelled))
    }

    pub(crate) fn hold(&self) -> std::sync::MutexGuard<'_, ()> {
        self.writer.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn install(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let _hold = self.hold();
        self.install_held(caller, args)
    }

    pub(crate) fn install_held(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        crate::consent_ops::ConsentOps::app_only(caller)?;
        self.gate()?;
        let name = need(args, "template", INSTALL_USAGE)?;
        let project = project_of(args, INSTALL_USAGE)?;
        let template = templates::find(name)
            .ok_or_else(|| bad("There is no such template.").with_reason("no_template"))?;
        let only = only_of(args)?;
        if let Some(missing) = only
            .iter()
            .find(|o| !template.bots.iter().any(|b| b.bot == o.as_str()))
        {
            return Err(bad(&format!("The template has no bot {missing}.")).with_reason("no_bot"));
        }
        let chosen = locked::chosen(template, &only)?;
        let organization = text_of(args, "organization").unwrap_or(PERSONAL_ID);
        if self
            .store
            .list_instances(Some(&project), None)
            .map_err(store_error)?
            .iter()
            .any(|i| i.organization != organization)
        {
            return Err(bad(
                "That repository already belongs to a project in another organization.",
            )
            .with_reason("repo_in_other_organization"));
        }
        let card = text_of(args, "cardId").unwrap_or("app").to_string();
        let now = self.now();
        let pairs = template.instances(&project, organization, &chosen.bots);
        let first = template.bots.iter().find(|b| chosen.has(b.bot));
        let scheduled = args.get("schedule").is_some_and(|s| !s.is_null());
        let mut triggers: Vec<Trigger> = template
            .bots
            .iter()
            .filter(|b| chosen.has(b.bot))
            .flat_map(|b| b.triggers(&project, now))
            .collect();
        if let (Some(schedule), Some(first)) =
            (args.get("schedule").filter(|s| !s.is_null()), first)
        {
            let custom = schedule_trigger(first.bot, &project, first.recipe, schedule, now)?;
            let timed =
                |t: &Trigger| t.bot == first.bot && matches!(t.kind, TriggerKind::Cron { .. });
            let at = triggers
                .iter()
                .position(|t| t.recipe == templates::HEADS_RECIPE)
                .or_else(|| triggers.iter().position(timed));
            match at.and_then(|at| triggers.get_mut(at)) {
                Some(found) => found.kind = custom.kind,
                None => triggers.push(custom),
            }
        }
        let mut installed = Vec::new();
        for (instance, mut grant) in pairs {
            grant.card_id = card.clone();
            grant.expires_at = now + GRANT_TTL_MS;
            self.store.upsert_instance(&instance).map_err(store_error)?;
            self.store.upsert_grant(&grant).map_err(store_error)?;
            installed.push(instance.bot);
        }
        let mut trigger_ids = Vec::new();
        for trigger in triggers {
            let known = self
                .store
                .list_triggers(&trigger.bot, &project)
                .map_err(store_error)?
                .into_iter()
                .find(|t| t.id == trigger.id);
            match known {
                None => self.store.add_trigger(&trigger).map_err(store_error)?,
                Some(old) if scheduled && old.kind != trigger.kind => {
                    self.store.set_trigger_kind(&trigger).map_err(store_error)?;
                }
                Some(_) => {}
            }
            trigger_ids.push(trigger.id);
        }
        Ok(chosen.told(
            json!({"installed": installed, "project": project, "template": name,
            "grantExpiresAt": now + GRANT_TTL_MS, "trigger": trigger_ids.first(),
            "triggers": trigger_ids}),
        ))
    }

    pub fn install_for_rule(
        &self,
        caller: &Caller,
        project: &str,
        bot: &str,
    ) -> Result<Value, ApiError> {
        let _hold = self.hold();
        let found = self
            .store
            .list_instances(Some(project), None)
            .map_err(store_error)?;
        let organization = found
            .first()
            .map(|i| i.organization.clone())
            .unwrap_or_else(|| PERSONAL_ID.to_string());
        let has = |t: &templates::Template| t.bots.iter().any(|b| b.bot == bot);
        let template = found
            .iter()
            .filter_map(|i| templates::find(&i.template.id))
            .find(|t| has(t))
            .or_else(|| templates::TEMPLATES.iter().find(|t| has(t)))
            .ok_or_else(|| bad("There is no template with that bot.").with_reason("no_bot"))?;
        self.install_held(
            caller,
            &json!({"template": template.id, "project": project, "only": [bot],
                "organization": organization, "cardId": "rule"}),
        )
    }

    fn known_bot(&self, bot: &str, project: &str) -> Result<(), ApiError> {
        let found = self
            .store
            .list_instances(Some(project), None)
            .map_err(store_error)?;
        if found.iter().any(|i| i.bot == bot) {
            Ok(())
        } else {
            Err(bad("There is no such bot.").with_reason("no_bot"))
        }
    }

    pub(crate) fn trigger_add(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let bot = need(args, "bot", TRIGGER_USAGE)?;
        let project = project_of(args, TRIGGER_USAGE)?;
        let recipe = need(args, "recipe", TRIGGER_USAGE)?;
        if caller.tier != Tier::App {
            self.visible(caller, &project)?;
        }
        self.known_bot(bot, &project)?;
        locked::must_run(bot)?;
        let kind = match text_of(args, "kind").ok_or_else(|| bad(TRIGGER_USAGE))? {
            "cron" => TriggerKind::Cron {
                expr: need(args, "expr", TRIGGER_USAGE)?.to_string(),
                tz: text_of(args, "tz").unwrap_or("UTC").to_string(),
            },
            "at" => TriggerKind::OneOff {
                at: args
                    .get("at")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| bad(TRIGGER_USAGE))?,
            },
            "event" => TriggerKind::Event {
                name: need(args, "event", TRIGGER_USAGE)?.to_string(),
            },
            "manual" => TriggerKind::Manual,
            _ => return Err(bad(TRIGGER_USAGE)),
        };
        let hours = match args.get("hours").filter(|h| !h.is_null()) {
            Some(h) => Some(ActiveHours {
                start_hour: h["start"]
                    .as_u64()
                    .and_then(|v| u8::try_from(v).ok())
                    .ok_or_else(|| bad(TRIGGER_USAGE))?,
                end_hour: h["end"]
                    .as_u64()
                    .and_then(|v| u8::try_from(v).ok())
                    .ok_or_else(|| bad(TRIGGER_USAGE))?,
            }),
            None => None,
        };
        let now = self.now();
        let trigger = Trigger {
            id: trigger_id(bot, &project, recipe, now),
            bot: bot.to_string(),
            project,
            kind,
            recipe: recipe.to_string(),
            active_hours: hours,
            overlap: Overlap::Skip,
            catch_up: CatchUp::Merge,
            budget_share: args
                .get("share")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(0),
            on: true,
            since: now,
        };
        let ids = self.trigger_ids(bot, &trigger.project)?;
        if caller.tier != Tier::App {
            notchling_work::bots::validate_trigger(&trigger)
                .map_err(|e| bad(&e.to_string()).with_reason("bad_trigger"))?;
            let mut apply = bare(args);
            apply["was"] = json!(ids);
            return self.ask_change(
                caller,
                args,
                Widening {
                    op: ops::BOTS_TRIGGER_ADD,
                    project: &trigger.project,
                    bot,
                    apply,
                    text: format!("{bot}: {recipe}: none → {}", trigger_words(&trigger)),
                    fact: None,
                },
            );
        }
        if args
            .get("was")
            .filter(|v| !v.is_null())
            .is_some_and(|was| *was != json!(ids))
        {
            return Err(changed_meanwhile());
        }
        self.store.add_trigger(&trigger).map_err(store_error)?;
        Ok(json!({"id": trigger.id, "max": MAX_TRIGGERS}))
    }

    pub(crate) fn trigger_update(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let id = need(
            args,
            "id",
            "bots.trigger.update takes {\"id\": text, \"on\": bool}",
        )?;
        let on = args
            .get("on")
            .and_then(Value::as_bool)
            .ok_or_else(|| bad("bots.trigger.update takes {\"id\": text, \"on\": bool}"))?;
        if on {
            self.gate()?;
        }
        let owner = self.store.trigger_owner(id).map_err(store_error)?;
        if caller.tier != Tier::App && owner.is_none() {
            return Err(no_trigger());
        }
        if let Some((bot, project)) = &owner {
            if on && locked::must_run(bot).is_err() {
                if caller.tier != Tier::App {
                    self.visible(caller, project)?;
                }
                locked::must_run(bot)?;
            }
            let now_on = self.trigger_on(bot, project, id)?;
            if caller.tier == Tier::App {
                if args
                    .get("was")
                    .and_then(Value::as_bool)
                    .is_some_and(|was| was != now_on)
                {
                    return Err(changed_meanwhile());
                }
            } else if !self.free_for(caller, project, !on || on == now_on)? {
                return self.ask_change(
                    caller,
                    args,
                    Widening {
                        op: ops::BOTS_TRIGGER_UPDATE,
                        project,
                        bot,
                        apply: json!({"id": id, "on": on, "was": now_on}),
                        text: format!("{bot}: {id}: {} → {}", on_word(now_on), on_word(on)),
                        fact: None,
                    },
                );
            }
        }
        self.free_change(caller, args, ops::BOTS_TRIGGER_UPDATE, || {
            if self.store.set_trigger_on(id, on).map_err(store_error)? {
                Ok(json!({"id": id, "on": on}))
            } else {
                Err(no_trigger())
            }
        })
    }

    pub(crate) fn trigger_remove(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let id = need(args, "id", "bots.trigger.remove takes {\"id\": text}")?;
        if caller.tier != Tier::App {
            let (bot, project) = self
                .store
                .trigger_owner(id)
                .map_err(store_error)?
                .ok_or_else(no_trigger)?;
            if !self.free_for(caller, &project, true)? {
                let on = self.trigger_on(&bot, &project, id)?;
                return self.ask_change(
                    caller,
                    args,
                    Widening {
                        op: ops::BOTS_TRIGGER_REMOVE,
                        project: &project,
                        bot: &bot,
                        apply: json!({"id": id}),
                        text: format!("{bot}: {id}: {} → removed", on_word(on)),
                        fact: None,
                    },
                );
            }
        }
        self.free_change(caller, args, ops::BOTS_TRIGGER_REMOVE, || {
            if self.store.remove_trigger(id).map_err(store_error)? {
                if let Some(dispatcher) = self.dispatcher() {
                    dispatcher.forget_skip(id);
                }
                Ok(json!({"removed": true}))
            } else {
                Err(bad("There is no such trigger.").with_reason("no_trigger"))
            }
        })
    }

    pub(crate) fn level_set(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let _hold = self.hold();
        self.gate()?;
        let project = project_of(args, LEVEL_USAGE)?;
        let level = text_of(args, "level")
            .and_then(Level::parse)
            .ok_or_else(|| bad(LEVEL_USAGE))?;
        let bot = text_of(args, "bot");
        if caller.tier != Tier::App {
            self.visible(caller, &project)?;
        }
        let current: Vec<(String, Level)> = self
            .store
            .list_instances(Some(&project), None)
            .map_err(store_error)?
            .into_iter()
            .filter(|i| match bot {
                Some(b) => i.bot == b,
                None => true,
            })
            .map(|i| (i.bot, i.level))
            .collect();
        let left_out = locked::not_raised(&current, level, bot.is_some())?;
        let current: Vec<(String, Level)> = current
            .into_iter()
            .filter(|(b, _)| !left_out.contains(b))
            .collect();
        let was: serde_json::Map<String, Value> = current
            .iter()
            .map(|(b, l)| (b.clone(), json!(l.as_str())))
            .collect();
        if caller.tier == Tier::App {
            if args
                .get("was")
                .filter(|v| !v.is_null())
                .is_some_and(|stored| *stored != Value::Object(was.clone()))
            {
                return Err(changed_meanwhile());
            }
        } else if !current.is_empty() {
            let raises = current.iter().any(|(_, old)| power(level) < power(*old));
            if !self.free_for(caller, &project, !raises)? {
                let text = current
                    .iter()
                    .filter(|(_, old)| *old != level)
                    .map(|(b, old)| format!("{b}: {} → {}", old.as_str(), level.as_str()))
                    .collect::<Vec<_>>()
                    .join(" · ");
                let mut apply = json!({"project": project, "level": level.as_str(), "was": was});
                if let Some(b) = bot {
                    apply["bot"] = json!(b);
                }
                let asked = self.ask_change(
                    caller,
                    args,
                    Widening {
                        op: ops::BOTS_LEVEL_SET,
                        project: &project,
                        bot: bot.unwrap_or(""),
                        apply,
                        text,
                        fact: None,
                    },
                )?;
                return Ok(locked::told(&left_out, asked));
            }
        } else {
            return Err(bad("There is no such bot.").with_reason("no_bot"));
        }
        let done = self.free_change(caller, args, ops::BOTS_LEVEL_SET, || {
            let count = self.set_levels(&current, &project, level)?;
            if count == 0 {
                return Err(bad("There is no such bot.").with_reason("no_bot"));
            }
            Ok(json!({"updated": count, "level": level.as_str()}))
        })?;
        Ok(locked::told(&left_out, done))
    }

    fn set_levels(
        &self,
        bots: &[(String, Level)],
        project: &str,
        level: Level,
    ) -> Result<usize, ApiError> {
        let mut count = 0;
        let mut failed = None;
        for (bot, _) in bots {
            match self.store.set_level(Some(bot), project, level) {
                Ok(saved) => count += saved,
                Err(e) => failed = failed.or(Some(e)),
            }
        }
        if let Some(stopper) = self.stopper.get() {
            stopper.stop_lowered(project);
        }
        failed.map_or(Ok(count), |e| Err(store_error(e)))
    }

    pub(crate) fn projects_set(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let project = project_of(args, SET_USAGE)?;
        if !self.sees(caller, &project)?
            || !self
                .store
                .list_instances(Some(&project), None)
                .map_err(store_error)?
                .iter()
                .any(|_| true)
        {
            return Err(bad("There is no such project.").with_reason("no_project"));
        }
        let priority = text_of(args, "priority");
        let level = text_of(args, "level");
        let paused = args.get("paused").and_then(Value::as_bool);
        let repo = text_of(args, "repo");
        let root = text_of(args, "root");
        let issue_policy = match args.get("issuePolicy") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => Some(Policy::parse(text).ok_or_else(|| bad(SET_USAGE))?),
            Some(_) => return Err(bad(SET_USAGE)),
        };
        if priority.is_none()
            && level.is_none()
            && paused.is_none()
            && repo.is_none()
            && root.is_none()
            && issue_policy.is_none()
        {
            return Err(bad(SET_USAGE));
        }
        let gated = priority.is_some()
            || level.is_some()
            || repo.is_some()
            || root.is_some()
            || paused == Some(false);
        if gated {
            self.gate()?;
        }
        if let Some(p) = priority {
            if !PRIORITIES.contains(&p) {
                return Err(bad(SET_USAGE));
            }
        }
        let level = match level {
            Some(text) => Some(Level::parse(text).ok_or_else(|| bad(SET_USAGE))?),
            None => None,
        };
        let _hold = self.hold();
        if gated {
            self.gate()?;
        }
        let mut levels: Vec<(String, Level)> = Vec::new();
        let mut left_out = Vec::new();
        if let Some(level) = level {
            levels = self
                .store
                .list_instances(Some(&project), None)
                .map_err(store_error)?
                .into_iter()
                .map(|i| (i.bot, i.level))
                .collect();
            left_out = locked::not_raised(&levels, level, false)?;
            levels.retain(|(b, _)| !left_out.contains(b));
        }
        let mapping = self.mapping_of(&project, repo, root)?;
        if let Some(mapping) = &mapping {
            self.store.set_project_repo(mapping).map_err(store_error)?;
        }
        if let Some(p) = priority {
            self.store
                .set_project_priority(&project, p)
                .map_err(store_error)?;
        }
        if let Some(level) = level {
            self.set_levels(&levels, &project, level)?;
        }
        if let Some(paused) = paused {
            self.store
                .set_paused(Some(&project), paused)
                .map_err(store_error)?;
        }
        if let Some(policy) = issue_policy {
            self.store
                .set_issue_policy(&project, policy)
                .map_err(store_error)?;
        }
        Ok(locked::told(
            &left_out,
            json!({"project": project, "priority": priority, "level": level.map(|l| l.as_str()), "paused": paused,
            "issuePolicy": issue_policy.map(Policy::as_str),
            "repo": mapping.as_ref().map(|m| m.repo.clone()), "root": mapping.as_ref().map(|m| m.root.clone())}),
        ))
    }

    fn one_organization(&self, project: &str, repo: &str) -> Result<(), ApiError> {
        let mine = project_organization(&self.store, project);
        let others = self.store.projects_for_repo(repo).map_err(store_error)?;
        if others
            .iter()
            .filter(|other| *other != project)
            .any(|other| project_organization(&self.store, other) != mine)
        {
            return Err(bad(
                "That repository already belongs to a project in another organization.",
            )
            .with_reason("repo_in_other_organization"));
        }
        Ok(())
    }

    pub(crate) fn mapping_of(
        &self,
        project: &str,
        repo: Option<&str>,
        root: Option<&str>,
    ) -> Result<Option<ProjectRepo>, ApiError> {
        if repo.is_none() && root.is_none() {
            return Ok(None);
        }
        let known = self.store.project_repo(project).map_err(store_error)?;
        let repo = match repo {
            Some(text) => Repo::parse(text)
                .map_err(|_| bad("The repository is owner/name.").with_reason("bad_value"))?
                .full(),
            None => known
                .as_ref()
                .map(|k| k.repo.clone())
                .ok_or_else(|| bad("Give the repository too.").with_reason("bad_value"))?,
        };
        self.one_organization(project, &repo)?;
        let root = match root {
            Some(text) if root_ok(text) => text.to_string(),
            Some(_) => return Err(bad("The folder is an absolute path.").with_reason("bad_value")),
            None => known
                .as_ref()
                .map(|k| k.root.clone())
                .ok_or_else(|| bad("Give the folder too.").with_reason("bad_value"))?,
        };
        Ok(Some(ProjectRepo {
            project: project.to_string(),
            repo,
            root,
            trusted: known.map(|k| k.trusted).unwrap_or_default(),
        }))
    }
}

pub(crate) const ROOT_CHARS: usize = 1024;

fn root_ok(text: &str) -> bool {
    std::path::Path::new(text).is_absolute()
        && text.chars().count() <= ROOT_CHARS
        && !text.chars().any(char::is_control)
        && !text.split(std::path::is_separator).any(|part| part == "..")
}
