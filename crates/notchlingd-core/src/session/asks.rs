use crate::acting_ops::now_ms;
use crate::consent_failure::Failure;
use crate::consent_ops::{options, retry_of, ConsentOps, Handler, Opening};
use crate::op_group::OpGroup;
use crate::session_children::{Child, Children};
use notchling_engine::consent::{Consent, SESSION, SESSION_STOP};
use notchling_engine::contract::{Registry, Removal, Tool};
use notchling_events::kinds::choices::Answerer;
use notchling_local_api::{
    ops, AgentIdentity, ApiError, Caller, ClientKind, ErrorCode, OpSpec, Tier,
};
use serde_json::{json, Value};
use std::sync::{Arc, Weak};

pub const MESSAGE_BYTES: usize = 20_000;
const START_USAGE: &str = "session.start takes {\"folder\": \"/absolute/path\", \"tool\": \"claude\"|\"codex\"|\"agy\"|\"agent\", \"model\": text, \"effort\": text, \"account\": \"acct-...\", \"message\": text, \"endpoint\": text, \"mode\": \"plan\"|\"ask\"|\"edits\", \"terminal\": true}";
const SAY_USAGE: &str = "session.say takes {\"id\": text, \"text\": text}";
const HALT_USAGE: &str = "session.halt takes {\"id\": text, \"how\": \"stop\"|\"interrupt\"}";
const DISCARD_USAGE: &str = "session.discard takes {\"id\": text}";
const RESUME_USAGE: &str = "session.resume takes {\"id\": text}";
const ACTING_OFF: &str = "Act on Sessions is off, so no agent may start or drive a session.";
const OTHER_ORG: &str = "That session is in another organization.";
const NEVER_PROMPTS: &str = "Only you can skip permission prompts, in Notchling.";
const NEVER_FULL: &str = "Only you can turn on Full.";
const NEVER_AUTO: &str = "Only you can turn on Auto, in Notchling.";
const SKIP_KEYS: [&str; 6] = [
    "permissionMode",
    "permission_mode",
    "skipPermissions",
    "dangerouslySkipPermissions",
    "flags",
    "yolo",
];

use crate::session_directory::{check_listed, check_model};
pub use crate::session_directory::{Directory, Fit, Offered, Target, TargetState};

pub type Runner = Arc<dyn Fn(&str, &Value) -> Result<Value, ApiError> + Send + Sync>;
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;
pub type ActingOn = Arc<dyn Fn() -> bool + Send + Sync>;

pub fn tool_word(word: &str) -> Option<&'static str> {
    let name = match word {
        "agy" => "antigravity",
        "agent" => "notchling",
        name => name,
    };
    notchling_engine::contract::Tool::parse(name).map(|tool| tool.name())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Relation {
    Own,
    Child,
    Other,
}

pub struct SessionAsks {
    me: Weak<SessionAsks>,
    consent: Arc<ConsentOps>,
    dir: Arc<dyn Directory>,
    run: Runner,
    children: Arc<Children>,
    acting: ActingOn,
    clock: Clock,
}

fn dry_run(args: &Value) -> bool {
    args.get("dryRun").and_then(Value::as_bool) == Some(true)
}

fn bad(text: &str) -> ApiError {
    ApiError::bad_request(text)
}

fn forbidden(text: &str, reason: &str) -> ApiError {
    ApiError::new(ErrorCode::Forbidden, text).with_reason(reason)
}

fn acting_off() -> ApiError {
    forbidden(ACTING_OFF, "switch_off")
        .with_field("switch", json!("acting"))
        .with_field(
            "ask",
            json!({"command": "notchling switch on acting", "kind": "switch"}),
        )
}

fn text_of<'a>(args: &'a Value, key: &str, usage: &str) -> Result<&'a str, ApiError> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| bad(usage))
}

fn word_ok(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 80
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_:/[]".contains(c))
}

fn message_fits(text: &str) -> Result<(), ApiError> {
    if text.len() > MESSAGE_BYTES {
        return Err(bad(&format!(
            "The message is over {} KB.",
            MESSAGE_BYTES / 1000
        )));
    }
    Ok(())
}

