use std::collections::{HashMap, HashSet};

use notchling_engine::contract::Tool as Wire;
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::{json, Value};

use crate::acting::Request;
use crate::chat::data::{Session, Tool};
use crate::chat::git::EVENT_FLOOR_MS;
use crate::chat::git_gates::SLOW_EVERY_MS;

const SHORT_ID: usize = 8;
const MINUTE_MS: i64 = 60_000;
const HOUR_MINUTES: i64 = 60;
const DAY_HOURS: i64 = 24;
const HOURS_UP_TO: i64 = 48;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub id: String,
    pub tool: String,
    pub from: String,
    pub to: String,
    pub to_name: String,
    pub until_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Sends,
    Receives,
}

impl Direction {
    pub fn words(self) -> &'static str {
        match self {
            Direction::Sends => t::chat::access_sends(),
            Direction::Receives => t::chat::access_receives(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub direction: Direction,
    pub until_ms: i64,
    pub ends: String,
    pub refused: Option<String>,
}

pub fn list_request() -> Request {
    Request {
        op: ops::SESSION_GRANTS,
        args: json!({}),
    }
}

pub fn end_request(id: &str) -> Request {
    Request {
        op: ops::SESSION_GRANTS_END,
        args: json!({ "id": id }),
    }
}

pub fn parse(reply: &Value) -> Option<Vec<Grant>> {
    let list = reply.get("grants")?.as_array()?;
    Some(list.iter().filter_map(one).collect())
}

fn one(value: &Value) -> Option<Grant> {
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    Some(Grant {
        id: text("id").filter(|id| !id.is_empty())?,
        tool: text("tool")?,
        from: text("from")?,
        to: text("to")?,
        to_name: text("toName").unwrap_or_default(),
        until_ms: value.get("untilMs").and_then(Value::as_i64)?,
    })
}

pub fn ends(now_ms: i64, until_ms: i64) -> String {
    let minutes = (until_ms - now_ms).max(0).div_euclid(MINUTE_MS)
        + i64::from((until_ms - now_ms).rem_euclid(MINUTE_MS) > 0);
    let hours = (minutes + HOUR_MINUTES - 1) / HOUR_MINUTES;
    if minutes < HOUR_MINUTES {
        t::chat::access_ends_minutes(minutes.max(1))
    } else if hours < HOURS_UP_TO {
        t::chat::access_ends_hours(hours)
    } else {
        t::chat::access_ends_days((hours + DAY_HOURS - 1) / DAY_HOURS)
    }
}

fn bare(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, rest)| rest)
}

fn is(session: &Session, id: &str) -> bool {
    session.agent.id == id
        || session.agent.session_id().is_some_and(|sid| {
            id == sid || id == format!("{}:{sid}", session.tool.contract().name())
        })
}

fn sends(grant: &Grant, open: &Session) -> bool {
    grant.tool == open.tool.contract().name()
        && (bare(&grant.from) == bare(&open.agent.id)
            || open.agent.session_id().is_some_and(|sid| grant.from == sid))
}

fn short(id: &str) -> String {
    bare(id).chars().take(SHORT_ID).collect()
}

