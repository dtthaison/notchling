use crate::bots_acts::PRIORITIES;
use crate::bots_build_ports::{BuildItem, PublishAction, PublishRequest};
use crate::bots_ops::{bad, need, refuse, store_error, text_of, BotsOps, UNVERIFIED};
use crate::consent_ops::{options, retry_of, Handler, Opening};
use crate::setup_cards::{dry_run, fact, session_of, shown};
use crate::work_ops::{clean, title_for, KEY_REUSED};
use notchling_engine::bots::issue_form::{issue_body, issue_title, new_issue_url};
use notchling_engine::bots::notes::STEER_CHARS;
use notchling_engine::bots::{Actor, Detail, ItemEvent, State, WorkItem};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{
    Consent, PLAN, WORK_APPROVE, WORK_PRIORITY, WORK_REJECT, WORK_RETRY, WORK_STEER,
};
use notchling_events::kinds::choices::Answerer;
use notchling_local_api::{ops, ApiError, Caller, Tier};
use serde_json::{json, Value};
use std::sync::{Arc, Weak};

const ASKS_PER_DAY: u32 = 20;
const STEER_USAGE: &str = "work.steer takes {\"id\": text, \"text\": text (2000), \"key\": text, \"for\": \"next\"|bot?, \"answer\": bool?}";

fn rank(priority: &str) -> usize {
    PRIORITIES.iter().position(|p| *p == priority).unwrap_or(1)
}

pub(crate) struct Ask<'a> {
    pub kind: &'static str,
    pub op: &'static str,
    pub action: &'static str,
    pub line: &'static str,
    pub item: &'a WorkItem,
    pub inner: Value,
    pub text: Option<&'a str>,
}

impl BotsOps {
    fn stamp(&self, by: &str, card: Option<&str>) -> Actor {
        Actor::by(by).card(card)
    }

    pub(crate) fn do_approve(
        &self,
        item: &WorkItem,
        by: &str,
        card: Option<&str>,
    ) -> Result<Value, ApiError> {
        let state = self
            .store
            .apply_by(
                &item.id,
                ItemEvent::Approved,
                self.now(),
                None,
                &self.stamp(by, card),
            )
            .map_err(store_error)?;
        let (filed, form) = match self.file_issue(item) {
            Ok((number, url)) => (json!({"number": number, "url": url}), Value::Null),
            Err(reason) => (json!({"error": reason}), self.form_of(item)),
        };
        Ok(
            json!({"id": item.id, "state": state.as_text(), "shown": state.shown(),
            "form": form, "filed": filed}),
        )
    }

