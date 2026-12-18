use crate::contract;
use notchling_agent::ask_card::{Card, Cards, Reply};
use notchling_engine::ask::WAIT_MS_MAX;
use notchling_local_api::ops;
use notchling_locale::consent;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const OPEN_TIMEOUT: Duration = Duration::from_secs(15);
const WITHDRAW_TIMEOUT: Duration = Duration::from_secs(5);
const WAIT_SLACK: Duration = Duration::from_secs(10);
const STEP_MS: i64 = 5_000;
pub const ALLOW_CHOICE: u64 = 1;
const NO_ID: &str = "Notchling didn't answer.";
const MALFORMED: &str = "Notchling sent an answer without a state.";
const CANCELLED: &str = "the run was stopped";

pub trait CardLink: Send + Sync {
    fn call(&self, op: &str, args: Value, timeout: Duration) -> Result<Value, String>;
}

pub struct SocketLink {
    pub socket: Option<PathBuf>,
}

impl CardLink for SocketLink {
    fn call(&self, op: &str, args: Value, timeout: Duration) -> Result<Value, String> {
        let mut client =
            contract::connect(self.socket.as_deref()).map_err(|failure| failure.message)?;
        client.set_timeout(timeout);
        contract::call(&mut client, op, args).map_err(|failure| failure.message)
    }
}

pub struct DaemonCards {
    link: Box<dyn CardLink>,
}

impl DaemonCards {
    pub fn over_socket(socket: Option<PathBuf>) -> DaemonCards {
        DaemonCards::over(Box::new(SocketLink { socket }))
    }

    pub fn over(link: Box<dyn CardLink>) -> DaemonCards {
        DaemonCards { link }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

pub fn choices() -> Vec<String> {
    vec![
        consent::ALLOW.get().to_string(),
        consent::DENY.get().to_string(),
    ]
}

pub fn question(card: &Card) -> String {
    let mut lines = vec![notchling_locale::inbox::agent_card_title(&card.tool)];
    if !card.summary.is_empty() {
        lines.push(card.summary.clone());
    }
    if !card.folder.is_empty() {
        lines.push(notchling_locale::inbox::agent_card_folder(&card.folder));
    }
    if let Some(reason) = &card.reason {
        lines.push(if card.from_reviewer {
            notchling_locale::inbox::agent_card_reviewer(reason)
        } else {
            notchling_locale::inbox::agent_card_why(reason)
        });
    }
    lines.join("\n")
}

pub fn open_args(card: &Card, now: i64) -> Value {
    let span = i64::try_from(card.limit.as_millis()).unwrap_or(i64::MAX);
    json!({
        "question": question(card),
        "choices": choices(),
        "key": card.key,
        "wait": true,
        "deadlineMs": now.saturating_add(span),
    })
}

pub fn reply_of(reply: &Value) -> Result<Option<Reply>, String> {
    match reply.get("state").and_then(Value::as_str) {
        None => Err(MALFORMED.to_string()),
        Some("open") => Ok(None),
        Some("answered") | Some("delivered") => {
            let person = matches!(
                reply.get("by").and_then(Value::as_str),
                Some("mac") | Some("phone")
            );
            let allow = reply.get("choice").and_then(Value::as_u64) == Some(ALLOW_CHOICE);
            Ok(Some(if person && allow {
                Reply::Allow
            } else {
                Reply::Deny
            }))
        }
        Some("expired") => Ok(Some(Reply::Timeout)),
        Some(_) => Ok(Some(Reply::Deny)),
    }
}

impl Cards for DaemonCards {
    fn open(&self, card: &Card) -> Result<String, String> {
        let reply = self
            .link
            .call(ops::ASK_OPEN, open_args(card, now_ms()), OPEN_TIMEOUT)?;
        reply
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| NO_ID.to_string())
    }

    fn wait(&self, id: &str, limit: Duration, cancel: &AtomicBool) -> Result<Reply, String> {
        let end = Instant::now() + limit;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(CANCELLED.to_string());
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(Reply::Timeout);
            }
            let wait_ms = i64::try_from(left.as_millis())
                .unwrap_or(i64::MAX)
                .clamp(1, WAIT_MS_MAX.min(STEP_MS));
            let timeout = Duration::from_millis(wait_ms as u64) + WAIT_SLACK;
            let reply =
                self.link
                    .call(ops::ASK_WAIT, json!({"id": id, "waitMs": wait_ms}), timeout)?;
            if let Some(reply) = reply_of(&reply)? {
                return Ok(reply);
            }
        }
    }

    fn withdraw(&self, id: &str) {
        let _ = self
            .link
            .call(ops::ASK_WITHDRAW, json!({"id": id}), WITHDRAW_TIMEOUT);
    }
}

#[cfg(test)]
#[path = "agent_ask_card_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "agent_ask_card_ops_tests.rs"]
mod ops_tests;
