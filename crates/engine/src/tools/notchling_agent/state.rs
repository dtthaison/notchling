use super::sink::{Change, Delivery, Event, Route, RunError, Timing};
use crate::tools::acp::{asked_id, ConfigOption, Permission};
use crate::words::chat as words;
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Receiver, Sender};

pub(super) type Accept = Sender<Result<(), String>>;
pub(super) type Loaded = Receiver<Result<(), RunError>>;

pub(super) const NAME: &str = "Notchling Agent";

pub(super) type Reply = (Value, Value);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Starting(usize),
    Session(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Starting,
    Loading,
    Idle,
    Working,
    Closing { turn: bool },
    Gone,
}

impl Phase {
    pub(super) fn open(self) -> bool {
        !matches!(self, Phase::Closing { .. } | Phase::Gone)
    }

    pub(super) fn turn(self) -> bool {
        matches!(self, Phase::Working | Phase::Closing { turn: true })
    }

    fn ready(self) -> bool {
        matches!(self, Phase::Idle | Phase::Working)
    }

    fn streams(self) -> bool {
        self.ready() || self.turn()
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Held {
    pub(super) text: String,
    pub(super) outbox: String,
    pub(super) delivery: Delivery,
}

#[derive(Default)]
struct Compaction {
    since: f64,
    asked: bool,
    announced: bool,
    stopped: bool,
}

struct Asked {
    outbox: String,
    accepted: bool,
    tell: Option<Accept>,
    at: f64,
}

struct Post {
    outbox: String,
    at: f64,
}

struct Waiting {
    rpc_id: Value,
    call: String,
    asked: String,
    since: f64,
}

#[derive(Default)]
pub(super) struct Reaped {
    pub(super) replies: Vec<Reply>,
    pub(super) close: bool,
}

pub(super) struct St {
    phase: Phase,
    key: Key,
    config: Vec<ConfigOption>,
    permission: Option<(Permission, f64)>,
    ask: Option<Waiting>,
    opened_at: f64,
    last_used: f64,
    held: Vec<Held>,
    asked: Option<Asked>,
    turns: usize,
    can_compact: bool,
    compaction: Option<Compaction>,
    posts: Vec<Post>,
    shown: bool,
    loads: Vec<Sender<Result<(), RunError>>>,
    why: Option<String>,
    out: Sender<Event>,
}

fn stopped() -> String {
    format!("{NAME} stopped.")
}

fn duplicate(answer: &Value) -> bool {
    let meta = answer.get("_meta");
    meta.and_then(|m| m.get("duplicate"))
        .and_then(Value::as_bool)
        == Some(true)
}

fn unanswered() -> Value {
    json!({"notchling": {"unanswered": true}})
}

fn left_open((id, mut result): Reply) -> Reply {
    result["_meta"] = unanswered();
    (id, result)
}

fn ended(result: Result<Value, String>) -> (Option<String>, Option<String>) {
    match result {
        Ok(r) => (
            r.get("stopReason")
                .and_then(Value::as_str)
                .map(String::from),
            None,
        ),
        Err(e) => (None, Some(e)),
    }
}

fn answered(result: Result<Value, String>, stopped: bool) -> (Change, Result<(), String>) {
    let reply = result.as_ref();
    let compacted = reply.is_ok_and(|r| r["compacted"].as_bool() != Some(false));
    let told = |stop: &str, error: Option<String>, reason: Option<String>| Change::Compacted {
        stop: Some(stop.to_string()),
        compacted: Some(compacted),
        error,
        reason,
    };
    if compacted {
        return (told("end_turn", None, None), Ok(()));
    }
    if stopped {
        return (told("cancelled", None, None), Ok(()));
    }
    match result {
        Ok(reply) => {
            let reason = reply["reason"].as_str().map(String::from);
            let why = reason.clone();
            let why = why.unwrap_or_else(|| words::slash_compact_nothing().to_string());
            (told("end_turn", None, reason), Err(why))
        }
        Err(e) => (told("end_turn", Some(e.clone()), None), Err(e)),
    }
}

pub(super) fn cancelled() -> Value {
    json!({"outcome": {"outcome": "cancelled"}})
}

impl St {
    pub(super) fn new(key: Key, now: f64, out: Sender<Event>) -> St {
        St {
            phase: match key {
                Key::Starting(_) => Phase::Starting,
                Key::Session(_) => Phase::Loading,
            },
            key,
            config: Vec::new(),
            permission: None,
            ask: None,
            opened_at: now,
            last_used: now,
            held: Vec::new(),
            asked: None,
            turns: 0,
            can_compact: false,
            compaction: None,
            posts: Vec::new(),
            shown: false,
            loads: Vec::new(),
            why: None,
            out,
        }
    }

    pub(super) fn when_loaded(&mut self) -> Result<Option<Loaded>, RunError> {
        match self.phase {
            Phase::Starting | Phase::Loading => {
                let (tell, loaded) = channel();
                self.loads.push(tell);
                Ok(Some(loaded))
            }
            Phase::Idle | Phase::Working => Ok(None),
            Phase::Closing { .. } => Err(RunError::Closing),
            Phase::Gone => {
                let why = self.why.clone();
                Err(RunError::Refused(why.unwrap_or_else(stopped)))
            }
        }
    }

    fn tell_loads(&mut self, loaded: impl Fn() -> Result<(), RunError>) {
        for tell in std::mem::take(&mut self.loads) {
            let _ = tell.send(loaded());
        }
    }

    pub(super) fn expect_accept(&mut self, outbox: &str, tell: Accept) {
        if let Some(asked) = self.asked.as_mut().filter(|a| a.outbox == outbox) {
            asked.tell = Some(tell);
        }
    }

    pub(super) fn accepted(&mut self, outbox: &str) {
        let Some(asked) = self.asked.as_mut().filter(|a| a.outbox == outbox) else {
            return;
        };
        asked.accepted = true;
        let tell = asked.tell.take();
        self.sync();
        if let Some(tell) = tell {
            let _ = tell.send(Ok(()));
        }
    }

    fn in_turn(&self) -> bool {
        self.asked.is_some() || self.turns > 0
    }

    fn accepted_prompt(&self) -> bool {
        self.asked.as_ref().is_some_and(|a| a.accepted)
    }

    fn running(&self) -> bool {
        self.turns > 0 || self.compaction.is_some() || self.accepted_prompt()
    }

    fn busy(&self) -> bool {
        self.in_turn() || self.compaction.is_some() || !self.posts.is_empty()
    }

    fn only_compacting(&self) -> bool {
        self.compaction.is_some() && self.turns == 0 && !self.accepted_prompt()
    }

    pub(super) fn turn_runs(&self) -> bool {
        self.phase.turn() && !self.only_compacting()
    }

    pub(super) fn compacting(&self) -> bool {
        self.phase.turn() && self.only_compacting()
    }

    fn compaction_since(&mut self, now: f64) -> &mut Compaction {
        self.compaction.get_or_insert_with(|| Compaction {
            since: now,
            ..Compaction::default()
        })
    }

    pub(super) fn compaction_asked(&mut self, now: f64) {
        self.compaction_since(now).asked = true;
        self.last_used = now;
        self.sync();
    }

    pub(super) fn compaction_answered(
        &mut self,
        now: f64,
        result: Result<Value, String>,
    ) -> Result<(), String> {
        let asked = self.compaction.as_mut().filter(|c| c.asked);
        let stopped = asked.as_ref().is_some_and(|c| c.stopped);
        let (told, outcome) = answered(result, stopped);
        if let Some(compaction) = asked {
            compaction.asked = false;
            if !compaction.announced {
                self.compaction_over(now, told);
            }
        }
        outcome
    }

    fn announced_ended(
        &mut self,
        now: f64,
        result: Result<Value, String>,
        compacted: Option<bool>,
    ) {
        let announced = self.compaction.as_mut().filter(|c| c.announced);
        let Some(compaction) = announced else {
            return;
        };
        compaction.announced = false;
        if compaction.asked {
            return;
        }
        let (stop, error) = ended(result);
        let told = Change::Compacted {
            stop,
            compacted,
            error,
            reason: None,
        };
        self.compaction_over(now, told);
    }

    fn compaction_over(&mut self, now: f64, told: Change) {
        self.compaction = None;
        self.last_used = now;
        self.shown = false;
        self.say(told);
        self.sync();
    }

    pub(super) fn compaction_overdue(&self, now: f64, limit: f64) -> bool {
        self.compaction
            .as_ref()
            .is_some_and(|c| now - c.since > limit)
    }

    fn sync(&mut self) {
        let busy = self.busy();
        self.phase = match self.phase {
            Phase::Idle if busy => Phase::Working,
            Phase::Working if !busy => Phase::Idle,
            Phase::Closing { .. } => Phase::Closing { turn: busy },
            other => other,
        };
        if self.phase == Phase::Working && self.running() && !self.shown {
            self.shown = true;
            self.say(match self.only_compacting() {
                true => Change::Compacting,
                false => Change::Working,
            });
        }
    }

    pub(super) fn queued_started(&mut self, now: f64, compaction: bool) {
        if matches!(self.phase, Phase::Starting | Phase::Loading | Phase::Gone) {
            return;
        }
        match compaction {
            true => self.compaction_since(now).announced = true,
            false => self.turns += 1,
        }
        self.last_used = now;
        self.sync();
    }

    pub(super) fn queued_ended(
        &mut self,
        now: f64,
        result: Result<Value, String>,
        compaction: bool,
        compacted: Option<bool>,
    ) {
        if compaction {
            return self.announced_ended(now, result, compacted);
        }
        if self.turns == 0 {
            return;
        }
        self.turns -= 1;
        self.end(now, result);
    }

    pub(super) fn posted(&mut self, now: f64, outbox: &str) {
        if let Some(at) = self.posts.iter().position(|p| p.outbox == outbox) {
            self.posts.remove(at);
            self.last_used = now;
            self.sync();
        }
    }

    pub(super) fn phase(&self) -> Phase {
        self.phase
    }

    pub(super) fn key(&self) -> &Key {
        &self.key
    }

    pub(super) fn session(&self) -> Option<&str> {
        match &self.key {
            Key::Session(id) => Some(id),
            Key::Starting(_) => None,
        }
    }

    pub(super) fn config(&self) -> &[ConfigOption] {
        &self.config
    }

    pub(super) fn permission(&self) -> Option<&Permission> {
        self.permission.as_ref().map(|(p, _)| p)
    }

    pub(super) fn last_used(&self) -> f64 {
        self.last_used
    }

    pub(super) fn idle(&self) -> bool {
        self.phase == Phase::Idle && self.permission.is_none() && self.ask.is_none()
    }

    pub(super) fn overdue(&self, now: f64, load: f64) -> bool {
        let late = |since: f64| now - since > load;
        match self.phase {
            Phase::Starting | Phase::Loading => late(self.opened_at),
            Phase::Working => {
                let asked = self.asked.as_ref();
                asked.is_some_and(|a| !a.accepted && late(a.at))
                    || self.posts.iter().any(|p| late(p.at))
            }
            _ => false,
        }
    }

    pub(super) fn announced(&mut self, reply: &Value) {
        let meta = reply.pointer("/agentCapabilities/_meta/notchling/compact");
        self.can_compact = meta.and_then(Value::as_bool) == Some(true);
    }

    pub(super) fn can_compact(&self) -> bool {
        self.can_compact
    }

    pub(super) fn loading(&self) -> bool {
        matches!(self.phase, Phase::Starting | Phase::Loading)
    }

    pub(super) fn usable(&self) -> Result<(), RunError> {
        if self.phase.open() {
            Ok(())
        } else {
            Err(RunError::Closing)
        }
    }

    fn tell(&self, change: Change) {
        if let Some(id) = self.session() {
            let _ = self.out.send((id.to_string(), change));
        }
    }

    fn say(&self, change: Change) {
        if self.phase != Phase::Gone {
            self.tell(change);
        }
    }

    pub(super) fn touch(&mut self, now: f64) -> Result<(), RunError> {
        self.usable()?;
        self.last_used = now;
        Ok(())
    }

    pub(super) fn unhold(&mut self, outbox: &str) -> bool {
        let before = self.held.len();
        self.held.retain(|held| held.outbox != outbox);
        self.held.len() != before
    }

    pub(super) fn hold(&mut self, held: Held) {
        if self.phase == Phase::Loading {
            self.held.push(held);
        }
    }

    pub(super) fn adopt(&mut self, id: &str, now: f64, result: &Value) -> bool {
        if self.phase != Phase::Starting {
            return false;
        }
        self.key = Key::Session(id.to_string());
        self.started(now, result);
        true
    }

    pub(super) fn loaded(&mut self, now: f64, result: &Value) -> Vec<(Route, Held)> {
        if self.phase != Phase::Loading {
            return Vec::new();
        }
        self.started(now, result);
        let held = std::mem::take(&mut self.held);
        held.into_iter()
            .map(|h| (self.turn(now, &h.outbox, h.delivery), h))
            .collect()
    }

    fn started(&mut self, now: f64, result: &Value) {
        self.phase = Phase::Idle;
        self.last_used = now;
        self.config = ConfigOption::parse(result.get("configOptions"));
        self.say(Change::Started);
        self.tell_loads(|| Ok(()));
    }

    fn turn(&mut self, now: f64, outbox: &str, delivery: Delivery) -> Route {
        if self.busy() {
            self.posts.push(Post {
                outbox: outbox.to_string(),
                at: now,
            });
            return match delivery {
                Delivery::Queue => Route::Queue,
                Delivery::Steer => Route::Steer,
            };
        }
        self.asked = Some(Asked {
            outbox: outbox.to_string(),
            accepted: false,
            tell: None,
            at: now,
        });
        self.sync();
        Route::Prompt
    }

    pub(super) fn prompt(
        &mut self,
        now: f64,
        text: &str,
        outbox: &str,
        delivery: Delivery,
    ) -> Result<Route, RunError> {
        self.usable()?;
        self.last_used = now;
        if self.phase.ready() {
            return Ok(self.turn(now, outbox, delivery));
        }
        self.held.push(Held {
            text: text.to_string(),
            outbox: outbox.to_string(),
            delivery,
        });
        Ok(Route::Loading)
    }

    pub(super) fn turn_ended(&mut self, now: f64, result: Result<Value, String>) {
        let Some(asked) = self.asked.take() else {
            return;
        };
        if let Some(tell) = asked.tell {
            let _ = tell.send(result.clone().map(|_| ()));
        }
        let own = match &result {
            Ok(answer) => !duplicate(answer),
            Err(_) => asked.accepted,
        };
        if own && !self.shown {
            self.shown = true;
            self.say(Change::Working);
        }
        if own || (self.turns == 0 && self.compaction.is_none()) {
            self.end(now, result);
        } else {
            self.sync();
        }
    }

    fn end(&mut self, now: f64, result: Result<Value, String>) {
        self.last_used = now;
        self.settle();
        let (stop, error) = ended(result);
        if self.shown {
            self.shown = false;
            self.say(Change::TurnEnded { stop, error });
        }
        self.sync();
    }

    pub(super) fn permission_asked(&mut self, permission: Permission, now: f64) -> Vec<Reply> {
        match self.phase {
            Phase::Idle | Phase::Working => {
                let old = self.drop_permission("cancelled");
                self.say(Change::Permission(Box::new(permission.clone())));
                self.permission = Some((permission, now));
                old.into_iter()
                    .map(|p| left_open((p.rpc_id, cancelled())))
                    .collect()
            }
            Phase::Starting | Phase::Loading => vec![left_open((permission.rpc_id, cancelled()))],
            Phase::Closing { .. } | Phase::Gone => Vec::new(),
        }
    }

    pub(super) fn asked(
        &mut self,
        rpc_id: &Value,
        call: String,
        question: String,
        options: Vec<String>,
        now: f64,
    ) -> Vec<Reply> {
        match self.phase {
            Phase::Idle | Phase::Working => {
                let old = self.drop_ask(false);
                let asked = asked_id(rpc_id);
                self.say(Change::Ask {
                    rpc_id: asked.clone(),
                    question,
                    options,
                });
                self.ask = Some(Waiting {
                    rpc_id: rpc_id.clone(),
                    call,
                    asked,
                    since: now,
                });
                old.into_iter()
                    .map(|id| left_open((id, json!({}))))
                    .collect()
            }
            Phase::Starting | Phase::Loading => vec![left_open((rpc_id.clone(), json!({})))],
            Phase::Closing { .. } | Phase::Gone => Vec::new(),
        }
    }

    fn drop_permission(&mut self, outcome: &str) -> Option<Permission> {
        let (permission, _) = self.permission.take()?;
        self.say(Change::PermissionGone {
            rpc_id: permission.rpc_text(),
            outcome: outcome.to_string(),
        });
        Some(permission)
    }

    fn drop_ask(&mut self, answered: bool) -> Option<Value> {
        let waiting = self.ask.take()?;
        self.say(Change::AskGone {
            rpc_id: waiting.asked,
            answered,
        });
        Some(waiting.rpc_id)
    }

    pub(super) fn withdrawn(&mut self, kind: &str, call: &str, reason: &str) {
        let outcome = if reason == "timeout" {
            "timeout"
        } else {
            "cancelled"
        };
        match kind {
            "permission" if self.permission().is_some_and(|p| p.call.id == call) => {
                self.drop_permission(outcome);
            }
            "ask" if self.ask.as_ref().is_some_and(|a| a.call == call) => {
                self.drop_ask(false);
            }
            _ => {}
        }
    }

    fn settle(&mut self) -> Vec<Reply> {
        let permission = self.drop_permission("cancelled");
        let ask = self.drop_ask(false);
        let permission = permission.into_iter().map(|p| (p.rpc_id, cancelled()));
        permission
            .chain(ask.into_iter().map(|id| (id, json!({}))))
            .collect()
    }

    pub(super) fn answer_permission(
        &mut self,
        rpc_id: &str,
        option: Option<&str>,
    ) -> Result<(String, Reply), RunError> {
        let waiting = self
            .permission()
            .filter(|p| p.rpc_text() == rpc_id)
            .ok_or_else(|| RunError::Refused("no permission with that id is waiting".into()))?;
        let (outcome, result) = match option {
            None => ("cancelled".to_string(), cancelled()),
            Some(o) => {
                let kind = waiting
                    .option(o)
                    .map(|o| o.kind.clone())
                    .ok_or_else(|| RunError::Refused("that isn't one of its options".into()))?;
                (
                    kind,
                    json!({"outcome": {"outcome": "selected", "optionId": o}}),
                )
            }
        };
        let rpc = waiting.rpc_id.clone();
        self.drop_permission(&outcome);
        Ok((outcome, (rpc, result)))
    }

    pub(super) fn answer_ask(
        &mut self,
        rpc_id: &str,
        answer: Option<&str>,
    ) -> Result<Reply, RunError> {
        let matches = self.ask.as_ref().is_some_and(|a| a.asked == rpc_id);
        let rpc = matches
            .then(|| self.drop_ask(answer.is_some()))
            .flatten()
            .ok_or_else(|| RunError::Refused("no question with that id is waiting".into()))?;
        let result = match answer {
            Some(a) => json!({"answer": a}),
            None => json!({}),
        };
        Ok((rpc, result))
    }

    pub(super) fn cancel(&mut self) -> (Vec<Reply>, bool) {
        if let Some(compaction) = self.compaction.as_mut() {
            compaction.stopped = true;
        }
        (self.settle(), self.phase == Phase::Working)
    }

    pub(super) fn chunk(&mut self, now: f64) {
        if self.phase.streams() {
            self.last_used = now;
            self.say(Change::Chunk);
        }
    }

    pub(super) fn config_changed(&mut self, fresh: Vec<ConfigOption>) {
        if fresh.is_empty() || self.phase == Phase::Gone {
            return;
        }
        self.config = fresh;
        if self.phase.streams() {
            self.say(Change::Config);
        }
    }

    pub(super) fn check_option(&self, option: &str, value: &str) -> Result<(), RunError> {
        self.usable()?;
        let known = self
            .config
            .iter()
            .find(|o| o.id == option)
            .ok_or_else(|| RunError::Refused(format!("the session has no option {option}")))?;
        if !known.values.iter().any(|v| v.value == value) {
            return Err(RunError::Refused(format!(
                "{value} isn't a value of {option}"
            )));
        }
        Ok(())
    }

    pub(super) fn option_set(&mut self, option: &str, value: &str, fresh: Vec<ConfigOption>) {
        if self.phase == Phase::Gone {
            return;
        }
        if !fresh.is_empty() {
            self.config = fresh;
        } else if let Some(o) = self.config.iter_mut().find(|o| o.id == option) {
            o.current = value.to_string();
        }
        self.say(Change::Config);
    }

    pub(super) fn expire(&mut self, now: f64, timing: &Timing) -> Reaped {
        let mut reaped = Reaped::default();
        if !self.phase.ready() {
            return reaped;
        }
        let idle = self.idle() && now - self.last_used > timing.idle;
        let stale = |since: f64| now - since > timing.permission;
        if self.permission.as_ref().is_some_and(|(_, at)| stale(*at)) {
            if let Some(p) = self.drop_permission("timeout") {
                let mut result = match p.options.iter().find(|o| o.kind.starts_with("reject")) {
                    Some(o) => json!({"outcome": {"outcome": "selected", "optionId": o.id}}),
                    None => cancelled(),
                };
                result["_meta"] = unanswered();
                reaped.replies.push((p.rpc_id, result));
            }
        }
        if self.ask.as_ref().is_some_and(|a| stale(a.since)) {
            if let Some(id) = self.drop_ask(false) {
                reaped.replies.push((id, json!({"_meta": unanswered()})));
            }
        }
        reaped.close = idle && self.close_idle();
        reaped
    }

    pub(super) fn close(&mut self) -> Option<Vec<Reply>> {
        if !self.phase.open() {
            return None;
        }
        let replies = self.settle().into_iter().map(left_open).collect();
        self.fail_held(&RunError::Closing.to_string());
        self.tell_loads(|| Err(RunError::Closing));
        if let Some(compaction) = self.compaction.as_mut() {
            compaction.stopped = true;
        }
        self.phase = Phase::Closing { turn: self.busy() };
        Some(replies)
    }

    pub(super) fn close_idle(&mut self) -> bool {
        if !self.idle() {
            return false;
        }
        self.phase = Phase::Closing { turn: false };
        true
    }

    fn fail_held(&mut self, why: &str) {
        for _ in std::mem::take(&mut self.held) {
            self.say(Change::TurnEnded {
                stop: None,
                error: Some(why.to_string()),
            });
        }
    }

    pub(super) fn gone(&mut self, why: Option<String>) -> bool {
        if self.phase == Phase::Gone {
            return false;
        }
        let why = why.unwrap_or_else(stopped);
        self.why = Some(why.clone());
        let only_compacting = self.only_compacting();
        let compaction = self.compaction.take();
        self.asked = None;
        self.turns = 0;
        self.posts.clear();
        self.tell_loads(|| Err(RunError::Refused(why.clone())));
        self.settle();
        self.fail_held(&why);
        if let Some(compaction) = compaction {
            self.shown &= !only_compacting;
            let stopped = compaction.stopped;
            self.say(Change::Compacted {
                stop: stopped.then(|| "cancelled".to_string()),
                compacted: stopped.then_some(false),
                error: (!stopped).then(|| why.clone()),
                reason: None,
            });
        }
        if std::mem::take(&mut self.shown) {
            self.say(Change::TurnEnded {
                stop: None,
                error: Some(why),
            });
        }
        self.phase = Phase::Gone;
        true
    }

    pub(super) fn left(&self) {
        if self.phase == Phase::Gone {
            self.tell(Change::Closed);
        }
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