fn message_of(args: &Value, key: &str, usage: &str) -> Result<String, ApiError> {
    let text = text_of(args, key, usage)?;
    message_fits(text)?;
    Ok(text.to_string())
}

impl SessionAsks {
    pub fn new(
        consent: Arc<ConsentOps>,
        dir: Arc<dyn Directory>,
        run: Runner,
        children: Arc<Children>,
        acting: ActingOn,
    ) -> Arc<SessionAsks> {
        Self::with_clock(consent, dir, run, children, acting, Arc::new(now_ms))
    }

    pub fn with_clock(
        consent: Arc<ConsentOps>,
        dir: Arc<dyn Directory>,
        run: Runner,
        children: Arc<Children>,
        acting: ActingOn,
        clock: Clock,
    ) -> Arc<SessionAsks> {
        let asks = Arc::new_cyclic(|me| SessionAsks {
            me: me.clone(),
            consent: consent.clone(),
            dir,
            run,
            children,
            acting,
            clock,
        });
        consent.register(SESSION, Arc::new(Apply(asks.me.clone())));
        consent.register(SESSION_STOP, Arc::new(Apply(asks.me.clone())));
        let says: Weak<SessionAsks> = asks.me.clone();
        consent.watch_says(says);
        asks
    }

    pub fn children(&self) -> &Arc<Children> {
        &self.children
    }

    fn relation(&self, who: &AgentIdentity, target: &Target) -> Relation {
        let Some(session) = who.session.as_deref().filter(|_| who.verified) else {
            return Relation::Other;
        };
        let own_row = target
            .id
            .split_once(':')
            .is_some_and(|(_, bare)| bare == session && target.tool == who.tool.name());
        if own_row || target.id == session || target.also.iter().any(|a| a == session) {
            return Relation::Own;
        }
        if self.children.owned_by(session, &target.id).is_some()
            || target
                .also
                .iter()
                .any(|a| self.children.owned_by(session, a).is_some())
        {
            return Relation::Child;
        }
        Relation::Other
    }

    fn check_org(&self, who: &AgentIdentity, folder: &str) -> Result<String, ApiError> {
        let theirs = self.dir.organization(folder);
        if who.verified {
            if let Some(mine) = &who.organization {
                if *mine != theirs {
                    return Err(forbidden(OTHER_ORG, "other_organization"));
                }
            }
        }
        Ok(theirs)
    }

    fn target_of(&self, id: &str, action: Option<Action>) -> Result<Target, ApiError> {
        if crate::outbox_ops::is_notchling_row(id) && (action.is_none() || id.contains('/')) {
            return Err(bad("That can't be done to this kind of session.").with_reason("not_yet"));
        }
        let found = if action == Some(Action::Remove) {
            self.dir.find_removable(id)
        } else {
            self.dir.find(id)
        };
        let target = found.ok_or_else(|| bad("No such session.").with_reason("no_session"))?;
        if target.remote {
            return Err(bad("That session runs on another machine.").with_reason("not_yet"));
        }
        Ok(target)
    }

