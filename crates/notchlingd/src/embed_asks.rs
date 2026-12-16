use crate::consent_ops::{options, retry_of, Opening};
use crate::embed_fetch::{entry_of, off_error};
use crate::model_asks::{bad, title_of, ModelAsks, MB};
use crate::setup_cards::{dry_run, fact, session_of, shown};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{Consent, MODEL};
use notchling_local_api::{ops, ApiError, Caller, ErrorCode};
use serde_json::{json, Map, Value};
use std::sync::Arc;

pub const SETTINGS_ACTION: &str = "settings";
pub const REMOVE_ACTION: &str = "remove";
pub const RANGES: [&str; 3] = ["14d", "30d", "all"];
pub const ON_KEY: &str = "semanticSearch";
pub const PAUSED_KEY: &str = "semanticPaused";
pub const RANGE_KEY: &str = "searchIndexRange";
const SETTINGS_TARGET: &str = "semantic-settings";
const SETTINGS_USAGE: &str = "embed.request_settings takes {\"on\"?: true or false, \"paused\"?: true or false, \"range\"?: \"14d\", \"30d\" or \"all\"}";
const REMOVE_USAGE: &str = "embed.request_remove takes {\"model\": a listed model id}";
const CANCEL_USAGE: &str = "embed.request_cancel takes {\"model\": a listed model id}";
const REFRESH_USAGE: &str = "embed.request_refresh takes {}";
const NO_CHANGE: &str = "Semantic Search is set that way already, so there is nothing to change.";
const ABSENT: &str = "That model is not on this Mac.";
const NOT_RUNNING: &str = "That model is not downloading.";
const KEY_REUSED: &str = "That key was used for a different request. Use a new key.";
const UNWIRED: &str = "Semantic Search can't be changed here.";
const MOVED: &str = "Semantic Search's settings changed since the card was shown";
const CHANGED: &str =
    "Semantic Search's settings changed meanwhile, so nothing was changed. Read them and ask again.";
const UNKNOWN: &str = "That request has a field this op doesn't take.";
const COMMON: [&str; 3] = ["consent", "dryRun", "reason"];
pub const REFRESH_EVERY_MS: i64 = 10 * 60_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Semantic {
    pub on: bool,
    pub paused: bool,
    pub range: String,
}

impl Semantic {
    pub fn to_json(&self) -> Value {
        json!({"on": self.on, "paused": self.paused, "range": self.range})
    }
}

pub type Write = Arc<dyn Fn(&str, &Value, Option<&str>) -> Result<(), String> + Send + Sync>;

#[derive(Clone)]
pub struct Controls {
    pub read: Arc<dyn Fn() -> Result<Semantic, String> + Send + Sync>,
    pub now: Arc<dyn Fn() -> i64 + Send + Sync>,
    pub write: Write,
    pub refresh: Arc<dyn Fn() + Send + Sync>,
    pub cancel: Arc<dyn Fn(&str) -> bool + Send + Sync>,
}

pub fn rank(range: &str) -> Option<usize> {
    RANGES.iter().position(|r| *r == range)
}

pub fn key_of(field: &str) -> Option<&'static str> {
    match field {
        "on" => Some(ON_KEY),
        "paused" => Some(PAUSED_KEY),
        "range" => Some(RANGE_KEY),
        _ => None,
    }
}

pub fn changes(
    now: &Semantic,
    on: Option<bool>,
    paused: Option<bool>,
    range: Option<&str>,
) -> Vec<Value> {
    let mut rows = Vec::new();
    if let Some(to) = on.filter(|to| *to != now.on) {
        rows.push(json!({"field": "on", "from": now.on, "to": to, "wider": to}));
    }
    if let Some(to) = paused.filter(|to| *to != now.paused) {
        rows.push(json!({"field": "paused", "from": now.paused, "to": to, "wider": !to}));
    }
    if let Some(to) = range.filter(|to| *to != now.range) {
        let wider = rank(to) > rank(&now.range);
        rows.push(json!({"field": "range", "from": now.range, "to": to, "wider": wider}));
    }
    rows
}

