use super::*;
use crate::consent_failure::Failure;
use crate::consent_ops::{options, retry_of, ConsentOps, Handler, Opening};
use crate::setup_cards::{dry_run, fact, session_of, shown};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{Consent, OUTBOX};
use notchling_events::kinds::choices::Answerer;
use notchling_local_api::AgentIdentity;
use std::sync::Weak;

const SHOWN_CHARS: usize = 80;
const KEY_REUSED: &str = "That key was used for a different request. Use a new key.";
const MOVED: &str = "The message changed or was sent since the card was shown. Ask again.";
const NO_CARDS: &str = "Queued messages can't be asked about here.";
const NOT_YOURS: &str = "That message isn't yours or isn't there.";
const EXTRA: &str = "An agent can only pass id, text or on here.";
const ASK_KEYS: [&str; 3] = ["consent", "dryRun", "reason"];
const HIDDEN_CHANGE: [&str; 5] = ["name", "session", "row", "rows", "old"];
const HIDDEN_ARGS: [&str; 4] = ["name", "text", "old", "count"];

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

fn allowed(op: &str) -> &'static [&'static str] {
    match op {
        ops::OUTBOX_EDIT => &["id", "text"],
        ops::OUTBOX_HOLD => &["id", "on"],
        ops::OUTBOX_DISCARD => &["session"],
        _ => &["id"],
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

pub(crate) fn clean(op: &str, args: &Value) -> Result<Value, ApiError> {
    let Some(map) = args.as_object() else {
        return Err(bad(EXTRA).with_reason("extra_option"));
    };
    let keep = allowed(op);
    let mut out = serde_json::Map::new();
    for (key, value) in map {
        if ASK_KEYS.contains(&key.as_str()) {
            continue;
        }
        if !keep.contains(&key.as_str()) {
            return Err(bad(EXTRA).with_reason("extra_option"));
        }
        out.insert(key.clone(), value.clone());
    }
    if op == ops::OUTBOX_HOLD {
        out.insert("on".into(), json!(flag(args, "on")));
    }
    Ok(Value::Object(out))
}

fn freed(mut out: Value, state: &str) -> Value {
    if let Some(map) = out.as_object_mut() {
        map.insert("free".into(), json!(true));
        map.insert("state".into(), json!(state));
    }
    out
}

fn digest(row: &Row) -> String {
    sha256_hex(row.text.as_bytes())
}

fn mark(row: &Row, with_state: bool) -> Value {
    let mut out = json!({"id": row.id, "text": digest(row)});
    if with_state {
        out["state"] = json!(row.state.as_str());
    }
    out
}

fn moved() -> ApiError {
    failed(MOVED).with_reason("stale")
}

fn not_yours() -> ApiError {
    bad(NOT_YOURS).with_reason("not_yours")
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
    row.state == State::Unsure || (row.state == State::Waiting && row.why == Some(Why::Retry))
}

fn queued_by(row: &Row, me: &str) -> bool {
    row.options
        .as_ref()
        .and_then(|o| o.get("by"))
        .and_then(Value::as_str)
        == Some(me)
}

fn shown_pairs(change: &Value) -> Vec<(String, String)> {
    change["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            let field = |k: &str| r[k].as_str().unwrap_or_default().to_string();
            (field("id"), field("text"))
        })
        .collect()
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
            let rows: Weak<OutboxOps> = Arc::downgrade(self);
            consent.watch_grant_rows(rows);
        }
    }

    pub(super) fn user_edit(&self, args: &Value) -> Result<Value, ApiError> {
        let row = self.row(args).ok();
        let out = self.edit(args)?;
        if let Some(row) = row {
            self.store.forget_by(&row.id).map_err(|_| save_failed())?;
        }
        Ok(out)
    }

    fn cards(&self) -> Result<Arc<ConsentOps>, ApiError> {
        self.consent
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| ApiError::internal(NO_CARDS))
    }

    pub(super) fn agent_change(
        &self,
        caller: &Caller,
        op: &'static str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        let consent = self.cards().ok();
        let who = match &consent {
            Some(consent) => consent.who(caller),
            None => bound_identity().unwrap_or_else(AgentIdentity::shell),
        };
        let me = session_of(&who)?;
        let inner = clean(op, args)?;
        if op == ops::OUTBOX_DISCARD {
            return self.discard_change(caller, args, &inner, &me);
        }
        if op == ops::OUTBOX_EDIT {
            check_text(text_arg(&inner, "text")?)?;
        }
        let row = self.row(&inner).map_err(|_| not_yours())?;
        if queued_by(&row, &me) {
            let gate = self.grant_gate_for(&row);
            let _held = gate.as_deref().map(crate::consent_ops::lock);
            let mut asked = inner.clone();
            asked["dryRun"] = json!(dry_run(args));
            if self.grant_covers(op, &row, &asked)? {
                return Self::free(op, args, || self.run_app(op, &inner));
            }
        }
        if consent.is_none() {
            return Err(not_yours());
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
                refuse_menu(row.tool, text).map_err(|_| not_yours())?;
                change["old"] = json!(row.text);
                fact("consent-outbox-edit", json!({"old": row.text, "new": text}))
            }
            ops::OUTBOX_REMOVE => fact("consent-outbox-remove", json!({})),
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
                    return Err(not_yours());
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
        self.card(caller, args, card)
    }

    fn discard_change(
        &self,
        caller: &Caller,
        args: &Value,
        inner: &Value,
        me: &str,
    ) -> Result<Value, ApiError> {
        let asked = text_arg(inner, "session").map_err(|_| not_yours())?;
        let key = self.key_of(asked);
        let rows = self.discardable(&key)?;
        let own = key == self.key_of(me);
        if !own && rows.is_empty() {
            return Err(not_yours());
        }
        let marks: Vec<Value> = rows.iter().map(|r| mark(r, false)).collect();
        if rows.iter().all(|r| queued_by(r, me)) {
            let shown: Vec<(String, String)> =
                rows.iter().map(|r| (r.id.clone(), digest(r))).collect();
            return Self::free(ops::OUTBOX_DISCARD, args, || {
                self.discard_marked(&key, &shown)
            });
        }
        let name = self.name_of(&key);
        let first = rows
            .first()
            .map(|r| first_line(&r.text))
            .unwrap_or_default();
        let line = fact(
            "consent-outbox-discard",
            json!({"count": rows.len().to_string(), "name": name, "text": first}),
        );
        let card = Card {
            op: ops::OUTBOX_DISCARD,
            target: format!("{}:{asked}", ops::OUTBOX_DISCARD),
            change: json!({
                "action": "discard", "session": key, "name": name, "rows": marks,
                "apply": {"op": ops::OUTBOX_DISCARD, "args": inner},
            }),
            facts: json!([line]),
        };
        self.card(caller, args, card)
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
            _ => self.resend(args),
        }
    }

    fn card(&self, caller: &Caller, args: &Value, card: Card) -> Result<Value, ApiError> {
        let consent = self.cards().map_err(|_| not_yours())?;
        let (reason, expires_in_ms, key) = options(args);
        let digest = sha256_hex(card.change["apply"].to_string().as_bytes());
        let request = json!({"op": card.op, "action": card.change["action"], "digest": digest});
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match consent.earlier(caller, OUTBOX, key)? {
                    Some(first) if first.request == request => return Ok(shown(&consent, &first)),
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
        Ok(shown(&consent, opened.row()))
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
        self.shown_row(change).map(|_| ())
    }

    fn shown_row(&self, change: &Value) -> Result<Row, ApiError> {
        let id = change["row"]["id"].as_str().unwrap_or_default();
        let resend = change["action"] == json!("resend");
        match self.store.get(id).map_err(|_| save_failed())? {
            Some(now)
                if mark(&now, resend) == change["row"]
                    && !matches!(now.state, State::Sending | State::InQueue) =>
            {
                Ok(now)
            }
            _ => Err(moved()),
        }
    }

    fn apply_card(&self, change: &Value) -> Result<Value, ApiError> {
        if !self.acting.is_on() {
            return Err(forbidden(ACTING_OFF));
        }
        let op = change["apply"]["op"].as_str().unwrap_or_default();
        if op == ops::OUTBOX_DISCARD {
            let key = change["session"].as_str().unwrap_or_default();
            return self.discard_marked(key, &shown_pairs(change));
        }
        let row = self.shown_row(change)?;
        let shown = change["row"]["text"].as_str().unwrap_or_default();
        let done = match op {
            ops::OUTBOX_EDIT => {
                let args = json!({
                    "id": row.id,
                    "text": change["apply"]["args"]["text"],
                    "from": change["old"],
                });
                self.edit(&args)
                    .map_err(|e| if e.message == CHANGED { moved() } else { e })
            }
            ops::OUTBOX_REMOVE => self.remove_shown(&row, shown),
            ops::OUTBOX_HOLD => self.hold_shown(&row, shown, flag(&change["apply"]["args"], "on")),
            ops::OUTBOX_RESEND => self.resend_shown(&row, shown),
            other => Err(ApiError::internal(format!("{other} has no card"))),
        }?;
        let holds = op == ops::OUTBOX_HOLD && flag(&change["apply"]["args"], "on");
        if !holds && op != ops::OUTBOX_REMOVE {
            self.approved_by_user(&row)?;
        }
        Ok(done)
    }

    fn remove_shown(&self, row: &Row, shown: &str) -> Result<Value, ApiError> {
        if crate::outbox_ops::is_notchling_row(&row.session)
            && self.take_back_shown(&row.id, shown).map_err(|e| {
                if e.message == CHANGED {
                    moved()
                } else {
                    e
                }
            })?
        {
            return Ok(json!({"removed": true}));
        }
        match self
            .store
            .remove_shown(&row.id, shown)
            .map_err(|_| save_failed())?
        {
            (Change::Done, _) => {}
            (Change::Busy, _) => return Err(self.busy_refusal(&row.id)),
            _ => return Err(moved()),
        }
        self.publish_removed(&row.id, &row.session, "removed");
        self.emit_then(row, OutboxThen::Removed);
        self.wake_session(&row.session);
        Ok(json!({"removed": true}))
    }

    fn hold_shown(&self, row: &Row, shown: &str, on: bool) -> Result<Value, ApiError> {
        let now = self.now();
        let until = on.then_some(now + HOLD_LEASE_MS);
        match self
            .store
            .hold_shown(&row.id, shown, until, now)
            .map_err(|_| save_failed())?
        {
            Change::Done => {}
            Change::Busy => return Err(self.busy_refusal(&row.id)),
            _ => return Err(moved()),
        }
        if let Ok(Some(held)) = self.store.get(&row.id) {
            self.publish_changed(&held);
        }
        self.wake_session(&row.session);
        Ok(json!({"held": on}))
    }

    fn resend_shown(&self, row: &Row, shown: &str) -> Result<Value, ApiError> {
        if !resendable(row) {
            return Err(moved());
        }
        let clear_box = row.state == State::Waiting && row.clear_box;
        match self
            .store
            .requeue_shown(&row.id, shown, row.state, clear_box, now_ms())
            .map_err(|_| save_failed())?
        {
            Change::Done => {}
            _ => return Err(moved()),
        }
        if let Ok(Some(queued)) = self.store.get(&row.id) {
            self.publish_changed(&queued);
        }
        self.wake_session(&row.session);
        Ok(json!({"state": "queued"}))
    }

    fn discard_marked(&self, key: &str, shown: &[(String, String)]) -> Result<Value, ApiError> {
        let Some(rows) = self
            .store
            .discard_shown(key, shown)
            .map_err(|_| save_failed())?
        else {
            return Err(moved());
        };
        for row in &rows {
            self.publish_removed(&row.id, &row.session, "discarded");
            self.emit_then(row, OutboxThen::Discarded);
        }
        Ok(json!({"discarded": rows.len()}))
    }
}

#[path = "grants.rs"]
pub(crate) mod grants;
