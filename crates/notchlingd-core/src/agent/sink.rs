use crate::acting_ops::Room;
use crate::agent_cards::{prompt_json, resolved_json, AskDesk, Folders};
use notchling_engine::tools::notchling_agent::list::ROW_PREFIX;
use notchling_engine::tools::notchling_agent::{Change, Sink};
use notchling_local_api::topics;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

const CHUNK_EVERY: Duration = Duration::from_millis(250);

pub type OptionsSeen = Arc<dyn Fn(&str) + Send + Sync>;

pub struct AgentSink {
    room: Arc<dyn Room>,
    last_chunk: Mutex<HashMap<String, Instant>>,
    desk: OnceLock<Weak<dyn AskDesk>>,
    folders: OnceLock<Folders>,
    options_seen: OnceLock<OptionsSeen>,
}

impl AgentSink {
    pub fn new(room: Arc<dyn Room>) -> AgentSink {
        AgentSink {
            room,
            last_chunk: Mutex::new(HashMap::new()),
            desk: OnceLock::new(),
            folders: OnceLock::new(),
            options_seen: OnceLock::new(),
        }
    }

    pub fn on_options(&self, seen: OptionsSeen) {
        let _ = self.options_seen.set(seen);
    }

    pub fn attach(&self, desk: Arc<dyn AskDesk>, folders: Folders) {
        let _ = self.desk.set(Arc::downgrade(&desk));
        let _ = self.folders.set(folders);
    }

    pub fn desk(&self) -> Option<Arc<dyn AskDesk>> {
        self.desk.get().and_then(Weak::upgrade)
    }

    fn folder(&self, session: &str) -> String {
        self.folders.get().map(|f| f(session)).unwrap_or_default()
    }

    fn card(&self, session: &str, change: &Change) {
        match change {
            Change::Permission(p) => {
                let data = prompt_json(session, &self.folder(session), p);
                self.room
                    .publish(topics::PROMPTS, topics::PROMPT_PENDING, &data);
            }
            Change::PermissionGone { rpc_id, outcome } => {
                let data = resolved_json(session, rpc_id, outcome);
                self.room
                    .publish(topics::PROMPTS, topics::PROMPT_RESOLVED, &data);
            }
            Change::Ask {
                rpc_id,
                question,
                options,
            } => {
                if let Some(desk) = self.desk() {
                    desk.raise(session, rpc_id, question, options, &self.folder(session));
                }
            }
            Change::AskGone {
                rpc_id,
                answered: false,
            } => {
                if let Some(desk) = self.desk() {
                    desk.withdraw(session, rpc_id);
                }
            }
            _ => {}
        }
    }

    fn chunk_due(&self, session: &str) -> bool {
        let mut seen = self.last_chunk.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if seen
            .get(session)
            .is_some_and(|at| now.duration_since(*at) < CHUNK_EVERY)
        {
            return false;
        }
        seen.insert(session.to_string(), now);
        true
    }
}

pub fn word(change: &Change) -> &'static str {
    match change {
        Change::Started => "started",
        Change::Working | Change::Compacting => "working",
        Change::Chunk => "chunk",
        Change::TurnEnded { .. } => "turn_ended",
        Change::Compacted { .. } => "compacted",
        Change::Permission(_) => "permission",
        Change::PermissionGone { .. } => "permission_gone",
        Change::Ask { .. } => "ask",
        Change::AskGone { .. } => "ask_gone",
        Change::Config => "config",
        Change::Closed => "closed",
    }
}

pub fn event(session: &str, change: &Change) -> Value {
    let mut data = json!({
        "id": format!("{ROW_PREFIX}{session}"),
        "session": session,
        "row": Value::Null,
        "change": word(change),
    });
    if let Change::TurnEnded { stop, error } = change {
        if let Some(stop) = stop {
            data["stop"] = json!(stop);
        }
        if let Some(error) = error {
            data["error"] = json!(error);
        }
    }
    if *change == Change::Compacting {
        data["kind"] = json!("compact");
    }
    if let Change::Compacted {
        stop,
        compacted,
        error,
        reason,
    } = change
    {
        if let Some(stop) = stop {
            data["stop"] = json!(stop);
        }
        if let Some(compacted) = compacted {
            data["compacted"] = json!(compacted);
        }
        if let Some(error) = error {
            data["error"] = json!(error);
        }
        if let Some(reason) = reason {
            data["reason"] = json!(reason);
        }
    }
    data
}

impl Sink for AgentSink {
    fn changed(&self, session: &str, change: Change) {
        if change == Change::Chunk && !self.chunk_due(session) {
            return;
        }
        if change == Change::Closed {
            self.last_chunk
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(session);
        }
        self.card(session, &change);
        if matches!(change, Change::Started | Change::Config) {
            if let Some(seen) = self.options_seen.get() {
                seen(session);
            }
        }
        self.room.publish(
            topics::TOOLS,
            topics::SESSION_CHANGED,
            &event(session, &change),
        );
    }
}

#[cfg(test)]
#[path = "sink_tests.rs"]
mod tests;