    fn file_issue(&self, item: &WorkItem) -> Result<(u64, Option<String>), &'static str> {
        let publisher = self.publisher.get().ok_or("no_publisher")?;
        let repo = self
            .store
            .project_repo(&item.project)
            .ok()
            .flatten()
            .ok_or("no_repo")?;
        let (why, paths) = self.form_notes(item);
        let title = issue_title(&item.title).ok_or("bad_title")?;
        let mut body = issue_body(&item.kind, why.as_deref(), &paths);
        if body.trim().is_empty() {
            body = title.clone();
        }
        let done = publisher
            .publish(PublishRequest {
                item: BuildItem {
                    organization: item.organization.clone(),
                    project: item.project.clone(),
                    item: item.id.clone(),
                    run: None,
                },
                repo: repo.repo,
                state: State::Proposed,
                attempt: u32::try_from(item.attempt).unwrap_or(0),
                step: Detail::Publishing,
                ordinal: None,
                action: PublishAction::Issue { title, body },
            })
            .map_err(|failure| failure.reason)?;
        let number = done.number.ok_or("github_response")?;
        self.store
            .attach_filed_issue(&item.id, number, self.now())
            .map_err(|_| "publish_ledger")?;
        Ok((number, done.url))
    }

    fn form_notes(&self, item: &WorkItem) -> (Option<String>, Vec<String>) {
        let notes = self.store.notes(&item.id, None).unwrap_or_default();
        let why = notes
            .iter()
            .find(|n| n.kind == "why")
            .map(|n| n.text.clone());
        let paths = notes
            .iter()
            .find(|n| n.kind == "where")
            .map(|n| n.text.lines().map(str::to_string).collect())
            .unwrap_or_default();
        (why, paths)
    }

    fn form_of(&self, item: &WorkItem) -> Value {
        let Some(repo) = self.store.project_repo(&item.project).ok().flatten() else {
            return Value::Null;
        };
        let (why, paths) = self.form_notes(item);
        new_issue_url(
            &repo.repo,
            &item.id,
            &item.kind,
            &item.title,
            why.as_deref(),
            &paths,
        )
        .map_or(Value::Null, Value::from)
    }

    pub(crate) fn do_reject(
        &self,
        item: &WorkItem,
        by: &str,
        card: Option<&str>,
        device: Option<&str>,
    ) -> Result<Value, ApiError> {
        let state = self
            .store
            .apply_by(
                &item.id,
                ItemEvent::Closed,
                self.now(),
                None,
                &self.stamp(by, card).device(device).detail("rejected"),
            )
            .map_err(store_error)?;
        self.consent.withdraw_others(PLAN, &item.id, "");
        Ok(json!({"id": item.id, "state": state.as_text(), "shown": state.shown()}))
    }

    fn keyed(
        &self,
        op: &str,
        args: &Value,
        item: &WorkItem,
        run: impl FnOnce() -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        let Some(key) = text_of(args, "key").filter(|k| !k.is_empty() && k.len() <= 128) else {
            return run();
        };
        let sha = sha256_hex(json!({"id": item.id}).to_string().as_bytes());
        if let Some(first) = self.replayed("app", op, key, &sha)? {
            return Ok(first);
        }
        let reply = run()?;
        self.remember("app", op, key, &sha, &reply);
        Ok(reply)
    }

    pub(crate) fn do_retry(
        &self,
        item: &WorkItem,
        by: &str,
        card: Option<&str>,
    ) -> Result<Value, ApiError> {
        check_retry(item)?;
        let now = self.now();
        self.store
            .set_held(&item.id, false, by, card, now)
            .map_err(store_error)?;
        let event = match item.state {
            State::Parked(_) => Some(ItemEvent::LimitReset),
            State::Blocked(_) | State::Stuck => Some(ItemEvent::Answered),
            _ => None,
        };
        let state = match event {
            Some(event) => self
                .store
                .apply_by(&item.id, event, now, None, &self.stamp(by, card))
                .map_err(store_error)?,
            None => item.state,
        };
        Ok(
            json!({"id": item.id, "state": state.as_text(), "shown": state.shown(),
            "held": false}),
        )
    }

    pub(crate) fn do_priority(&self, item: &WorkItem, priority: &str) -> Result<Value, ApiError> {
        self.store
            .set_priority(&item.id, priority, self.now())
            .map_err(store_error)?;
        Ok(json!({"id": item.id, "priority": priority}))
    }

    pub(crate) fn do_steer(
        &self,
        item: &WorkItem,
        text: &str,
        target: Option<&str>,
        by: &str,
        device: Option<&str>,
    ) -> Result<Value, ApiError> {
        let for_bot = target.filter(|t| *t != "next");
        let n = self
            .store
            .add_steer(&item.id, by, device, for_bot, text, self.now())
            .map_err(store_error)?
            .ok_or_else(|| {
                refuse("That item has enough open notes.", "cap").with_field("capOpen", json!(5))
            })?;
        Ok(json!({"note": {"n": n}}))
    }

    pub(crate) fn ask(&self, caller: &Caller, args: &Value, a: Ask<'_>) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        let session = session_of(&who)?;
        let (reason, expires_in_ms, key) = options(args);
        let key = key.or_else(|| text_of(args, "key").map(str::to_string));
        let digest = sha256_hex(a.inner.to_string().as_bytes());
        let request = json!({"op": a.op, "action": a.action, "item": a.item.id, "digest": digest});
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, a.kind, key)? {
                    Some(first) if first.request == request => {
                        return Ok(shown(&self.consent, &first))
                    }
                    Some(_) => return Err(bad(KEY_REUSED).with_reason("key_reused")),
                    None => {}
                }
            }
        }
        let mut change = json!({"action": a.action, "item": a.item.id,
            "project": a.item.project, "title": title_for(a.item, true),
            "apply": {"op": a.op, "args": a.inner}});
        if a.action == "priority" {
            change["from"] = json!(a.item.priority);
        }
        if let Some(text) = a.text {
            change["text"] = json!(text);
        }
        let opening = Opening {
            parts: None,
            kind: a.kind,
            target: a.item.id.clone(),
            request,
            change,
            facts: json!([fact(a.line, json!({"project": a.item.project}))]),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            let mut change = opening.change.clone();
            change["title"] = json!(title_for(a.item, false));
            return Ok(json!({"dryRun": true, "op": a.op, "would": "ask",
                "change": change, "request": would, "error": null}));
        }
        let quota = format!("session:{session}");
        if !self
            .store
            .take_quota(&quota, "work.ask", ASKS_PER_DAY, self.now())
            .map_err(store_error)?
        {
            return Err(refuse("That is enough requests for today.", "cap")
                .with_field("capPerDay", json!(ASKS_PER_DAY)));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }

    pub(crate) fn work_approve(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let item = self.item_of(caller, args)?;
        if caller.tier == Tier::App {
            return self.keyed(ops::WORK_APPROVE, args, &item, || {
                self.do_approve(&item, "app", None)
            });
        }
        self.ask(
            caller,
            args,
            Ask {
                kind: WORK_APPROVE,
                op: ops::WORK_APPROVE,
                action: "approve",
                line: "consent-bots-work-approve",
                item: &item,
                inner: json!({"id": item.id}),
                text: None,
            },
        )
    }

    pub(crate) fn work_reject(
        &self,
        caller: &Caller,
        args: &Value,
        device: Option<&str>,
    ) -> Result<Value, ApiError> {
        let item = self.item_of(caller, args)?;
        if caller.tier == Tier::App {
            let by = device.map_or("app", |_| Answerer::Phone.name());
            return self.keyed(ops::WORK_REJECT, args, &item, || {
                self.do_reject(&item, by, None, device)
            });
        }
        let who = self.caller_key(caller);
        let own = who != UNVERIFIED
            && item.state == State::Proposed
            && item.proposed_by.as_deref() == Some(who.as_str());
        if own {
            return self.do_reject(&item, &who, None, None);
        }
        self.ask(
            caller,
            args,
            Ask {
                kind: WORK_REJECT,
                op: ops::WORK_REJECT,
                action: "reject",
                line: "consent-bots-work-reject",
                item: &item,
                inner: json!({"id": item.id}),
                text: None,
            },
        )
    }

    pub(crate) fn work_retry(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let item = self.item_of(caller, args)?;
        if caller.tier == Tier::App {
            return self.keyed(ops::WORK_RETRY, args, &item, || {
                self.do_retry(&item, "app", None)
            });
        }
        check_retry(&item)?;
        self.ask(
            caller,
            args,
            Ask {
                kind: WORK_RETRY,
                op: ops::WORK_RETRY,
                action: "retry",
                line: "consent-bots-work-retry",
                item: &item,
                inner: json!({"id": item.id}),
                text: None,
            },
        )
    }

    pub(crate) fn work_priority(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let item = self.item_of(caller, args)?;
        let priority = text_of(args, "priority")
            .filter(|p| PRIORITIES.contains(p))
            .ok_or_else(|| bad("work.priority.set takes {\"id\": text, \"priority\": \"high\"|\"normal\"|\"low\"}"))?;
        if caller.tier == Tier::App || rank(priority) >= rank(&item.priority) {
            return self.do_priority(&item, priority);
        }
        self.ask(
            caller,
            args,
            Ask {
                kind: WORK_PRIORITY,
                op: ops::WORK_PRIORITY_SET,
                action: "priority",
                line: "consent-bots-work-priority",
                item: &item,
                inner: json!({"id": item.id, "priority": priority}),
                text: None,
            },
        )
    }

    pub(crate) fn work_steer(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let item = self.item_of(caller, args)?;
        let text = clean(need(args, "text", STEER_USAGE)?, STEER_CHARS, STEER_USAGE)?;
        let key = need(args, "key", STEER_USAGE)?;
        if key.len() > 128 {
            return Err(bad(STEER_USAGE).with_reason("bad_value"));
        }
        let target = text_of(args, "for");
        let answer = args.get("answer").and_then(Value::as_bool) == Some(true);
        if caller.tier != Tier::App {
            if answer {
                return Err(refuse(
                    "Only you can answer a question for the bots.",
                    "answer_app_only",
                ));
            }
            return self.ask(
                caller,
                args,
                Ask {
                    kind: WORK_STEER,
                    op: ops::WORK_STEER,
                    action: "steer",
                    line: "consent-bots-work-steer",
                    item: &item,
                    inner: json!({"id": item.id, "text": text, "for": target, "key": key}),
                    text: Some(&text),
                },
            );
        }
        if answer && !matches!(item.state, State::Blocked(_) | State::Stuck) {
            return Err(refuse(
                "That item is not waiting for an answer.",
                "bad_state",
            ));
        }
        let sha = sha256_hex(
            json!({"id": item.id, "text": text, "for": target})
                .to_string()
                .as_bytes(),
        );
        if let Some(first) = self.replayed("app", ops::WORK_STEER, key, &sha)? {
            return Ok(first);
        }
        let mut reply = self.do_steer(&item, &text, target, "app", None)?;
        if answer {
            let state = self
                .store
                .apply_by(
                    &item.id,
                    ItemEvent::Answered,
                    self.now(),
                    None,
                    &Actor::by("app"),
                )
                .map_err(store_error)?;
            reply["state"] = json!(state.as_text());
            reply["shown"] = json!(state.shown());
        }
        self.remember("app", ops::WORK_STEER, key, &sha, &reply);
        Ok(reply)
    }

    pub(crate) fn work_stop(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let item = self.item_of(caller, args)?;
        if item.state.is_terminal() {
            return Err(refuse("That item is finished.", "bad_state"));
        }
        let by = self.author(caller);
        let changed = self
            .store
            .set_held(&item.id, true, &by, None, self.now())
            .map_err(store_error)?;
        if let Some(stopper) = self.stopper.get() {
            stopper.stop_item(&item.id);
        }
        if changed {
            self.raise_stopped(&item);
        }
        Ok(
            json!({"id": item.id, "state": item.state.as_text(), "shown": item.state.shown(),
            "held": true}),
        )
    }

    pub(crate) fn work_park(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let item = self.item_of(caller, args)?;
        let until = match args.get("until").filter(|u| !u.is_null()) {
            Some(u) => {
                let at = u.as_i64().filter(|at| *at > self.now()).ok_or_else(|| {
                    bad("until is a time in the future, in milliseconds.").with_reason("bad_value")
                })?;
                Some(at)
            }
            None => None,
        };
        let state = self
            .store
            .apply_by(
                &item.id,
                ItemEvent::Park,
                self.now(),
                None,
                &Actor::by(&self.author(caller)).until(until),
            )
            .map_err(store_error)?;
        Ok(
            json!({"id": item.id, "state": state.as_text(), "shown": state.shown(),
            "untilMs": until}),
        )
    }

    pub(crate) fn apply_card(
        &self,
        row: &Consent,
        by: Option<Answerer>,
        device: Option<&str>,
    ) -> Result<Value, ApiError> {
        let id = row.change["item"].as_str().unwrap_or_default();
        let item = self
            .store
            .get_item(id)
            .map_err(store_error)?
            .ok_or_else(|| bad("There is no such item.").with_reason("no_item"))?;
        let args = &row.change["apply"]["args"];
        let who = by.map_or("app", |a| a.name());
        let card = Some(row.id.as_str());
        match row.change["action"].as_str() {
            Some("approve") => self.do_approve(&item, who, card),
            Some("reject") => self.do_reject(&item, who, card, device),
            Some("retry") => self.do_retry(&item, who, card),
            Some("priority") => {
                let priority = text_of(args, "priority")
                    .filter(|p| PRIORITIES.contains(p))
                    .ok_or_else(|| bad("That is not a priority."))?;
                self.do_priority(&item, priority)
            }
            Some("steer") => {
                let text = need(args, "text", STEER_USAGE)?;
                self.do_steer(&item, text, text_of(args, "for"), who, None)
            }
            _ => Err(ApiError::internal("that card is not applied here")),
        }
    }
}