    fn facts(&self, action: Action, change: &Value, trusts: bool) -> Value {
        let mut lines = vec![json!({"line": action.line(change), "args": {
            "tool": change["tool"], "folder": change["folder"], "name": change["name"],
        }})];
        if let Some(endpoint) = change["endpoint"]
            .as_str()
            .filter(|_| action == Action::Start)
        {
            let host = match change["host"].as_str() {
                Some(host) => host.to_string(),
                None => self
                    .dir
                    .endpoint(endpoint)
                    .map(|e| e.host)
                    .unwrap_or_default(),
            };
            lines.push(json!({"line": "consent-session-endpoint",
                "args": {"endpoint": endpoint, "host": host}}));
        }
        if let Some(model) = change["model"]
            .as_str()
            .filter(|_| matches!(action, Action::Start | Action::Continue))
        {
            lines.push(json!({"line": "consent-session-model", "args": {"model": model}}));
        }
        if let Some(effort) = change["effort"]
            .as_str()
            .filter(|_| action == Action::Start)
        {
            lines.push(json!({"line": "consent-session-effort", "args": {"effort": effort}}));
        }
        if let Some(account) = change["accountLabel"]
            .as_str()
            .filter(|_| action == Action::Start)
        {
            lines.push(json!({"line": "consent-session-account", "args": {"account": account}}));
        }
        if action == Action::Continue {
            if let Some(account) = change["account"].as_str() {
                lines.push(json!({"line": "consent-session-continue-account",
                    "args": {"account": account}}));
            }
            if change["mode"] == json!("handoff") {
                lines.push(json!({"line": "consent-session-continue-tool",
                    "args": {"tool": change["to"]}}));
            }
        }
        if let Some(mode) = change["mode"].as_str().filter(|_| action == Action::Start) {
            lines.push(json!({"line": "consent-session-mode", "args": {"mode": mode}}));
        }
        if change["unknownCommand"] == json!(true) {
            lines.push(json!({"line": "consent-session-unknown-command", "args": {}}));
        }
        if trusts {
            lines.push(json!({"line": "consent-session-trusts", "args": {}}));
        }
        if action == Action::Start && change["untrusted"] == json!(true) {
            lines.push(json!({"line": "consent-session-untrusted", "args": {}}));
        }
        if action == Action::Start {
            lines.extend(Self::start_lines(change));
        }
        if action == Action::Remove && Self::removes_for_good(change["tool"].as_str()) {
            lines.push(json!({"line": "consent-session-remove-for-good", "args": {}}));
        }
        if action == Action::Remove && Self::removal_keeps(change["tool"].as_str()) {
            lines.push(json!({"line": "consent-session-remove-kept",
                "args": {"tool": change["tool"]}}));
        }
        Value::Array(lines)
    }

    fn open(
        &self,
        caller: &Caller,
        args: &Value,
        action: Action,
        target: &str,
        change: Value,
        trusts: bool,
    ) -> Result<Value, ApiError> {
        let (reason, expires_in_ms, key) = options(args);
        let op = action.op();
        let mut request = json!({"op": op, "action": action.word(), "target": target});
        if let Some(ask) = change.get("askId") {
            request["askId"] = ask.clone();
        }
        if action == Action::Start {
            request["tool"] = change["tool"].clone();
            request["asked"] = json!(Self::asked_hash(&change["tool"], target, args));
        }
        let opening = Opening {
            parts: None,
            kind: action.kind(),
            target: target.to_string(),
            facts: self.facts(action, &change, trusts),
            request,
            change,
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            let mut change = opening.change.clone();
            if action == Action::Choose {
                if let Some(map) = change.as_object_mut() {
                    map.remove("message");
                    map.remove("question");
                }
            }
            return Ok(json!({"dryRun": true, "op": op, "would": "ask",
                "change": change, "request": would, "error": null}));
        }
        let opened = self.consent.open(caller, opening)?;
        let row = opened.row();
        Ok(json!({"state": row.state.as_str(), "request": self.consent.project(row, true)}))
    }

    fn gate(&self, args: &Value) -> Result<(), ApiError> {
        if SKIP_KEYS.iter().any(|k| args.get(k).is_some()) {
            return Err(forbidden(NEVER_PROMPTS, "never"));
        }
        if !(self.acting)() {
            return Err(acting_off());
        }
        Ok(())
    }

    fn change_of(
        target: &Target,
        action: Action,
        text: Option<&str>,
        organization: String,
    ) -> Value {
        json!({
            "action": action.word(), "tool": target.tool, "folder": target.folder,
            "name": target.name, "session": target.id, "organization": organization,
            "message": text,
        })
    }

