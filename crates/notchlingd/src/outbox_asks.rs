use super::*;
use crate::consent_failure::Failure;
use crate::consent_ops::{options, retry_of, ConsentOps, Handler, Opening};
use crate::setup_cards::{dry_run, fact, session_of, shown};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{Consent, OUTBOX};
use notchling_events::kinds::choices::Answerer;
use std::sync::Weak;

const SHOWN_CHARS: usize = 80;
const KEY_REUSED: &str = "That key was used for a different request. Use a new key.";
const MOVED: &str = "The message changed or was sent since the card was shown. Ask again.";
const NO_CARDS: &str = "Queued messages can't be asked about here.";
const NOTHING: &str = "Nothing is queued for that session.";
const NOTHING_AGAIN: &str = "There's nothing to send again.";
const ASK_KEYS: [&str; 2] = ["consent", "dryRun"];
const HIDDEN_CHANGE: [&str; 4] = ["name", "session", "row", "rows"];
const HIDDEN_ARGS: [&str; 3] = ["name", "text", "old"];

pub(crate) const ASKED: [&str; 5] = [
    ops::OUTBOX_EDIT,
    ops::OUTBOX_REMOVE,
    ops::OUTBOX_HOLD,
    ops::OUTBOX_RESEND,
    ops::OUTBOX_DISCARD,
];

fn action_of(op: &str) -> &'static str {
    match op {
        ops::OUTBOX_EDIT => "edit",
        ops::OUTBOX_REMOVE => "remove",
        ops::OUTBOX_HOLD => "hold",
        ops::OUTBOX_RESEND => "resend",
        _ => "discard",
    }
}

pub(crate) fn first_line(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    if line.chars().count() <= SHOWN_CHARS {
        return line.to_string();
    }
    let mut out: String = line.chars().take(SHOWN_CHARS - 1).collect();
    out.push('…');
    out
}

fn bare(args: &Value) -> Value {
    let mut out = args.clone();
    if let Some(map) = out.as_object_mut() {
        for key in ASK_KEYS {
            map.remove(key);
        }
    }
    out
}

fn freed(mut out: Value, state: &str) -> Value {
    if let Some(map) = out.as_object_mut() {
        map.insert("free".into(), json!(true));
        map.insert("state".into(), json!(state));
    }
    out
}

fn mark(row: &Row, with_state: bool) -> Value {
    let mut out = json!({"id": row.id, "text": sha256_hex(row.text.as_bytes())});
    if with_state {
        out["state"] = json!(row.state.as_str());
    }
    out
}

fn moved() -> ApiError {
    failed(MOVED).with_reason("stale")
}

pub(crate) fn hide(view: &mut Value) {
    if let Some(change) = view.get_mut("change").and_then(Value::as_object_mut) {
        for key in HIDDEN_CHANGE {
            change.remove(key);
        }
    }
    let Some(facts) = view.get_mut("facts").and_then(Value::as_array_mut) else {
        return;
    };
    for fact in facts {
        if let Some(args) = fact.get_mut("args").and_then(Value::as_object_mut) {
            for key in HIDDEN_ARGS {
                args.remove(key);
            }
        }
    }
}

fn resendable(row: &Row) -> bool {
    matches!(row.state, State::Unsure | State::Box | State::Stopped)
        || (row.state == State::Waiting && row.why == Some(Why::Retry))
}

struct Apply(Weak<OutboxOps>);

impl Handler for Apply {
    fn recheck(&self, row: &Consent) -> Result<(), String> {
        let ops = self.0.upgrade().ok_or_else(|| NO_CARDS.to_string())?;
        ops.still(&row.change).map_err(|e| e.message)
    }

    fn apply_failing(
        &self,
        row: &Consent,
        _by: Option<Answerer>,
        _device: Option<&str>,
    ) -> Result<Value, Failure> {
        let ops = self.0.upgrade().ok_or_else(Failure::unspoken)?;
        ops.apply_card(&row.change).map_err(|e| Failure::of_api(&e))
    }

    fn shape(&self, _row: &Consent, view: &mut Value, agent: bool) {
        if agent {
            hide(view);
        }
    }
}

