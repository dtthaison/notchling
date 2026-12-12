use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::{json, Value};

use super::assistant::BotRow;
use crate::acting::Request;

pub const GRANT_DAYS: i64 = 7;
pub const MAX_TABLE_ROWS_SHOWN: usize = 50;

#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    Mail {
        to: Vec<String>,
        cc: Vec<String>,
        subject: String,
        body: String,
    },
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Text(String),
    Hidden,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActionCard {
    pub id: String,
    pub tool: String,
    pub class: String,
    pub state: String,
    pub initiator: String,
    pub why: String,
    pub target: String,
    pub plan: String,
    pub chat: Option<String>,
    pub tainted: bool,
    pub private: bool,
    pub judged: bool,
    pub issues: Option<u64>,
    pub shown: Shown,
    pub sha: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GrantRow {
    pub id: String,
    pub tool: String,
    pub class: String,
    pub target: String,
    pub until: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Approvals {
    pub cards: Vec<ActionCard>,
    pub grants: Vec<GrantRow>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    AllowOnce,
    AllowChat,
    Always,
    Edit,
    Deny,
    Retry,
}

impl Answer {
    pub fn key(self) -> &'static str {
        match self {
            Answer::AllowOnce => "allow_once",
            Answer::AllowChat => "allow_chat",
            Answer::Always => "always",
            Answer::Edit => "edit",
            Answer::Deny => "deny",
            Answer::Retry => "retry",
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Answer::AllowOnce => t::bots::assistant_action_allow_once(),
            Answer::AllowChat => t::bots::assistant_action_allow_chat(),
            Answer::Always => t::bots::assistant_action_always(),
            Answer::Edit => t::bots::assistant_action_edit(),
            Answer::Deny => t::bots::assistant_action_deny(),
            Answer::Retry => t::bots::assistant_action_retry(),
        }
    }
}

fn text(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn texts(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(str::to_string))
        .collect()
}

fn shown(p: Option<&Value>) -> Shown {
    let Some(p) = p else {
        return Shown::Hidden;
    };
    match p.get("kind").and_then(Value::as_str) {
        Some("mail") => Shown::Mail {
            to: texts(p, "to"),
            cc: texts(p, "cc"),
            subject: text(p, "subject"),
            body: text(p, "body"),
        },
        Some("table") => Shown::Table {
            columns: texts(p, "columns"),
            rows: p
                .get("rows")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|r| {
                    r.as_array()
                        .into_iter()
                        .flatten()
                        .map(|c| c.as_str().unwrap_or_default().to_string())
                        .collect()
                })
                .collect(),
        },
        Some("text") => Shown::Text(text(p, "text")),
        _ => Shown::Hidden,
    }
}