    fn free(
        &self,
        args: &Value,
        target: &Target,
        action: Action,
        text: Option<&str>,
        organization: String,
    ) -> Result<Value, ApiError> {
        if dry_run(args) {
            self.map(target.tool, action, &target.id, text)?;
            let mut change = Self::change_of(target, action, text, organization);
            Self::carry_said(&mut change, args);
            Self::carry_unknown(&mut change, args);
            return Ok(json!({"dryRun": true, "op": action.op(), "would": "apply",
                "change": change,
                "request": null, "error": null}));
        }
        let stopped = action == Action::Stop
            && (target.state == TargetState::Stopped || self.dir.stop_of(target).is_some());
        let result = self.execute_with(target, action, text, args)?;
        if action == Action::Stop && !stopped && self.dir.saved_stop(target).is_none() {
            let stop = self.dir.stop_made(target);
            for id in Self::names_of(target) {
                self.children.stopped(id, (self.clock)(), stop.clone());
            }
        }
        Ok(json!({"free": true, "action": action.word(), "session": target.id, "result": result}))
    }

    fn card(
        &self,
        caller: &Caller,
        args: &Value,
        target: &Target,
        action: Action,
        text: Option<&str>,
        organization: String,
    ) -> Result<Value, ApiError> {
        self.map(target.tool, action, &target.id, text)?;
        let mut change = Self::change_of(target, action, text, organization);
        Self::carry_said(&mut change, args);
        Self::carry_unknown(&mut change, args);
        self.open(caller, args, action, &target.id, change, false)
    }

    fn removal_keeps(tool: Option<&str>) -> bool {
        tool.and_then(Tool::parse).is_some_and(|tool| {
            Registry::standard().of(tool).removal() == Removal::KeepsConversation
        })
    }

    fn removes_for_good(tool: Option<&str>) -> bool {
        tool.and_then(Tool::parse)
            .is_none_or(|tool| Registry::standard().of(tool).removal() == Removal::ForGood)
    }

    fn drive(&self, caller: &Caller, args: &Value, action: Action) -> Result<Value, ApiError> {
        self.gate(args)?;
        let usage = match action {
            Action::Say => SAY_USAGE,
            Action::Remove => DISCARD_USAGE,
            _ => HALT_USAGE,
        };
        let id = text_of(args, "id", usage)?;
        let text = if action == Action::Say {
            Some(message_of(args, "text", usage)?)
        } else {
            None
        };
        let target = self.target_of(id, Some(action))?;
        let who = self.consent.who(caller);
        let organization = self.check_org(&who, &target.folder)?;
        let (text, unknown) = match text {
            Some(text) => {
                let (text, unknown) = self.slash_checked(args, &target, text)?;
                (Some(text), unknown)
            }
            None => (None, false),
        };
        if action == Action::Remove
            && ((target.tool == "notchling" && target.state == TargetState::Running)
                || self.dir.runs(&target))
        {
            return Err(bad("That session is still running.").with_reason("usage"));
        }
        let relation = self.relation(&who, &target);
        let parent = who.session.clone().filter(|_| who.verified);
        let mut args = Self::say_args_of(args, &target, action, parent.as_deref())?;
        if unknown {
            args["unknownCommand"] = json!(true);
        }
        let args = &args;
        match (action, relation) {
            (Action::Say | Action::Remove, Relation::Own) => {
                Err(bad("A session can't do that to itself.").with_reason("usage"))
            }
            (Action::Stop | Action::Interrupt, Relation::Own | Relation::Child) => {
                let card = action == Action::Stop
                    && relation == Relation::Child
                    && self.dir.saved_stop(&target).is_some_and(|saved| {
                        Self::stopper_from(&target, saved, parent.as_deref())
                            == Stopper::SomebodyElse
                    });
                if card {
                    self.card(caller, args, &target, action, None, organization)
                } else {
                    let by = crate::control_stops::StopBy::Agent { session: parent };
                    crate::control_stops::with_stopper(by, || {
                        self.free(args, &target, action, None, organization)
                    })
                }
            }
            (Action::Remove, Relation::Child) => match self.stopper(&target, parent.as_deref()) {
                Stopper::Parent if !Self::removes_for_good(Some(target.tool)) => {
                    self.free(args, &target, action, None, organization)
                }
                Stopper::Parent | Stopper::SomebodyElse => {
                    self.card(caller, args, &target, action, None, organization)
                }
                Stopper::Nobody => Err(bad("Stop that session first.").with_reason("usage")),
            },
            (Action::Say, _) => {
                self.say_to(caller, args, &target, text.as_deref(), &who, organization)
            }
            _ => self.card(caller, args, &target, action, text.as_deref(), organization),
        }
    }

