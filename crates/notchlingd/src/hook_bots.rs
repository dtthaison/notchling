use crate::hook_fence::{read_fence, Seen};
use notchling_engine::bots::plan_fence::{
    decide, file_name, BotFence, Verdict, BAD_INPUT, FENCE_DIR,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const DECISION_BUDGET: Duration = Duration::from_secs(3);
pub const TOO_SLOW: &str = "That check took too long, so the call is refused.";

pub type Resolve = Arc<dyn Fn(&Path) -> Option<PathBuf> + Send + Sync>;

pub fn deny_value(reason: &str) -> Value {
    json!({"hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "deny",
        "permissionDecisionReason": reason}})
}

pub fn fence_path(data: &Path, session: &str) -> Option<PathBuf> {
    Some(data.join(FENCE_DIR).join(file_name(session)?))
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

pub fn real_resolve() -> Resolve {
    Arc::new(|p: &Path| std::fs::canonicalize(p).ok())
}

pub fn answer(event: &Value, data: &Path) -> Option<Option<Value>> {
    answer_with(event, data, now_ms(), real_resolve(), DECISION_BUDGET)
}

pub fn answer_with(
    event: &Value,
    data: &Path,
    now: i64,
    resolve: Resolve,
    budget: Duration,
) -> Option<Option<Value>> {
    if event.get("hook_event_name").and_then(Value::as_str) != Some("PreToolUse") {
        return None;
    }
    let session = event.get("session_id").and_then(Value::as_str)?;
    let path = fence_path(data, session)?;
    let fence = match read_fence(&path) {
        Seen::Absent => return None,
        Seen::Unreadable => return Some(Some(deny_value(BAD_INPUT))),
        Seen::Bytes(bytes) => match BotFence::parse(&bytes) {
            Some(fence) if fence.session == session => fence,
            _ => return Some(Some(deny_value(BAD_INPUT))),
        },
    };
    let (tx, rx) = channel();
    let event = event.clone();
    let spawned = std::thread::Builder::new()
        .name("hook-bots".into())
        .spawn(move || {
            let _ = tx.send(decide(&fence, &event, now, resolve.as_ref()));
        });
    if spawned.is_err() {
        return Some(Some(deny_value(TOO_SLOW)));
    }
    Some(match rx.recv_timeout(budget) {
        Ok(Verdict::Allow) => None,
        Ok(Verdict::Deny(reason)) => Some(deny_value(&reason)),
        Err(_) => Some(deny_value(TOO_SLOW)),
    })
}

#[cfg(test)]
#[path = "hook_bots_tests.rs"]
mod tests;
