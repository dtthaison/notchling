use super::sink::{Change, Delivery, Event, Route, RunError, Timing};
use crate::tools::acp::{rpc_text, ConfigOption, Permission};
use serde_json::{json, Value};
use std::sync::mpsc::Sender;

pub(super) type Accept = Sender<Result<(), String>>;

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

struct Waiting {
    rpc_id: Value,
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
    accepts: Vec<(String, Accept)>,
    why: Option<String>,
    out: Sender<Event>,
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
            accepts: Vec::new(),
            why: None,
            out,
        }
    }

    pub(super) fn why(&self) -> Option<&str> {
        self.why.as_deref()
    }

    pub(super) fn expect_accept(&mut self, outbox: &str, tell: Accept) {
        self.accepts.push((outbox.to_string(), tell));
    }

    pub(super) fn accepted(&mut self, outbox: &str) {
        if let Some(at) = self.accepts.iter().position(|(o, _)| o == outbox) {
            let (_, tell) = self.accepts.remove(at);
            let _ = tell.send(Ok(()));
        }
    }

    pub(super) fn turn_started(&mut self, now: f64) {
        if self.phase != Phase::Idle {
            return;
        }
        self.phase = Phase::Working;
        self.last_used = now;
        self.say(Change::Working);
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
        matches!(self.phase, Phase::Starting | Phase::Loading) && now - self.opened_at > load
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
            .map(|h| (self.turn(h.delivery), h))
            .collect()
    }

    fn started(&mut self, now: f64, result: &Value) {
        self.phase = Phase::Idle;
        self.last_used = now;
        self.config = ConfigOption::parse(result.get("configOptions"));
        self.say(Change::Started);
    }

    fn turn(&mut self, delivery: Delivery) -> Route {
        if self.phase == Phase::Working {
            return match delivery {
                Delivery::Queue => Route::Queue,
                Delivery::Steer => Route::Steer,
            };
        }
        self.phase = Phase::Working;
        self.say(Change::Working);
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
            return Ok(self.turn(delivery));
        }
        self.held.push(Held {
            text: text.to_string(),
            outbox: outbox.to_string(),
            delivery,
        });
        Ok(Route::Loading)
    }

    pub(super) fn turn_ended(&mut self, now: f64, result: Result<Value, String>) {
        self.phase = match self.phase {
            Phase::Working => Phase::Idle,
            Phase::Closing { turn: true } => Phase::Closing { turn: false },
            _ => return,
        };
        self.last_used = now;
        self.settle();
        let (stop, error) = match result {
            Ok(r) => (
                r.get("stopReason")
                    .and_then(Value::as_str)
                    .map(String::from),
                None,
            ),
            Err(e) => (None, Some(e)),
        };
        self.say(Change::TurnEnded { stop, error });
    }

    pub(super) fn permission_asked(&mut self, permission: Permission, now: f64) -> Vec<Reply> {
        match self.phase {
            Phase::Idle | Phase::Working => {
                let old = self.drop_permission("cancelled");
                self.say(Change::Permission(Box::new(permission.clone())));
                self.permission = Some((permission, now));
                old.into_iter().map(|p| (p.rpc_id, cancelled())).collect()
            }
            Phase::Starting | Phase::Loading => vec![(permission.rpc_id, cancelled())],
            Phase::Closing { .. } | Phase::Gone => Vec::new(),
        }
    }

    pub(super) fn asked(
        &mut self,
        rpc_id: &Value,
        question: String,
        options: Vec<String>,
        now: f64,
    ) -> Vec<Reply> {
        match self.phase {
            Phase::Idle | Phase::Working => {
                let old = self.drop_ask(false);
                self.say(Change::Ask {
                    rpc_id: rpc_text(rpc_id),
                    question,
                    options,
                });
                self.ask = Some(Waiting {
                    rpc_id: rpc_id.clone(),
                    since: now,
                });
                old.into_iter().map(|id| (id, json!({}))).collect()
            }
            Phase::Starting | Phase::Loading => vec![(rpc_id.clone(), json!({}))],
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
            rpc_id: rpc_text(&waiting.rpc_id),
            answered,
        });
        Some(waiting.rpc_id)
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
        let matches = self
            .ask
            .as_ref()
            .is_some_and(|a| rpc_text(&a.rpc_id) == rpc_id);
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
                let result = match p.options.iter().find(|o| o.kind.starts_with("reject")) {
                    Some(o) => json!({"outcome": {"outcome": "selected", "optionId": o.id}}),
                    None => cancelled(),
                };
                reaped.replies.push((p.rpc_id, result));
            }
        }
        if self.ask.as_ref().is_some_and(|a| stale(a.since)) {
            if let Some(id) = self.drop_ask(false) {
                reaped.replies.push((id, json!({})));
            }
        }
        reaped.close = idle && self.close_idle();
        reaped
    }

    pub(super) fn close(&mut self) -> Option<Vec<Reply>> {
        if !self.phase.open() {
            return None;
        }
        let replies = self.settle();
        self.fail_held(&RunError::Closing.to_string());
        self.phase = Phase::Closing {
            turn: self.phase == Phase::Working,
        };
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
        let why = why.unwrap_or_else(|| format!("{NAME} stopped."));
        self.why = Some(why.clone());
        self.accepts.clear();
        self.settle();
        self.fail_held(&why);
        if self.phase.turn() {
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