    fn halt(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        match args.get("how").and_then(Value::as_str) {
            Some("stop") => self.drive(caller, args, Action::Stop),
            Some("interrupt") => self.drive(caller, args, Action::Interrupt),
            _ => Err(bad(HALT_USAGE)),
        }
    }

    fn resume(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        if caller.tier == Tier::App && caller.client == ClientKind::App {
            if !(self.acting)() {
                return Err(crate::acting_ops::switch_off(
                    "acting",
                    crate::acting::ACTING_OFF,
                ));
            }
            let id = text_of(args, "id", RESUME_USAGE)?;
            let target = self.target_of(id, Some(Action::Resume))?;
            self.check_resumable(&target, false)?;
            if dry_run(args) {
                let organization = self.dir.organization(&target.folder);
                return Ok(
                    json!({"dryRun": true, "op": ops::SESSION_RESUME, "would": "apply",
                    "change": Self::change_of(&target, Action::Resume, None, organization),
                    "request": null, "error": null}),
                );
            }
            let result = self.execute(&target, Action::Resume, None)?;
            return Ok(json!({"action": "resume", "session": target.id, "result": result}));
        }
        self.gate(args)?;
        let id = text_of(args, "id", RESUME_USAGE)?;
        let target = self.target_of(id, Some(Action::Resume))?;
        let who = self.consent.who(caller);
        let organization = self.check_org(&who, &target.folder)?;
        let relation = self.relation(&who, &target);
        let parent = who.session.clone().filter(|_| who.verified);
        self.check_resumable(&target, relation == Relation::Own)?;
        match relation {
            Relation::Child
                if target.tool != "notchling"
                    && !self.stopped_by_another(&target, parent.as_deref()) =>
            {
                self.free(args, &target, Action::Resume, None, organization)
            }
            _ => self.card(caller, args, &target, Action::Resume, None, organization),
        }
    }

    fn map(
        &self,
        tool: &str,
        action: Action,
        id: &str,
        text: Option<&str>,
    ) -> Result<(String, Value), ApiError> {
        let sent = |text: Option<&str>| json!({"id": id, "text": text.unwrap_or_default()});
        Ok(match (tool, action) {
            ("claude" | "notchling", Action::Say) => (ops::SESSION_SEND.into(), sent(text)),
            ("codex", Action::Say) => (ops::CODEX_SEND.into(), sent(text)),
            ("antigravity", Action::Say) => (ops::AGY_SEND.into(), sent(text)),
            ("claude", Action::Stop) => (ops::SESSION_STOP.into(), json!({"id": id})),
            ("codex", Action::Stop | Action::Interrupt) => {
                (ops::CODEX_STOP.into(), json!({"id": id}))
            }
            ("antigravity", Action::Stop | Action::Interrupt) => {
                (ops::AGY_CANCEL.into(), json!({"id": id}))
            }
            ("claude", Action::Interrupt) => (ops::SESSION_INTERRUPT.into(), json!({"id": id})),
            ("codex", Action::Remove) => (ops::CODEX_DELETE.into(), json!({"id": id})),
            (_, Action::Remove) => (ops::SESSION_REMOVE.into(), json!({"id": id})),
            ("notchling", Action::Stop) => (ops::SESSION_STOP.into(), json!({"id": id})),
            ("notchling", Action::Interrupt) => (ops::SESSION_INTERRUPT.into(), json!({"id": id})),
            ("notchling", Action::Resume) => (ops::SESSION_RESUME.into(), json!({"id": id})),
            ("claude", Action::Resume) => (ops::SESSION_RESUME.into(), json!({"id": id})),
            _ => {
                return Err(
                    bad("That can't be done to this kind of session.").with_reason("not_yet")
                )
            }
        })
    }

    fn execute(
        &self,
        target: &Target,
        action: Action,
        text: Option<&str>,
    ) -> Result<Value, ApiError> {
        self.execute_with(target, action, text, &Value::Null)
    }