struct Card {
    op: &'static str,
    target: String,
    change: Value,
    facts: Value,
}

impl OutboxOps {
    pub fn set_consent(self: &Arc<Self>, consent: &Arc<ConsentOps>) {
        if self.consent.set(Arc::downgrade(consent)).is_ok() {
            consent.register(OUTBOX, Arc::new(Apply(Arc::downgrade(self))));
        }
    }

    pub(super) fn agent_change(
        &self,
        caller: &Caller,
        op: &'static str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        let consent = self
            .consent
            .get()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| ApiError::internal(NO_CARDS))?;
        let me = session_of(&consent.who(caller))?;
        let inner = bare(args);
        if op == ops::OUTBOX_DISCARD {
            return self.discard_change(&consent, caller, args, &inner, &me);
        }
        let row = self.row(&inner)?;
        if self.owns(&row, &me) {
            return Self::free(op, args, || self.run_app(op, &inner));
        }
        let name = self.name_of(&row.session);
        let message = fact(
            "consent-outbox-message",
            json!({"name": name, "text": first_line(&row.text)}),
        );
        let mut change = json!({
            "action": action_of(op), "session": row.session, "name": name,
            "row": mark(&row, op == ops::OUTBOX_RESEND),
            "apply": {"op": op, "args": inner.clone()},
        });
        let line = match op {
            ops::OUTBOX_EDIT => {
                let text = text_arg(&inner, "text")?;
                check_text(text)?;
                refuse_menu(row.tool, text)?;
                fact(
                    "consent-outbox-edit",
                    json!({"old": first_line(&row.text), "new": first_line(text)}),
                )
            }
            ops::OUTBOX_REMOVE => {
                if flag(&inner, "sent") && row.state != State::Unsure {
                    return Err(bad(NOT_UNSURE));
                }
                fact("consent-outbox-remove", json!({}))
            }
            ops::OUTBOX_HOLD => {
                let on = flag(&inner, "on");
                change["on"] = json!(on);
                match on {
                    true => fact("consent-outbox-hold", json!({})),
                    false => fact("consent-outbox-release", json!({})),
                }
            }
            _ => {
                if !resendable(&row) {
                    return Err(bad(NOTHING_AGAIN));
                }
                fact("consent-outbox-resend", json!({}))
            }
        };
        let card = Card {
            op,
            target: format!("{op}:{}", row.id),
            change,
            facts: json!([message, line]),
        };
        self.card(&consent, caller, args, card)
    }

    fn discard_change(
        &self,
        consent: &ConsentOps,
        caller: &Caller,
        args: &Value,
        inner: &Value,
        me: &str,
    ) -> Result<Value, ApiError> {
        let asked = text_arg(inner, "session")?;
        let key = self.key_of(asked);
        if key == self.key_of(me) {
            return Self::free(ops::OUTBOX_DISCARD, args, || self.discard(inner));
        }
        let rows = self.discardable(&key)?;
        let Some(first) = rows.first() else {
            return Err(bad(NOTHING));
        };
        let name = self.name_of(&key);
        let line = fact(
            "consent-outbox-discard",
            json!({"count": rows.len().to_string(), "name": name, "text": first_line(&first.text)}),
        );
        let marks: Vec<Value> = rows.iter().map(|r| mark(r, false)).collect();
        let card = Card {
            op: ops::OUTBOX_DISCARD,
            target: format!("{}:{asked}", ops::OUTBOX_DISCARD),
            change: json!({
                "action": "discard", "session": key, "name": name, "rows": marks,
                "apply": {"op": ops::OUTBOX_DISCARD, "args": inner},
            }),
            facts: json!([line]),
        };
        self.card(consent, caller, args, card)
    }

    fn owns(&self, row: &Row, me: &str) -> bool {
        let by = row
            .options
            .as_ref()
            .and_then(|o| o.get("by"))
            .and_then(Value::as_str);
        row.session == self.key_of(me) || by == Some(me)
    }

    fn name_of(&self, key: &str) -> String {
        self.session_name(key).unwrap_or_else(|| key.to_string())
    }

    fn discardable(&self, key: &str) -> Result<Vec<Row>, ApiError> {
        Ok(self
            .store
            .list(Some(key))
            .map_err(|_| save_failed())?
            .into_iter()
            .filter(|r| r.state != State::Sending)
            .collect())
    }

    fn free(
        op: &str,
        args: &Value,
        run: impl FnOnce() -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        if dry_run(args) {
            return Ok(
                json!({"dryRun": true, "op": op, "would": "apply", "free": true,
                "state": "dry_run", "error": null}),
            );
        }
        Ok(freed(run()?, "applied"))
    }

    fn run_app(&self, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::OUTBOX_EDIT => self.edit(args),
            ops::OUTBOX_REMOVE => self.remove(args),
            ops::OUTBOX_HOLD => self.hold(args),
            ops::OUTBOX_RESEND => self.resend(args),
            _ => self.discard(args),
        }
    }

    fn card(
        &self,
        consent: &ConsentOps,
        caller: &Caller,
        args: &Value,
        card: Card,
    ) -> Result<Value, ApiError> {
        let (reason, expires_in_ms, key) = options(args);
        let digest = sha256_hex(card.change["apply"].to_string().as_bytes());
        let request = json!({"op": card.op, "action": card.change["action"], "digest": digest});
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match consent.earlier(caller, OUTBOX, key)? {
                    Some(first) if first.request == request => return Ok(shown(consent, &first)),
                    Some(_) => return Err(bad(KEY_REUSED).with_reason("key_reused")),
                    None => {}
                }
            }
        }
        let opening = Opening {
            parts: None,
            kind: OUTBOX,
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
            let would = consent.would(&opening)?;
            let mut out = json!({"dryRun": true, "op": card.op, "would": "ask",
                "change": opening.change, "request": would, "error": null});
            hide(&mut out);
            hide(&mut out["request"]);
            return Ok(out);
        }
        let opened = consent.open(caller, opening)?;
        Ok(shown(consent, opened.row()))
    }

    fn still(&self, change: &Value) -> Result<(), ApiError> {
        if change["action"] == json!("discard") {
            let key = change["session"].as_str().unwrap_or_default();
            let now: Vec<Value> = self
                .discardable(key)?
                .iter()
                .map(|r| mark(r, false))
                .collect();
            return match Value::Array(now) == change["rows"] {
                true => Ok(()),
                false => Err(moved()),
            };
        }
        let id = change["row"]["id"].as_str().unwrap_or_default();
        let resend = change["action"] == json!("resend");
        match self.store.get(id).map_err(|_| save_failed())? {
            Some(now)
                if mark(&now, resend) == change["row"]
                    && !matches!(now.state, State::Sending | State::InQueue) =>
            {
                Ok(())
            }
            _ => Err(moved()),
        }
    }

    fn apply_card(&self, change: &Value) -> Result<Value, ApiError> {
        if !self.acting.is_on() {
            return Err(forbidden(ACTING_OFF));
        }
        self.still(change)?;
        let args = &change["apply"]["args"];
        match change["apply"]["op"].as_str().unwrap_or_default() {
            ops::OUTBOX_EDIT => {
                let now = self.row(args)?;
                let mut args = args.clone();
                args["from"] = json!(now.text);
                self.edit(&args)
            }
            ops::OUTBOX_REMOVE => self.remove(args),
            ops::OUTBOX_HOLD => self.hold(args),
            ops::OUTBOX_RESEND => self.resend(args),
            ops::OUTBOX_DISCARD => self.discard_shown(change),
            other => Err(ApiError::internal(format!("{other} has no card"))),
        }
    }

    fn discard_shown(&self, change: &Value) -> Result<Value, ApiError> {
        let ids: Vec<String> = change["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r["id"].as_str().map(str::to_string))
            .collect();
        let rows = self.store.discard_rows(&ids).map_err(|_| save_failed())?;
        for row in &rows {
            self.publish_removed(&row.id, &row.session, "discarded");
            self.emit_then(row, OutboxThen::Discarded);
        }
        Ok(json!({"discarded": rows.len()}))
    }
}