fn named(found: Option<&Session>) -> Option<String> {
    found
        .map(|s| s.agent.name.trim())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

fn receiver_name(grant: &Grant, sessions: &[Session]) -> String {
    let given =
        Some(grant.to_name.trim().to_owned()).filter(|name| !name.is_empty() && *name != grant.to);
    named(sessions.iter().find(|s| is(s, &grant.to)))
        .or(given)
        .unwrap_or_else(|| match Tool::of(&grant.to) {
            Some(tool) => format!("{} {}", tool.name(), short(&grant.to)),
            None => short(&grant.to),
        })
}

fn sender_name(grant: &Grant, sessions: &[Session]) -> String {
    let found = sessions.iter().find(|s| {
        s.tool.contract().name() == grant.tool
            && (bare(&s.agent.id) == bare(&grant.from)
                || s.agent.session_id().is_some_and(|sid| sid == grant.from))
    });
    named(found).unwrap_or_else(|| {
        let title = Wire::parse(&grant.tool)
            .map(Wire::title)
            .unwrap_or(&grant.tool);
        format!("{title} {}", short(&grant.from))
    })
}

#[derive(Debug, Default)]
pub struct Access {
    grants: Vec<Grant>,
    hidden: HashSet<String>,
    refused: HashMap<String, String>,
    asked_ms: Option<i64>,
    asked_for: Option<String>,
    inflight: bool,
    stale: bool,
    preview: Option<Vec<Row>>,
    labels: Vec<String>,
}

impl Access {
    pub fn changed(&mut self) {
        self.stale = true;
    }

    pub fn due(&mut self, session: Option<&str>, visible: bool, now_ms: i64) -> bool {
        let Some(session) = session else {
            return false;
        };
        if !visible || self.inflight {
            return false;
        }
        let since = self.asked_ms.map_or(i64::MAX, |at| now_ms - at);
        let switched = self.asked_for.as_deref() != Some(session);
        let go = switched || since >= SLOW_EVERY_MS || (self.stale && since >= EVENT_FLOOR_MS);
        if go {
            self.asked_ms = Some(now_ms);
            self.asked_for = Some(session.to_owned());
            self.inflight = true;
            self.stale = false;
        }
        go
    }

    pub fn loaded(
        &mut self,
        asked_for: &str,
        selected: Option<&str>,
        reply: Result<Value, String>,
    ) -> bool {
        self.inflight = false;
        if selected != Some(asked_for) {
            return false;
        }
        let Some(grants) = reply.ok().as_ref().and_then(parse) else {
            return false;
        };
        self.refused
            .retain(|id, _| grants.iter().any(|g| &g.id == id));
        let changed = self.grants != grants;
        self.grants = grants;
        changed
    }

    pub fn relabelled(&mut self, now_ms: i64) -> bool {
        let labels: Vec<String> = self
            .grants
            .iter()
            .map(|g| ends(now_ms, g.until_ms))
            .collect();
        let changed = self.labels != labels;
        self.labels = labels;
        changed
    }

    pub fn end(&mut self, id: &str) -> bool {
        self.refused.remove(id);
        self.hidden.insert(id.to_owned())
    }

    pub fn ended(&mut self, id: &str, result: Result<Value, String>) {
        match result {
            Ok(_) => self.grants.retain(|g| g.id != id),
            Err(why) => {
                self.hidden.remove(id);
                self.refused.insert(id.to_owned(), why);
            }
        }
        self.stale = true;
    }

    pub fn show_preview(&mut self, rows: Vec<Row>) {
        self.preview = Some(rows);
    }

    pub fn rows(&self, open: Option<&Session>, sessions: &[Session], now_ms: i64) -> Vec<Row> {
        if let Some(rows) = &self.preview {
            return rows.clone();
        }
        let Some(open) = open else {
            return Vec::new();
        };
        let mut rows: Vec<Row> = self
            .grants
            .iter()
            .filter(|g| g.until_ms > now_ms && !self.hidden.contains(&g.id))
            .filter_map(|g| {
                let (direction, name) = if sends(g, open) {
                    (Direction::Sends, receiver_name(g, sessions))
                } else if is(open, &g.to) {
                    (Direction::Receives, sender_name(g, sessions))
                } else {
                    return None;
                };
                Some(Row {
                    id: g.id.clone(),
                    name,
                    direction,
                    until_ms: g.until_ms,
                    ends: ends(now_ms, g.until_ms),
                    refused: self.refused.get(&g.id).cloned(),
                })
            })
            .collect();
        rows.sort_by(|a, b| (a.until_ms, &a.id).cmp(&(b.until_ms, &b.id)));
        rows
    }
}

pub fn preview(now_ms: i64) -> Vec<Row> {
    let row = |id: &str, name: &str, direction, hours: i64| Row {
        id: id.to_owned(),
        name: name.to_owned(),
        direction,
        until_ms: now_ms + hours * HOUR_MINUTES * MINUTE_MS,
        ends: ends(now_ms, now_ms + hours * HOUR_MINUTES * MINUTE_MS),
        refused: None,
    };
    vec![
        row("a", "build-fix", Direction::Sends, 8),
        row("b", "Codex 019a7f3c", Direction::Receives, 7 * DAY_HOURS),
    ]
}

#[cfg(test)]
#[path = "say_grants_tests.rs"]
mod tests;