    fn execute_with(
        &self,
        target: &Target,
        action: Action,
        text: Option<&str>,
        extra: &Value,
    ) -> Result<Value, ApiError> {
        let (op, mut args) = self.map(target.tool, action, &target.id, text)?;
        if target.tool == "notchling" && action == Action::Say {
            Self::carry_said(&mut args, extra);
        }
        let result = (self.run)(&op, &args)?;
        if action == Action::Remove {
            Self::names_of(target).for_each(|id| self.children.forget(id));
            for id in std::iter::once(&target.id).chain(&target.also) {
                self.consent.end_say_grants_of(id);
            }
        }
        if action == Action::Resume {
            self.keep_child(target, &result, &json!(target.tool));
        }
        Ok(result)
    }

    fn keep_child(&self, target: &Target, resumed: &Value, tool: &Value) {
        let prev = Self::names_of(target).find_map(|id| self.children.get(id));
        let job = resumed["jobId"].as_str().filter(|j| !j.is_empty());
        if let (Some(prev), Some(job), Some(tool)) = (prev, job, tool.as_str()) {
            self.children.record(
                job,
                Child {
                    started_by: prev.started_by,
                    tool: tool.to_string(),
                    folder: target.folder.clone(),
                    started_ms: (self.clock)(),
                    stopped_ms: None,
                    stop: None,
                },
            );
        }
    }

    fn apply_row(&self, row: &Consent) -> Result<Value, String> {
        self.apply_row_api(row).map_err(|e| e.message)
    }

    fn apply_row_api(&self, row: &Consent) -> Result<Value, ApiError> {
        let said = |text: &str| ApiError::new(ErrorCode::Failed, text);
        let action = row.change["action"]
            .as_str()
            .and_then(Action::parse)
            .ok_or_else(|| said("not a session action"))?;
        if !(self.acting)() {
            return Err(said("Act on Sessions is off"));
        }
        if action == Action::Start {
            return self.run_start(row);
        }
        let id = row.change["session"].as_str().unwrap_or_default();
        let target = self
            .dir
            .find(id)
            .ok_or_else(|| said("the session is gone"))?;
        if action == Action::Resume {
            self.check_resumable(&target, false)?;
        }
        if action == Action::Continue {
            return self.run_continue(&target, &row.change);
        }
        if action.drives() {
            let by = crate::control_stops::StopBy::Agent { session: None };
            return crate::control_stops::with_stopper(by, || self.act(action, row, id));
        }
        if matches!(action, Action::Stop | Action::Interrupt | Action::Say) {
            let by = crate::control_stops::StopBy::User {
                via: row.by.clone(),
            };
            return crate::control_stops::with_stopper(by, || {
                self.execute_with(&target, action, row.change["message"].as_str(), &row.change)
            });
        }
        self.execute_with(&target, action, row.change["message"].as_str(), &row.change)
    }

    fn still_fits(&self, row: &Consent) -> Result<(), String> {
        if !(self.acting)() {
            return Err("Act on Sessions is off".to_string());
        }
        match row.change["action"].as_str() {
            Some("start") => self.start_still_fits(&row.change),
            Some("resume") => {
                let id = row.change["session"].as_str().unwrap_or_default();
                let target = self
                    .dir
                    .find(id)
                    .ok_or_else(|| "the session is gone".to_string())?;
                match target.state {
                    TargetState::Resumable | TargetState::Stopped => Ok(()),
                    TargetState::Unsure => Err(self.cannot_tell(&target).message),
                    TargetState::Continued => Err(self.went_on(&target).message),
                    TargetState::Running => Err("the session is already running".to_string()),
                    TargetState::Ended if target.tool == "notchling" => Ok(()),
                    TargetState::Ended => Err("the session can no longer be resumed".to_string()),
                }
            }
            Some("continue") => {
                let id = row.change["session"].as_str().unwrap_or_default();
                self.dir
                    .find(id)
                    .map(|_| ())
                    .ok_or_else(|| "the session is gone".to_string())
            }
            _ => {
                let id = row.change["session"].as_str().unwrap_or_default();
                self.dir
                    .find(id)
                    .ok_or_else(|| "the session is gone".to_string())?;
                self.unchanged(row, id)
            }
        }
    }
}