fn flag(args: &Value, name: &str) -> Result<Option<bool>, ApiError> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(ApiError::bad_request(SETTINGS_USAGE)),
    }
}

fn range_of(args: &Value) -> Result<Option<String>, ApiError> {
    match args.get("range") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if rank(s).is_some() => Ok(Some(s.clone())),
        Some(_) => Err(ApiError::bad_request(SETTINGS_USAGE)),
    }
}

fn on_word(value: &Value) -> &'static str {
    if value.as_bool() == Some(true) {
        "on"
    } else {
        "off"
    }
}

fn paused_word(value: &Value) -> &'static str {
    if value.as_bool() == Some(true) {
        "paused"
    } else {
        "running"
    }
}

fn fact_of(row: &Value) -> Value {
    match row["field"].as_str() {
        Some("on") => fact(
            "consent-model-search",
            json!({"from": on_word(&row["from"]), "to": on_word(&row["to"])}),
        ),
        Some("paused") => fact(
            "consent-model-indexing",
            json!({"from": paused_word(&row["from"]), "to": paused_word(&row["to"])}),
        ),
        _ => fact(
            "consent-model-range",
            json!({"from": row["from"], "to": row["to"]}),
        ),
    }
}

fn only(args: &Value, own: &[&str], usage: &str) -> Result<(), ApiError> {
    let Some(map) = args.as_object() else {
        return Err(ApiError::bad_request(usage));
    };
    match map
        .keys()
        .find(|k| !own.contains(&k.as_str()) && !COMMON.contains(&k.as_str()))
    {
        Some(field) => Err(bad(
            &format!("{UNKNOWN} ({field}) {usage}"),
            "unknown_field",
        )),
        None => Ok(()),
    }
}

fn read_of(controls: &Controls) -> Result<Semantic, ApiError> {
    (controls.read)().map_err(|e| ApiError::new(ErrorCode::Failed, e).with_reason("unreadable"))
}

pub fn target_of(rows: &[Value]) -> String {
    let fields: Vec<&str> = rows.iter().filter_map(|r| r["field"].as_str()).collect();
    format!("{SETTINGS_TARGET}:{}", fields.join(","))
}

fn write_all(controls: &Controls, rows: &[Value], ask: Option<&str>) -> Result<(), ApiError> {
    let now = read_of(controls)?.to_json();
    let moved = rows
        .iter()
        .any(|r| r["field"].as_str().map(|f| &now[f]) != Some(&r["from"]));
    if moved {
        return Err(bad(CHANGED, "stale"));
    }
    for row in rows {
        let key = key_of(row["field"].as_str().unwrap_or_default())
            .ok_or_else(|| ApiError::internal("a Semantic Search change has no setting"))?;
        (controls.write)(key, &row["to"], ask).map_err(|e| ApiError::new(ErrorCode::Failed, e))?;
    }
    Ok(())
}

fn would_apply(op: &str, rest: Value) -> Value {
    let mut out = json!({"dryRun": true, "op": op, "would": "apply", "error": null});
    if let (Some(map), Value::Object(more)) = (out.as_object_mut(), rest) {
        map.extend(more);
    }
    out
}

pub struct Card {
    pub op: &'static str,
    pub action: &'static str,
    pub target: String,
    pub inner: Value,
    pub change: Value,
    pub facts: Value,
}

impl ModelAsks {
    fn controls(&self) -> Result<Controls, ApiError> {
        self.controls
            .clone()
            .ok_or_else(|| ApiError::internal(UNWIRED))
    }

    fn present(&self, id: &str) -> bool {
        (self.status)()["models"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|m| m["id"] == json!(id) && m["present"] == json!(true))
    }

    fn downloading(&self, id: &str) -> bool {
        (self.status)()["fetch"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|f| f["model"] == json!(id) && f["state"] == json!("downloading"))
    }