pub fn approvals(v: &Value) -> Approvals {
    let rows = |k: &str| {
        v.get(k)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let flag = |a: &Value, k: &str| a.get(k).and_then(Value::as_bool) == Some(true);
    Approvals {
        cards: rows("actions")
            .iter()
            .map(|a| ActionCard {
                id: text(a, "id"),
                tool: text(a, "tool"),
                class: text(a, "class"),
                state: text(a, "state"),
                initiator: text(a, "initiator"),
                why: text(a, "why"),
                target: text(a, "target"),
                plan: text(a, "plan"),
                chat: a.get("chat").and_then(Value::as_str).map(str::to_string),
                tainted: flag(a, "tainted"),
                private: flag(a, "private"),
                judged: flag(a, "judged"),
                issues: a.pointer("/verdict/issues").and_then(Value::as_u64),
                shown: shown(a.get("payload")),
                sha: text(a, "payloadSha256"),
            })
            .collect(),
        grants: rows("grants")
            .iter()
            .map(|g| GrantRow {
                id: text(g, "id"),
                tool: text(g, "tool"),
                class: text(g, "class"),
                target: text(g, "target"),
                until: g.get("until").and_then(Value::as_i64).unwrap_or(0),
            })
            .collect(),
    }
}

fn args(bot: &BotRow) -> Value {
    json!({"bot": bot.bot, "organization": bot.organization})
}

pub fn actions_request(bot: &BotRow) -> Request {
    let mut a = args(bot);
    a["pending"] = json!(true);
    Request {
        op: ops::BOTS_ACTIONS,
        args: a,
    }
}

pub fn suggested_pattern(target: &str) -> String {
    notchling_engine::bots::personal::actions::suggest_pattern(target)
}

pub fn decide_request(bot: &BotRow, card: &ActionCard, answer: Answer, edited: &str) -> Request {
    let mut a = args(bot);
    a["id"] = json!(card.id);
    a["answer"] = json!(answer.key());
    a["expectedSha256"] = json!(card.sha);
    match answer {
        Answer::Always => {
            a["target"] = json!(suggested_pattern(&card.target));
            a["days"] = json!(GRANT_DAYS);
        }
        Answer::Edit => {
            if let Some(p) = edited_payload(&card.shown, edited) {
                a["payload"] = p;
            }
        }
        _ => {}
    }
    Request {
        op: ops::BOTS_ACTION_DECIDE,
        args: a,
    }
}

pub fn revoke_request(bot: &BotRow, grant: &str) -> Request {
    let mut a = args(bot);
    a["id"] = json!(grant);
    Request {
        op: ops::BOTS_ACTION_GRANT_REVOKE,
        args: a,
    }
}

pub fn editable_text(shown: &Shown) -> Option<&str> {
    match shown {
        Shown::Mail { body, .. } => Some(body),
        Shown::Text(text) => Some(text),
        _ => None,
    }
}

pub fn edited_payload(shown: &Shown, edited: &str) -> Option<Value> {
    if edited.trim().is_empty() {
        return None;
    }
    match shown {
        Shown::Mail {
            to, cc, subject, ..
        } => Some(json!({"kind": "mail", "to": to, "cc": cc, "subject": subject, "body": edited})),
        Shown::Text(_) => Some(json!({"kind": "text", "text": edited})),
        _ => None,
    }
}

fn grantable(class: &str) -> bool {
    !matches!(class, "destroy" | "spend")
}

pub fn shown_whole(shown: &Shown) -> bool {
    match shown {
        Shown::Hidden => false,
        Shown::Table { rows, .. } => rows.len() <= MAX_TABLE_ROWS_SHOWN,
        _ => true,
    }
}

pub fn answers(card: &ActionCard) -> Vec<Answer> {
    if card.state == "failed" && card.why == "unknown" && shown_whole(&card.shown) {
        return vec![Answer::Retry];
    }
    if card.state != "pending" && card.state != "draft" {
        return Vec::new();
    }
    if !shown_whole(&card.shown) || card.why == "timed_out" || card.sha.is_empty() {
        return vec![Answer::Deny];
    }
    let mut out = vec![Answer::AllowOnce];
    if card.chat.is_some() && grantable(&card.class) {
        out.push(Answer::AllowChat);
    }
    if grantable(&card.class) && !card.target.is_empty() {
        out.push(Answer::Always);
    }
    if editable_text(&card.shown).is_some() {
        out.push(Answer::Edit);
    }
    out.push(Answer::Deny);
    out
}

pub fn judge_line(card: &ActionCard) -> Option<String> {
    if card.initiator != "routine" {
        return None;
    }
    Some(match (card.judged, card.issues) {
        (true, Some(n)) => t::bots::assistant_action_judged(n as i64),
        _ => t::bots::assistant_action_not_judged().to_string(),
    })
}

pub fn headline(card: &ActionCard) -> String {
    let what = match card.class.as_str() {
        "send" => t::bots::assistant_action_class_send(),
        "destroy" => t::bots::assistant_action_class_destroy(),
        "spend" => t::bots::assistant_action_class_spend(),
        "draft" => t::bots::assistant_action_class_draft(),
        _ => t::bots::assistant_action_class_other(),
    };
    format!("{what} · {}", card.tool)
}

pub fn meta(card: &ActionCard) -> Vec<String> {
    let mut out = vec![match card.state.as_str() {
        "draft" => match card.why.as_str() {
            "shadow" => t::bots::assistant_action_draft_shadow().to_string(),
            "timed_out" => t::bots::assistant_action_draft_timed_out().to_string(),
            _ => t::bots::assistant_action_draft_unwatched().to_string(),
        },
        _ => t::bots::assistant_action_waiting().to_string(),
    }];
    if card.tainted {
        out.push(t::bots::assistant_action_tainted().to_string());
    }
    if card.private {
        out.push(t::bots::assistant_action_private().to_string());
    }
    out
}

pub fn table_rows(shown: &Shown) -> usize {
    match shown {
        Shown::Table { rows, .. } => rows.len().min(MAX_TABLE_ROWS_SHOWN),
        _ => 0,
    }
}