struct Apply(Weak<SessionAsks>);

impl Handler for Apply {
    fn recheck(&self, row: &Consent) -> Result<(), String> {
        match self.0.upgrade() {
            Some(asks) => asks.still_fits(row),
            None => Err("stopping".to_string()),
        }
    }

    fn apply(
        &self,
        row: &Consent,
        _by: Option<Answerer>,
        _device: Option<&str>,
    ) -> Result<Value, String> {
        match self.0.upgrade() {
            Some(asks) => asks.apply_row(row),
            None => Err("stopping".to_string()),
        }
    }

    fn apply_failing(
        &self,
        row: &Consent,
        _by: Option<Answerer>,
        _device: Option<&str>,
    ) -> Result<Value, Failure> {
        let asks = self.0.upgrade().ok_or_else(Failure::unspoken)?;
        asks.apply_row_api(row).map_err(|e| Failure::of_api(&e))
    }

    fn slow(&self, row: &Consent) -> bool {
        SessionAsks::start_is_slow(&row.change)
    }

    fn shape(&self, row: &Consent, view: &mut Value, agent: bool) {
        let answer = row.change["action"] == json!("choose");
        if agent && (answer || !row.state.open()) {
            if let Some(change) = view.get_mut("change").and_then(Value::as_object_mut) {
                change.remove("message");
                change.remove("question");
            }
        }
    }
}

impl OpGroup for SessionAsks {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        matches!(
            op,
            ops::SESSION_START
                | ops::SESSION_SAY
                | ops::SESSION_HALT
                | ops::SESSION_DISCARD
                | ops::SESSION_RESUME
                | ops::SESSION_CONTINUE
                | ops::SESSION_CHOOSE
                | ops::SESSION_RUN
                | ops::SESSION_PICK
                | ops::SESSION_BROWSE
                | ops::SESSION_TUNE
                | ops::SESSION_GRANTS_END
        )
        .then_some(OpSpec::AGENT_ACTS)
        .or_else(|| {
            matches!(op, ops::SESSION_GRANTS | ops::SESSION_COMMANDS).then_some(OpSpec::AGENT_READ)
        })
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::SESSION_START => self.start(caller, args),
            ops::SESSION_SAY => self.drive(caller, args, Action::Say),
            ops::SESSION_HALT => self.halt(caller, args),
            ops::SESSION_DISCARD => self.drive(caller, args, Action::Remove),
            ops::SESSION_RESUME => self.resume(caller, args),
            ops::SESSION_CONTINUE => self.continue_on(caller, args),
            ops::SESSION_CHOOSE => self.choose(caller, args),
            ops::SESSION_RUN => self.run_command(caller, args),
            ops::SESSION_PICK => self.pick(caller, args),
            ops::SESSION_BROWSE => self.browse(caller, args),
            ops::SESSION_TUNE => self.tune(caller, args),
            ops::SESSION_GRANTS => self.grants(caller),
            ops::SESSION_COMMANDS => self.session_commands(caller, args),
            ops::SESSION_GRANTS_END => self.end_grant(caller, args),
            _ => Err(ApiError::internal(format!("{op} has no handler"))),
        }
    }

    fn session_ids(&self, row: &str) -> Vec<String> {
        self.dir.find_removable(row).map_or_else(Vec::new, |found| {
            std::iter::once(found.id).chain(found.also).collect()
        })
    }

    fn session_removed(&self, row: &str) {
        self.consent.end_say_grants_of(row);
    }
}

#[path = "action.rs"]
mod action;
pub use action::Action;

#[path = "acts.rs"]
mod acts;
use acts::Stopper;

#[path = "asks_start.rs"]
mod starting;
pub use starting::DEFAULT_TOOL;

#[path = "continue.rs"]
mod continuing;

#[path = "asks_say.rs"]
mod say;

#[path = "asks_commands.rs"]
mod listing;

#[path = "asks_grants.rs"]
mod granted;

#[path = "names.rs"]
pub mod names;

#[cfg(test)]
#[path = "asks_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "asks_issue_558_tests.rs"]
mod issue_558_tests;