    fn card(&self, caller: &Caller, args: &Value, card: Card) -> Result<Value, ApiError> {
        let (reason, expires_in_ms, key) = options(args);
        let digest = sha256_hex(card.inner.to_string().as_bytes());
        let request = json!({"op": card.op, "action": card.action, "digest": digest});
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, MODEL, key)? {
                    Some(first) if first.request == request => {
                        return Ok(shown(&self.consent, &first))
                    }
                    Some(_) => return Err(bad(KEY_REUSED, "key_reused")),
                    None => {}
                }
            }
        }
        let opening = Opening {
            parts: None,
            kind: MODEL,
            target: card.target,
            request,
            change: card.change,
            facts: card.facts,
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            let change = opening.change.clone();
            return Ok(match self.consent.precheck(caller, opening) {
                Ok(()) => json!({"dryRun": true, "op": card.op,
                    "would": "ask", "change": change, "request": would, "error": null}),
                Err(e) => json!({"dryRun": true, "op": card.op,
                    "would": "refused", "change": change, "request": would,
                    "retryAfterMs": e.data.as_ref().and_then(|d| d.get("retryAfterMs")).cloned(),
                    "error": serde_json::to_value(&e).unwrap_or(Value::Null)}),
            });
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }

    fn replay(&self, caller: &Caller, args: &Value, op: &str) -> Result<Option<Value>, ApiError> {
        let (_, _, key) = options(args);
        let Some(key) = key.filter(|k| !k.is_empty()) else {
            return Ok(None);
        };
        if dry_run(args) {
            return Ok(None);
        }
        Ok(self
            .consent
            .earlier(caller, MODEL, &key)?
            .filter(|first| first.request["op"] == json!(op))
            .map(|first| shown(&self.consent, &first)))
    }

    fn write_now(&self, rows: &[Value], ask: Option<&str>) -> Result<(), ApiError> {
        let controls = self.controls()?;
        let _gate = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        write_all(&controls, rows, ask)
    }

    pub(crate) fn settings_request(
        &self,
        caller: &Caller,
        args: &Value,
    ) -> Result<Value, ApiError> {
        session_of(&self.consent.who(caller))?;
        let controls = self.controls()?;
        only(args, &["on", "paused", "range"], SETTINGS_USAGE)?;
        let on = flag(args, "on")?;
        let paused = flag(args, "paused")?;
        let range = range_of(args)?;
        if on.is_none() && paused.is_none() && range.is_none() {
            return Err(ApiError::bad_request(SETTINGS_USAGE));
        }
        let now = read_of(&controls)?;
        let rows = changes(&now, on, paused, range.as_deref());
        if rows.is_empty() {
            if let Some(earlier) = self.replay(caller, args, ops::EMBED_REQUEST_SETTINGS)? {
                return Ok(earlier);
            }
            return Err(bad(NO_CHANGE, "no_change"));
        }
        if rows.iter().all(|r| r["wider"] == json!(false)) {
            if dry_run(args) {
                return Ok(would_apply(
                    ops::EMBED_REQUEST_SETTINGS,
                    json!({"changes": rows}),
                ));
            }
            self.write_now(&rows, None)?;
            return Ok(json!({"free": true, "state": "applied", "changes": rows}));
        }
        let mut inner = Map::new();
        for row in &rows {
            if let Some(field) = row["field"].as_str() {
                inner.insert(field.to_string(), row["to"].clone());
            }
        }
        let inner = Value::Object(inner);
        let facts: Vec<Value> = rows.iter().map(fact_of).collect();
        self.card(
            caller,
            args,
            Card {
                op: ops::EMBED_REQUEST_SETTINGS,
                action: SETTINGS_ACTION,
                target: target_of(&rows),
                change: json!({
                    "action": SETTINGS_ACTION,
                    "changes": rows,
                    "before": now.to_json(),
                    "args": inner,
                    "apply": {"op": ops::EMBED_SETTINGS, "args": inner},
                }),
                facts: Value::Array(facts),
                inner,
            },
        )
    }

    pub(crate) fn settings_fit(&self, row: &Consent) -> Result<(), String> {
        let controls = self.controls().map_err(|e| e.message)?;
        if read_of(&controls).map_err(|e| e.message)?.to_json() == row.change["before"] {
            Ok(())
        } else {
            Err(MOVED.to_string())
        }
    }

    pub(crate) fn write_settings(&self, row: &Consent) -> Result<Value, ApiError> {
        let rows = row.change["changes"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        self.write_now(&rows, Some(&row.id))?;
        Ok(json!({"changes": rows}))
    }

    pub(crate) fn remove_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        session_of(&self.consent.who(caller))?;
        only(args, &["model"], REMOVE_USAGE)?;
        let entry = entry_of(args, ops::EMBED_REQUEST_REMOVE)
            .map_err(|_| ApiError::bad_request(REMOVE_USAGE))?;
        if !self.present(&entry.id) {
            if let Some(earlier) = self.replay(caller, args, ops::EMBED_REQUEST_REMOVE)? {
                return Ok(earlier);
            }
            return Err(bad(ABSENT, "absent"));
        }
        let inner = json!({"model": entry.id});
        self.card(
            caller,
            args,
            Card {
                op: ops::EMBED_REQUEST_REMOVE,
                action: REMOVE_ACTION,
                target: format!("{REMOVE_ACTION}:{}", entry.id),
                change: json!({
                    "action": REMOVE_ACTION,
                    "model": entry.id,
                    "args": inner,
                    "apply": {"op": ops::EMBED_REMOVE, "args": inner},
                }),
                facts: json!([fact(
                    "consent-model-remove",
                    json!({
                        "model": title_of(entry),
                        "size": (entry.kept_bytes / MB).to_string(),
                    })
                )]),
                inner,
            },
        )
    }

    pub(crate) fn remove_fits(&self, row: &Consent) -> Result<(), String> {
        let id = row.change["model"].as_str().unwrap_or_default();
        entry_of(&json!({"model": id}), ops::EMBED_REMOVE)
            .map_err(|_| "that model is gone".to_string())?;
        if self.present(id) {
            Ok(())
        } else {
            Err("that model is no longer on this Mac".to_string())
        }
    }

    pub(crate) fn refresh_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        session_of(&self.consent.who(caller))?;
        let controls = self.controls()?;
        only(args, &[], REFRESH_USAGE)?;
        if (self.status)()["state"].as_str() == Some("off") {
            return Err(off_error());
        }
        let now = (controls.now)();
        let mut last = self.refreshed.lock().unwrap_or_else(|e| e.into_inner());
        let left = last.map_or(0, |at| at + REFRESH_EVERY_MS - now);
        if left > 0 {
            if dry_run(args) {
                return Ok(json!({"dryRun": true, "op": ops::EMBED_REQUEST_REFRESH,
                    "would": "wait", "retryAfterMs": left, "nextAt": now + left, "error": null}));
            }
            return Ok(json!({"free": true, "state": "waiting",
                "retryAfterMs": left, "nextAt": now + left}));
        }
        if dry_run(args) {
            return Ok(would_apply(ops::EMBED_REQUEST_REFRESH, json!({})));
        }
        *last = Some(now);
        drop(last);
        (controls.refresh)();
        Ok(json!({"free": true, "state": "applied"}))
    }

    pub(crate) fn cancel_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        session_of(&self.consent.who(caller))?;
        let controls = self.controls()?;
        only(args, &["model"], CANCEL_USAGE)?;
        let entry = entry_of(args, ops::EMBED_REQUEST_CANCEL)
            .map_err(|_| ApiError::bad_request(CANCEL_USAGE))?;
        if !self.downloading(&entry.id) {
            return Err(bad(NOT_RUNNING, "not_running"));
        }
        if dry_run(args) {
            return Ok(would_apply(
                ops::EMBED_REQUEST_CANCEL,
                json!({"model": entry.id}),
            ));
        }
        let cancelled = (controls.cancel)(&entry.id);
        Ok(json!({"free": true, "state": "applied",
            "model": entry.id, "cancelled": cancelled}))
    }
}

#[cfg(test)]
#[path = "embed_asks_tests.rs"]
mod tests;
