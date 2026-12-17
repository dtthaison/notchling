use super::now_ms;
use crate::model_options::Effort;
use crate::permission::Mode;
use crate::secrets::Masker;
use crate::transcript::{Line, Shared};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Queue,
    Steer,
}

impl Delivery {
    pub fn name(self) -> &'static str {
        match self {
            Delivery::Queue => "queue",
            Delivery::Steer => "steer",
        }
    }

    pub fn parse(text: &str) -> Option<Delivery> {
        match text {
            "queue" => Some(Delivery::Queue),
            "steer" => Some(Delivery::Steer),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub id: String,
    pub text: String,
    pub delivery: Delivery,
    pub source: String,
    pub outbox: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Change {
    pub model: Option<String>,
    pub mode: Option<Mode>,
    pub effort: Option<Effort>,
}

impl Change {
    fn is_empty(&self) -> bool {
        self.model.is_none() && self.mode.is_none() && self.effort.is_none()
    }

    fn merge(&mut self, other: &Change) {
        if other.model.is_some() {
            self.model = other.model.clone();
        }
        if other.mode.is_some() {
            self.mode = other.mode;
        }
        if other.effort.is_some() {
            self.effort = other.effort;
        }
    }

    fn line(&self) -> Line {
        Line::Config {
            model: self.model.clone(),
            mode: self.mode.map(|m| m.name().to_string()),
            network: None,
            effort: self.effort.map(|e| e.name().to_string()),
        }
    }
}

#[derive(Default)]
struct State {
    counter: u64,
    pending: Vec<Pending>,
    busy: bool,
    models: Option<Vec<String>>,
    change: Change,
    unlogged: Change,
    sandbox_working: bool,
    full_without_sandbox: bool,
    failed: bool,
}

#[derive(Clone)]
pub struct Mailbox {
    state: Arc<Mutex<State>>,
    writer: Option<Shared>,
    masker: Masker,
}

impl Mailbox {
    pub(super) fn new(writer: Option<Shared>, masker: Masker) -> Mailbox {
        Mailbox {
            state: Arc::new(Mutex::new(State::default())),
            writer,
            masker,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn write(&self, state: &mut State, line: Line) {
        if let Some(writer) = &self.writer {
            if writer.append(now_ms(), line).is_err() {
                state.failed = true;
            }
        }
    }

    pub fn queue(&self, text: &str, source: &str, outbox: Option<&str>) -> String {
        self.put(text, source, outbox, Delivery::Queue)
    }

    pub fn steer(&self, text: &str, source: &str, outbox: Option<&str>) -> String {
        self.put(text, source, outbox, Delivery::Steer)
    }

    fn put(&self, text: &str, source: &str, outbox: Option<&str>, delivery: Delivery) -> String {
        let mut state = self.lock();
        state.counter += 1;
        let id = format!("q{}", state.counter);
        let pending = Pending {
            id: id.clone(),
            text: text.to_string(),
            delivery,
            source: source.to_string(),
            outbox: outbox.map(str::to_string),
        };
        let line = Line::Queued {
            id: id.clone(),
            text: self.masker.mask(text),
            delivery: delivery.name().to_string(),
            source: source.to_string(),
            outbox: pending.outbox.clone(),
        };
        self.write(&mut state, line);
        state.pending.push(pending);
        id
    }

    pub fn promote(&self, id: &str) -> bool {
        let mut state = self.lock();
        match state.pending.iter_mut().find(|p| p.id == id) {
            Some(pending) => {
                pending.delivery = Delivery::Steer;
                true
            }
            None => false,
        }
    }

    pub fn take_back(&self, id: &str) -> bool {
        let mut state = self.lock();
        let Some(at) = state.pending.iter().position(|p| p.id == id) else {
            return false;
        };
        state.pending.remove(at);
        self.write(
            &mut state,
            Line::Dropped {
                id: id.to_string(),
                reason: "taken_back".to_string(),
            },
        );
        true
    }

    pub fn drop_all(&self, reason: &str) -> Vec<String> {
        let mut state = self.lock();
        let dropped = std::mem::take(&mut state.pending);
        for pending in &dropped {
            self.write(
                &mut state,
                Line::Dropped {
                    id: pending.id.clone(),
                    reason: reason.to_string(),
                },
            );
        }
        dropped.into_iter().map(|p| p.id).collect()
    }

    pub fn forget(&self, ids: &[String], reason: &str) {
        let mut state = self.lock();
        for id in ids {
            let line = Line::Dropped {
                id: id.clone(),
                reason: reason.to_string(),
            };
            self.write(&mut state, line);
        }
    }

    pub fn has_pending(&self) -> bool {
        !self.lock().pending.is_empty()
    }

    pub fn pending(&self) -> Vec<Pending> {
        self.lock().pending.clone()
    }

    pub fn set_models(&self, models: Vec<String>) {
        self.lock().models = Some(models);
    }

    pub fn models(&self) -> Option<Vec<String>> {
        self.lock().models.clone()
    }

    pub fn has_models(&self) -> bool {
        self.lock().models.is_some()
    }

    pub fn set_model(&self, model: &str) -> Result<(), String> {
        let mut state = self.lock();
        if let Some(models) = &state.models {
            if !models.iter().any(|m| m == model) {
                return Err(format!("The endpoint has no model named {model}."));
            }
        }
        self.record(
            &mut state,
            Change {
                model: Some(model.to_string()),
                ..Change::default()
            },
        );
        Ok(())
    }

    pub fn set_mode(&self, mode: Mode, may_choose_full: bool) -> Result<(), String> {
        let mut state = self.lock();
        if mode == Mode::Auto {
            crate::permission::auto_supported(cfg!(windows))?;
        }
        if mode.bounds() == Mode::Full {
            if !may_choose_full {
                let name = if mode == Mode::Full { "Full" } else { "Auto" };
                return Err(format!("Only the user can choose {name} mode."));
            }
            if !state.sandbox_working && !state.full_without_sandbox {
                return Err(crate::sandbox::FULL_REQUIRES_SANDBOX.to_string());
            }
        }
        self.record(
            &mut state,
            Change {
                mode: Some(mode),
                ..Change::default()
            },
        );
        Ok(())
    }

    pub fn set_effort(&self, effort: Effort) {
        let mut state = self.lock();
        self.record(
            &mut state,
            Change {
                effort: Some(effort),
                ..Change::default()
            },
        );
    }

    fn record(&self, state: &mut State, change: Change) {
        if !state.busy {
            self.write(state, change.line());
        } else {
            state.unlogged.merge(&change);
        }
        state.change.merge(&change);
    }

    pub(super) fn set_sandbox(&self, working: bool, full_without_sandbox: bool) {
        let mut state = self.lock();
        state.sandbox_working = working;
        state.full_without_sandbox = full_without_sandbox;
    }

    pub(super) fn begin_turn(&self) {
        self.lock().busy = true;
    }

    pub(super) fn end_turn(&self) -> Change {
        let mut state = self.lock();
        state.busy = false;
        self.flush(&mut state)
    }

    fn flush(&self, state: &mut State) -> Change {
        let change = std::mem::take(&mut state.change);
        let unlogged = std::mem::take(&mut state.unlogged);
        if !unlogged.is_empty() {
            self.write(state, unlogged.line());
        }
        change
    }

    pub(super) fn seed(&self, used: u64) {
        let mut state = self.lock();
        state.counter = state.counter.max(used);
    }

    pub(super) fn failed(&self) -> bool {
        self.lock().failed
    }

    pub(super) fn take_steers(&self) -> Vec<Pending> {
        let mut state = self.lock();
        let (steers, rest) = std::mem::take(&mut state.pending)
            .into_iter()
            .partition(|p| p.delivery == Delivery::Steer);
        state.pending = rest;
        steers
    }

    pub(super) fn take_next(&self) -> Option<Pending> {
        let mut state = self.lock();
        if state.pending.is_empty() {
            None
        } else {
            Some(state.pending.remove(0))
        }
    }

    pub(super) fn take_change(&self) -> Change {
        let mut state = self.lock();
        self.flush(&mut state)
    }
}

#[cfg(test)]
#[path = "mailbox_tests.rs"]
mod tests;