pub(crate) struct WorkApply(pub Weak<BotsOps>);

impl WorkApply {
    pub(crate) fn handler(ops: &Arc<BotsOps>) -> Arc<WorkApply> {
        let _ = ops.store.reconcile_filed_issues(None, ops.now());
        Arc::new(WorkApply(Arc::downgrade(ops)))
    }
}

impl Handler for WorkApply {
    fn apply(
        &self,
        row: &Consent,
        by: Option<Answerer>,
        device: Option<&str>,
    ) -> Result<Value, String> {
        match self.0.upgrade() {
            Some(ops) => ops
                .apply_card(row, by, device)
                .map(|done| json!({"done": true, "result": done}))
                .map_err(|e| e.message),
            None => Err("stopping".to_string()),
        }
    }

    fn shape(&self, row: &Consent, view: &mut Value, agent: bool) {
        if agent {
            if let Some(change) = view.get_mut("change").and_then(Value::as_object_mut) {
                change.remove("title");
            }
        }
        if agent && row.change["action"] == json!("steer") {
            if let Some(change) = view.get_mut("change").and_then(Value::as_object_mut) {
                change.remove("text");
                if let Some(args) = change
                    .get_mut("apply")
                    .and_then(|a| a.get_mut("args"))
                    .and_then(Value::as_object_mut)
                {
                    args.remove("text");
                }
            }
        }
    }
}

fn check_retry(item: &WorkItem) -> Result<(), ApiError> {
    let waiting = matches!(
        item.state,
        State::Parked(_) | State::Blocked(_) | State::Stuck
    );
    if item.held || waiting {
        return Ok(());
    }
    Err(refuse("That item has nothing to retry.", "bad_state"))
}

#[cfg(test)]
#[path = "work_acts_tests.rs"]
mod tests;
