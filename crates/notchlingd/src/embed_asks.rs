use crate::consent_ops::{options, retry_of, ConsentOps, Opening};
use crate::embed_fetch::{entry_of, off_error};
use crate::model_asks::{bad, title_of, ModelAsks, MB};
use crate::setup_cards::{dry_run, fact, session_of, shown};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{Consent, Refusal, State, COOLDOWN_MS, MODEL};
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
const REFRESHED: &str = "This Mac's meaning index was refreshed in the last 10 minutes.";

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

fn refused(op: &str, change: Value, request: Value, e: &ApiError) -> Value {
    json!({"dryRun": true, "op": op, "would": "refused", "change": change, "request": request,
        "retryAfterMs": e.data.as_ref().and_then(|d| d.get("retryAfterMs")).cloned(),
        "error": serde_json::to_value(e).unwrap_or(Value::Null)})
}

fn request_of(op: &str, action: &str, inner: &Value) -> Value {
    let digest = sha256_hex(inner.to_string().as_bytes());
    json!({"op": op, "action": action, "digest": digest})
}

fn earlier_reply(args: &Value, op: &str, earlier: Value) -> Value {
    if !dry_run(args) {
        return earlier;
    }
    json!({"dryRun": true, "op": op, "would": "earlier",
        "state": earlier["state"], "request": earlier["request"], "error": null})
}

pub fn asked_of(on: Option<bool>, paused: Option<bool>, range: Option<&str>) -> Value {
    let mut asked = Map::new();
    if let Some(on) = on {
        asked.insert("on".to_string(), json!(on));
    }
    if let Some(paused) = paused {
        asked.insert("paused".to_string(), json!(paused));
    }
    if let Some(range) = range {
        asked.insert("range".to_string(), json!(range));
    }
    Value::Object(asked)
}

pub fn fields_of(target: &str) -> Vec<&str> {
    target
        .strip_prefix(SETTINGS_TARGET)
        .and_then(|t| t.strip_prefix(':'))
        .map(|t| t.split(',').filter(|f| !f.is_empty()).collect())
        .unwrap_or_default()
}

pub struct Card {
    pub op: &'static str,
    pub action: &'static str,
    pub target: String,
    pub inner: Value,
    pub change: Value,
    pub facts: Value,
    pub fields: Vec<String>,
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
        let request = request_of(card.op, card.action, &card.inner);
        if let Some(earlier) = self.keyed(caller, key.as_deref(), &request)? {
            return Ok(earlier_reply(args, card.op, earlier));
        }
        if let Some(left) = self.cooling(caller, &card.fields)? {
            let busy = ConsentOps::refusal(Refusal::Busy {
                retry_after_ms: left.max(1_000),
            });
            if dry_run(args) {
                return Ok(refused(card.op, card.change, Value::Null, &busy));
            }
            return Err(busy);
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
                Err(e) => refused(card.op, change, would, &e),
            });
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }

    fn keyed(
        &self,
        caller: &Caller,
        key: Option<&str>,
        request: &Value,
    ) -> Result<Option<Value>, ApiError> {
        let Some(key) = key.filter(|k| !k.is_empty()) else {
            return Ok(None);
        };
        match self.consent.earlier(caller, MODEL, key)? {
            Some(first) if &first.request == request => Ok(Some(shown(&self.consent, &first))),
            Some(_) => Err(bad(KEY_REUSED, "key_reused")),
            None => Ok(None),
        }
    }

    fn replay(
        &self,
        caller: &Caller,
        args: &Value,
        request: &Value,
    ) -> Result<Option<Value>, ApiError> {
        let (_, _, key) = options(args);
        let op = request["op"].as_str().unwrap_or_default();
        Ok(self
            .keyed(caller, key.as_deref(), request)?
            .map(|earlier| earlier_reply(args, op, earlier)))
    }

    fn cooling(&self, caller: &Caller, fields: &[String]) -> Result<Option<i64>, ApiError> {
        if fields.is_empty() {
            return Ok(None);
        }
        let session = session_of(&self.consent.who(caller))?;
        let now = self.consent.now();
        let rows = self
            .consent
            .store()
            .of_session(&session)
            .map_err(|e| ApiError::new(ErrorCode::Failed, e))?;
        Ok(rows
            .iter()
            .filter(|r| r.kind == MODEL && r.state == State::Denied && r.note.is_none())
            .filter(|r| {
                fields_of(&r.target)
                    .iter()
                    .any(|f| fields.iter().any(|w| w == f))
            })
            .filter_map(|r| r.answered_ms.or(r.closed_ms))
            .map(|at| at + COOLDOWN_MS - now)
            .filter(|left| *left > 0)
            .max())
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
        let asked = asked_of(on, paused, range.as_deref());
        if rows.is_empty() {
            let request = request_of(ops::EMBED_REQUEST_SETTINGS, SETTINGS_ACTION, &asked);
            if let Some(earlier) = self.replay(caller, args, &request)? {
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
        let wide: Vec<Value> = rows
            .iter()
            .filter(|r| r["wider"] == json!(true))
            .cloned()
            .collect();
        let fields: Vec<String> = wide
            .iter()
            .filter_map(|r| r["field"].as_str().map(str::to_string))
            .collect();
        self.card(
            caller,
            args,
            Card {
                op: ops::EMBED_REQUEST_SETTINGS,
                action: SETTINGS_ACTION,
                target: target_of(&wide),
                fields,
                change: json!({
                    "action": SETTINGS_ACTION,
                    "changes": rows,
                    "before": now.to_json(),
                    "args": inner,
                    "apply": {"op": ops::EMBED_SETTINGS, "args": inner},
                }),
                facts: Value::Array(facts),
                inner: asked,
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
        let inner = json!({"model": entry.id});
        if !self.present(&entry.id) {
            let request = request_of(ops::EMBED_REQUEST_REMOVE, REMOVE_ACTION, &inner);
            if let Some(earlier) = self.replay(caller, args, &request)? {
                return Ok(earlier);
            }
            return Err(bad(ABSENT, "absent"));
        }
        self.card(
            caller,
            args,
            Card {
                op: ops::EMBED_REQUEST_REMOVE,
                action: REMOVE_ACTION,
                target: format!("{REMOVE_ACTION}:{}", entry.id),
                fields: Vec::new(),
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
            let minutes = (left + 59_999) / 60_000;
            let busy = ApiError::new(
                ErrorCode::Failed,
                format!("{REFRESHED} It can refresh again in {minutes} min."),
            )
            .with_data(json!({"reason": "busy", "retryAfterMs": left, "nextAt": now + left}));
            if dry_run(args) {
                return Ok(refused(
                    ops::EMBED_REQUEST_REFRESH,
                    Value::Null,
                    Value::Null,
                    &busy,
                ));
            }
            return Err(busy);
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
