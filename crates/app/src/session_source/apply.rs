use std::path::PathBuf;

use notchling_engine::sessions::Agent;
use notchling_local_api::{topics, Event};
use serde_json::Value;

use super::{now_ms, remote_codex, remote_shells, JobMarks, Link, Others, Shared};

impl Shared {
    pub(super) fn apply(&self, event: Event) {
        match event.event.as_str() {
            topics::SESSIONS_CHANGED => {
                self.set_job_marks(JobMarks::of(&event.data));
                if let Ok(agents) = serde_json::from_value::<Vec<Agent>>(event.data) {
                    self.set(Link::Daemon, Some(agents));
                }
            }
            topics::SESSIONS_REMOTE_SHELL => {
                if let Ok(rows) = serde_json::from_value::<Vec<Agent>>(event.data) {
                    self.set_shells(remote_shells(rows));
                }
            }
            topics::SESSIONS_REMOTE_CODEX => {
                if let Ok(rows) = serde_json::from_value::<Vec<Agent>>(event.data) {
                    self.set_remote_codex(remote_codex(rows));
                }
            }
            topics::SESSIONS_OTHERS => {
                if let Some(others) = Others::from_event(&event.data) {
                    self.set_others(Some(others));
                }
            }
            topics::PROMPT_PENDING | topics::PROMPT_RESOLVED => {
                let mut prompts = self
                    .state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .prompts
                    .clone();
                if let Some(list) = &mut prompts {
                    held_change(list, &event);
                    self.set_prompts(prompts);
                }
            }
            topics::OUTBOX_CHANGED | topics::OUTBOX_REMOVED => {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                let removal = event.event == topics::OUTBOX_REMOVED;
                if state.outbox.apply(&event, now_ms()) || removal {
                    state.generation += 1;
                }
            }
            topics::ASK_CHANGED | topics::ASK_REMOVED => {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if state.asks.apply(&event.event, &event.data) {
                    state.generation += 1;
                }
            }
            topics::RELOAD_CHANGED => {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if state.reloads.apply(&event.data) {
                    state.generation += 1;
                }
            }
            topics::CHECKS_GATE => {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if state.gates.apply(&event.data) {
                    state.generation += 1;
                }
            }
            topics::CHAT_OPEN_FILE => {
                if let Some(path) = event.data.get("path").and_then(Value::as_str) {
                    let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    state.opens.push(PathBuf::from(path));
                    state.generation += 1;
                }
            }
            topics::INBOX_OPEN => {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                state.inbox_asked = true;
            }
            topics::SETTINGS_OPEN => {
                if let Some(key) = event.data.get("key").and_then(Value::as_str) {
                    let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    state.settings_opens.push(key.to_owned());
                    state.generation += 1;
                }
            }
            topics::CODEX_TURN | topics::SESSION_CHANGED => {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if state.tools.apply(&event) {
                    state.generation += 1;
                }
            }
            _ => {}
        }
    }
}

pub(super) fn held_change(list: &mut Vec<Value>, event: &Event) {
    let id = event.data.get("id").cloned().unwrap_or(Value::Null);
    match event.event.as_str() {
        topics::PROMPT_PENDING => {
            if !list.iter().any(|p| p.get("id") == Some(&id)) {
                list.push(event.data.clone());
            }
        }
        topics::PROMPT_RESOLVED => list.retain(|p| p.get("id") != Some(&id)),
        _ => {}
    }
}
