use notchling_kit::Ink;
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::{json, Value};

use super::assistant::BotRow;
use crate::acting::Request;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SecretRule {
    pub entry: String,
    pub connector: String,
    pub until: Option<i64>,
    pub last_use: Option<i64>,
    pub uses_this_week: u64,
    pub owner_only: bool,
    pub tainted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PendingShare {
    pub entry: String,
    pub connector: String,
    pub days: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Secrets {
    pub rules: Vec<SecretRule>,
    pub owned: Vec<String>,
    pub pending: Vec<PendingShare>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WhoUses {
    pub owner_bot: Option<String>,
    pub lines: Vec<String>,
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_owned()
}

pub fn secrets_request(bot: &BotRow) -> Request {
    Request {
        op: ops::BOTS_SECRET_LIST,
        args: json!({"bot": bot.bot, "organization": bot.organization}),
    }
}

pub fn revoke_request(bot: &BotRow, entry: &str) -> Request {
    Request {
        op: ops::BOTS_SECRET_REVOKE,
        args: json!({"bot": bot.bot, "organization": bot.organization, "entry": entry}),
    }
}

pub fn secrets(v: &Value) -> Secrets {
    let rows = |key: &str| {
        v.get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let rules = rows("rules")
        .iter()
        .filter(|r| !text(r, "entry").is_empty())
        .map(|r| SecretRule {
            entry: text(r, "entry"),
            connector: text(r, "connector"),
            until: r.get("until_ms").and_then(Value::as_i64),
            last_use: r.get("last_use_ms").and_then(Value::as_i64),
            uses_this_week: r.get("uses_this_week").and_then(Value::as_u64).unwrap_or(0),
            owner_only: r
                .get("owner_turns_only")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            tainted: r.get("tainted").and_then(Value::as_bool).unwrap_or(false),
        })
        .collect();
    let owned = rows("owned")
        .iter()
        .filter_map(|e| e.as_str().map(str::to_owned))
        .collect();
    let pending = rows("pending")
        .iter()
        .map(|p| PendingShare {
            entry: text(p, "entry"),
            connector: text(p, "connector"),
            days: p.get("days").and_then(Value::as_u64).unwrap_or(0),
        })
        .filter(|p| !p.entry.is_empty())
        .collect();
    Secrets {
        rules,
        owned,
        pending,
    }
}

pub fn rule_lines(rule: &SecretRule, now: i64, day: &dyn Fn(i64) -> String) -> Vec<String> {
    let mut out = vec![
        t::bots::secrets_through(&rule.connector),
        match rule.until {
            Some(at) => t::bots::secrets_until(&day(at)),
            None => t::bots::secrets_forever().to_owned(),
        },
        t::bots::secrets_week(rule.uses_this_week),
    ];
    if let Some(at) = rule.last_use {
        out.push(t::bots::secrets_last(&crate::chat::format::age(now, at)));
    }
    if rule.owner_only {
        out.push(t::bots::secrets_owner_only().to_owned());
    }
    out
}

pub fn rule_ink(rule: &SecretRule) -> Ink {
    if rule.tainted {
        Ink::Expired
    } else {
        Ink::Done
    }
}

pub fn pending_line(p: &PendingShare) -> String {
    t::bots::secrets_pending_line(&p.entry, &p.connector, &p.days.to_string())
}

pub fn who_uses(v: &Value) -> WhoUses {
    let owner = v.get("owner").cloned().unwrap_or(Value::Null);
    let owner_bot = (text(&owner, "kind") == "bot")
        .then(|| text(&owner, "bot"))
        .filter(|b| !b.is_empty());
    let lines = v
        .get("bots")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|r| !text(r, "bot").is_empty())
        .map(|r| t::bots::secrets_who_line(&text(r, "bot"), &text(r, "connector")))
        .collect();
    WhoUses { owner_bot, lines }
}
