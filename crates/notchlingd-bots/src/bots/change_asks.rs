use crate::bots_asks::KEY_REUSED;
use crate::bots_ops::{bad, refuse, store_error, BotsOps};
use crate::consent_ops::{options, retry_of, ConsentOps, Opening};
use crate::setup_cards::{dry_run, fact, session_of, shown};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{BotChangeAction, BOT_CHANGE};
use notchling_local_api::{ApiError, Caller, Tier};
use notchling_work::bots::Level;
use serde_json::{json, Value};
use std::path::Path;

const CHANGES_PER_DAY: u32 = 20;
const ASK_KEYS: [&str; 7] = [
    "consent",
    "reason",
    "key",
    "dryRun",
    "expiresInMs",
    "retryOf",
    "cardId",
];

pub(crate) fn would_apply(op: &str) -> Value {
    json!({"dryRun": true, "op": op, "would": "apply", "free": true,
        "state": "dry_run", "error": null})
}

pub(crate) fn would_ask(
    consent: &ConsentOps,
    op: &str,
    opening: &Opening,
) -> Result<Value, ApiError> {
    let request = consent.would(opening)?;
    Ok(json!({"dryRun": true, "op": op, "would": "ask",
        "change": opening.change, "request": request, "error": null}))
}

pub(crate) struct Widening<'a> {
    pub op: &'static str,
    pub project: &'a str,
    pub bot: &'a str,
    pub apply: Value,
    pub text: String,
    pub fact: Option<Value>,
}

pub(crate) fn freed(mut out: Value, state: &str) -> Value {
    if let Some(map) = out.as_object_mut() {
        map.insert("free".into(), json!(true));
        map.insert("state".into(), json!(state));
    }
    out
}

pub(crate) fn bare(args: &Value) -> Value {
    let mut out = args.clone();
    if let Some(map) = out.as_object_mut() {
        for key in ASK_KEYS {
            map.remove(key);
        }
    }
    out
}

pub(crate) fn power(level: Level) -> usize {
    Level::ALL.iter().position(|l| *l == level).unwrap_or(0)
}

pub(crate) fn on_word(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
}

pub(crate) fn changed_meanwhile() -> ApiError {
    refuse(
        "The bot changed since this card was opened. Ask again.",
        "settings_changed",
    )
}

pub(crate) fn no_trigger() -> ApiError {
    bad("There is no such trigger.").with_reason("no_trigger")
}

impl BotsOps {
    pub(crate) fn own_project(&self, caller: &Caller, project: &str) -> Result<bool, ApiError> {
        if caller.tier == Tier::App {
            return Ok(true);
        }
        self.visible(caller, project)?;
        let Some(folder) = self.consent.who(caller).folder else {
            return Ok(false);
        };
        let root = self
            .store
            .project_repo(project)
            .map_err(store_error)?
            .map(|r| r.root)
            .unwrap_or_default();
        Ok(!root.is_empty() && Path::new(&folder).starts_with(Path::new(&root)))
    }

    pub(crate) fn free_for(
        &self,
        caller: &Caller,
        project: &str,
        narrows: bool,
    ) -> Result<bool, ApiError> {
        if caller.tier == Tier::App {
            return Ok(true);
        }
        let own = self.own_project(caller, project)?;
        Ok(narrows && own)
    }

    pub(crate) fn trigger_on(&self, bot: &str, project: &str, id: &str) -> Result<bool, ApiError> {
        self.store
            .list_triggers(bot, project)
            .map_err(store_error)?
            .into_iter()
            .find(|t| t.id == id)
            .map(|t| t.on)
            .ok_or_else(no_trigger)
    }

    pub(crate) fn trigger_ids(&self, bot: &str, project: &str) -> Result<Vec<String>, ApiError> {
        let mut ids: Vec<String> = self
            .store
            .list_triggers(bot, project)
            .map_err(store_error)?
            .into_iter()
            .map(|t| t.id)
            .collect();
        ids.sort();
        Ok(ids)
    }

    pub(crate) fn own_projects(&self, caller: &Caller) -> Result<Vec<String>, ApiError> {
        let mut names: Vec<String> = self
            .store
            .list_instances(None, None)
            .map_err(store_error)?
            .into_iter()
            .map(|i| i.project)
            .collect();
        names.sort();
        names.dedup();
        let mut own = Vec::new();
        for name in names {
            if self.sees(caller, &name)? && self.own_project(caller, &name)? {
                own.push(name);
            }
        }
        Ok(own)
    }

    pub(crate) fn free_change(
        &self,
        caller: &Caller,
        args: &Value,
        op: &str,
        run: impl FnOnce() -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        if caller.tier == Tier::App {
            return run();
        }
        if dry_run(args) {
            return Ok(would_apply(op));
        }
        Ok(freed(run()?, "applied"))
    }

    pub(crate) fn ask_change(
        &self,
        caller: &Caller,
        args: &Value,
        w: Widening<'_>,
    ) -> Result<Value, ApiError> {
        let session = session_of(&self.consent.who(caller))?;
        let action = BotChangeAction::BotSettings;
        let digest = sha256_hex(w.apply.to_string().as_bytes());
        let request = json!({"op": w.op, "action": action, "digest": digest});
        let (reason, expires_in_ms, key) = options(args);
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, BOT_CHANGE, key)? {
                    Some(first) if first.request == request => {
                        return Ok(shown(&self.consent, &first))
                    }
                    Some(_) => return Err(bad(KEY_REUSED).with_reason("key_reused")),
                    None => {}
                }
            }
        }
        let shown_fact = w
            .fact
            .unwrap_or_else(|| fact(action.line(), json!({"project": w.project, "text": w.text})));
        let opening = Opening {
            parts: None,
            kind: BOT_CHANGE,
            target: format!("{}:{}/{}", w.op, w.project, w.bot),
            request,
            change: json!({"action": action, "project": w.project, "bot": w.bot,
                "apply": {"op": w.op, "args": w.apply}}),
            facts: json!([shown_fact]),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            return would_ask(&self.consent, w.op, &opening);
        }
        if !self
            .store
            .take_quota(
                &format!("session:{session}"),
                "bot_settings",
                CHANGES_PER_DAY,
                self.now(),
            )
            .map_err(store_error)?
        {
            return Err(refuse("Too many bot change requests today.", "cap")
                .with_field("capPerDay", json!(CHANGES_PER_DAY)));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }
}

#[cfg(test)]
#[path = "change_asks_tests.rs"]
mod tests;
