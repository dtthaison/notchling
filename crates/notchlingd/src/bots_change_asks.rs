use crate::bots_ops::{bad, refuse, store_error, BotsOps};
use crate::consent_ops::{options, retry_of, Opening};
use crate::setup_cards::{fact, session_of, shown};
use notchling_engine::bots::Level;
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{BotChangeAction, BOT_CHANGE};
use notchling_local_api::{ApiError, Caller, Tier};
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

pub(crate) struct Widening<'a> {
    pub op: &'static str,
    pub project: &'a str,
    pub bot: &'a str,
    pub apply: Value,
    pub text: String,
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
    Level::ALL
        .iter()
        .position(|l| *l == level)
        .unwrap_or(0)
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

    pub(crate) fn ask_change(
        &self,
        caller: &Caller,
        args: &Value,
        w: Widening<'_>,
    ) -> Result<Value, ApiError> {
        let session = session_of(&self.consent.who(caller))?;
        let action = BotChangeAction::BotSettings;
        let digest = sha256_hex(w.apply.to_string().as_bytes());
        let (reason, expires_in_ms, key) = options(args);
        let opening = Opening {
            parts: None,
            kind: BOT_CHANGE,
            target: format!("{}:{}/{}", w.op, w.project, w.bot),
            request: json!({"op": w.op, "action": action, "digest": digest}),
            change: json!({"action": action, "project": w.project, "bot": w.bot,
                "apply": {"op": w.op, "args": w.apply}}),
            facts: json!([fact(
                action.line(),
                json!({"project": w.project, "text": w.text})
            )]),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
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
#[path = "bots_change_asks_tests.rs"]
mod tests;
