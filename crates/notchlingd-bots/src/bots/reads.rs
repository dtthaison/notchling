use crate::bots_ops::{bad, need, store_error, text_of, BotsOps};
use crate::bots_recipe::told;
use notchling_local_api::{ApiError, Caller};
use notchling_work::bots::templates::{bot_runs, TEMPLATES};
use notchling_work::bots::{next_fire, Instance, Level, Run, State, Trigger, TriggerKind};
use serde_json::{json, Value};

const GET_USAGE: &str = "bots.get takes {\"bot\": text, \"project\": text}";
const RUNS_MAX: u64 = 100;
const RUNS_DEFAULT: u64 = 20;

pub(crate) fn trigger_json(t: &Trigger, last: Option<i64>, now: i64) -> Value {
    let when = match &t.kind {
        TriggerKind::Cron { expr, tz } => json!({"kind": "cron", "expr": expr, "tz": tz}),
        TriggerKind::OneOff { at } => json!({"kind": "at", "at": at}),
        TriggerKind::Event { name } => json!({"kind": "event", "event": name}),
        TriggerKind::Manual => json!({"kind": "manual"}),
    };
    json!({
        "id": t.id,
        "bot": t.bot,
        "project": t.project,
        "when": when,
        "recipe": t.recipe,
        "hours": t.active_hours.map(|h| json!({"start": h.start_hour, "end": h.end_hour})),
        "share": t.budget_share,
        "on": t.on,
        "lastFiredMs": last,
        "nextMs": if t.on { next_fire(t, now) } else { None },
    })
}

pub(crate) fn run_json(r: &Run) -> Value {
    json!({
        "id": r.id,
        "item": r.item,
        "trigger": r.trigger,
        "machine": r.machine,
        "tool": r.tool,
        "model": r.model,
        "startedMs": r.started,
        "endedMs": r.ended,
        "outcome": r.outcome.map(|o| o.as_str()),
    })
}

impl BotsOps {
    fn instances_for(
        &self,
        caller: &Caller,
        project: Option<&str>,
    ) -> Result<Vec<Instance>, ApiError> {
        let org = self.organization(caller);
        Ok(self
            .store
            .list_instances(project, None)
            .map_err(store_error)?
            .into_iter()
            .filter(|i| org.as_deref().is_none_or(|o| i.organization == o))
            .collect())
    }

    fn instance(&self, caller: &Caller, args: &Value, usage: &str) -> Result<Instance, ApiError> {
        let bot = need(args, "bot", usage)?;
        let project = need(args, "project", usage)?;
        self.instances_for(caller, Some(project))?
            .into_iter()
            .find(|i| i.bot == bot)
            .ok_or_else(|| bad("There is no such bot.").with_reason("no_bot"))
    }

    pub(crate) fn list(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let project = text_of(args, "project");
        let now = self.now();
        let bots: Vec<Value> = self
            .instances_for(caller, project)?
            .iter()
            .map(|i| {
                let paused = self.store.paused(&i.bot, &i.project).unwrap_or(false);
                let mut out = crate::bots_ops::instance_json(i, paused);
                let ends = self
                    .store
                    .live_grants(&i.bot, &i.project, now)
                    .unwrap_or_default()
                    .iter()
                    .map(|g| g.expires_at)
                    .max();
                if let Some(ends) = ends {
                    out["grantEnds"] = json!(ends);
                }
                if let Ok(mapping) = self.store.project_repo(&i.project) {
                    out["hasRepository"] = json!(mapping.is_some());
                }
                if let Ok(policy) = self.store.issue_policy(&i.project) {
                    out["issuePolicy"] = json!(policy.as_str());
                }
                out
            })
            .collect();
        Ok(json!({"bots": bots, "on": self.switch.is_on()}))
    }

    pub(crate) fn get(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let found = self.instance(caller, args, GET_USAGE)?;
        let now = self.now();
        let paused = self
            .store
            .paused(&found.bot, &found.project)
            .map_err(store_error)?;
        let grants: Vec<Value> = self
            .store
            .live_grants(&found.bot, &found.project, now)
            .map_err(store_error)?
            .iter()
            .map(|g| {
                json!({"card": g.card_id, "tools": g.tools, "paths": g.paths,
                    "network": g.network, "commands": g.commands, "expiresAt": g.expires_at})
            })
            .collect();
        let triggers = self
            .store
            .list_triggers(&found.bot, &found.project)
            .map_err(store_error)?;
        let mut out = crate::bots_ops::instance_json(&found, paused);
        out["grants"] = json!(grants);
        out["triggers"] = json!(triggers.len());
        if self.switch.is_on() && found.level != Level::Off && !paused {
            if let Some((at, reason, until)) = self.dispatcher().and_then(|d| {
                if let Some(w) = d.longest_wait(&found.bot, &found.project) {
                    return Some((w.since, w.text, w.until));
                }
                let watched =
                    (found.bot == crate::bots_verify::BOT).then(|| d.verifier_held(&found.project));
                triggers
                    .iter()
                    .filter(|t| t.on)
                    .filter_map(|t| d.hold_of(t))
                    .chain(watched.flatten())
                    .min_by_key(|(at, _)| *at)
                    .map(|(at, reason)| (at, reason, None))
            }) {
                out["heldSinceMs"] = json!(at);
                out["heldReason"] = json!(reason);
                if let Some(until) = until {
                    out["heldUntilMs"] = json!(until);
                }
            }
        }
        let failed = self
            .store
            .last_failed_run(&found.bot, &found.project)
            .map_err(store_error)?;
        out["lastFailedMs"] = json!(failed.as_ref().map(|(at, _)| *at));
        out["lastFailedReason"] = json!(failed
            .as_ref()
            .and_then(|(_, note)| note.as_deref())
            .and_then(told));
        if found.bot == crate::bots_review::BOT {
            let reviewed = self
                .store
                .last_reviewed_ms(&found.project)
                .map_err(store_error)?;
            out["lastReviewedMs"] = json!(reviewed);
        }
        if found.bot == crate::bots_checks::BOT {
            let at = self.checks_at(&found.organization)?;
            let missing = self.checks_lack(at);
            out["checksRun"] = json!({"at": at, "text": at.words(&missing), "missing": missing});
        }
        Ok(out)
    }

    pub(crate) fn triggers(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let found = self.instance(
            caller,
            args,
            "bots.triggers takes {\"bot\": text, \"project\": text}",
        )?;
        let now = self.now();
        let dispatcher = self.dispatcher();
        let mut out = Vec::new();
        for t in self
            .store
            .list_triggers(&found.bot, &found.project)
            .map_err(store_error)?
        {
            let last = self.store.last_fired(&t.id).map_err(store_error)?;
            let mut row = trigger_json(&t, last, now);
            if let Some(run) = self
                .store
                .runs_of_trigger(&t.id, 1)
                .map_err(store_error)?
                .first()
            {
                row["lastRun"] =
                    json!({"startedMs": run.started, "outcome": run.outcome.map(|o| o.as_str())});
            }
            if let Some((at, why)) = dispatcher.as_ref().and_then(|d| d.last_skip(&t)) {
                row["lastSkipMs"] = json!(at);
                row["lastSkipWhy"] = json!(why.name());
            }
            out.push(row);
        }
        Ok(json!({"triggers": out}))
    }

    pub(crate) fn runs(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let bot = text_of(args, "bot");
        let project = text_of(args, "project");
        if let Some(project) = project {
            self.visible(caller, project)?;
        }
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(RUNS_DEFAULT)
            .clamp(1, RUNS_MAX) as u32;
        let runs = self
            .store
            .recent_runs(bot, project, self.organization(caller).as_deref(), limit)
            .map_err(store_error)?;
        let rows: Vec<Value> = runs
            .iter()
            .map(|run| {
                let note = self.store.run_note(&run.id).ok().flatten();
                let mut row = run_json(run);
                row["note"] = json!(note.as_deref().and_then(told));
                row
            })
            .collect();
        Ok(json!({"runs": rows}))
    }

    pub(crate) fn templates(&self) -> Value {
        let list: Vec<Value> = TEMPLATES
            .iter()
            .map(|t| {
                let mut locked = t.bot_names();
                locked.retain(|b| !bot_runs(b));
                json!({"id": t.id, "version": t.version, "level": t.level.as_str(),
                    "bots": t.bot_names(), "cannotRun": locked})
            })
            .collect();
        json!({"templates": list})
    }

    pub(crate) fn projects_list(&self, caller: &Caller) -> Result<Value, ApiError> {
        let mut names: Vec<String> = self
            .instances_for(caller, None)?
            .into_iter()
            .map(|i| i.project)
            .collect();
        names.dedup();
        let mut out = Vec::new();
        for name in names {
            out.push(self.project_json(caller, &name)?);
        }
        Ok(json!({"projects": out}))
    }

    pub(crate) fn projects_get(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let project = need(args, "project", "projects.get takes {\"project\": text}")?;
        if self.instances_for(caller, Some(project))?.is_empty() {
            return Err(bad("There is no such project.").with_reason("no_project"));
        }
        self.project_json(caller, project)
    }

    fn project_json(&self, caller: &Caller, project: &str) -> Result<Value, ApiError> {
        let instances = self.instances_for(caller, Some(project))?;
        let mut paused = false;
        for i in &instances {
            paused |= self.store.paused(&i.bot, &i.project).unwrap_or(false);
        }
        let mapping = self.store.project_repo(project).map_err(store_error)?;
        let items = self
            .store
            .list_items(Some(project), None)
            .map_err(store_error)?;
        let open = items.iter().filter(|i| !i.state.is_terminal()).count();
        let waiting = items
            .iter()
            .filter(|i| matches!(i.state, State::WaitingForYou(_) | State::Proposed))
            .count();
        Ok(json!({
            "project": project,
            "organization": instances.first().map(|i| i.organization.clone()),
            "bots": instances.iter().map(|i| json!({"bot": i.bot, "level": i.level.as_str(), "canRun": bot_runs(&i.bot)})).collect::<Vec<_>>(),
            "priority": self.store.project_priority(project).map_err(store_error)?,
            "paused": paused,
            "planShortcut": self.store.plan_shortcut(project).map_err(store_error)?,
            "issuePolicy": self.store.issue_policy(project).map_err(store_error)?.as_str(),
            "repo": mapping.as_ref().map(|m| m.repo.clone()),
            "root": mapping.as_ref().map(|m| m.root.clone()),
            "items": {"open": open, "waiting": waiting, "total": items.len()},
        }))
    }
}
