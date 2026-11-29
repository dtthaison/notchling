use crate::hook_fence::{read_fence, Seen};
use crate::layout::Layout;
use notchling_engine::bots::plan_fence::{
    decide, file_name, BotFence, Verdict, ALLOWED, BAD_INPUT, FENCE_DIR, NO_FENCE,
};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const DECISION_BUDGET: Duration = Duration::from_secs(3);
pub const TOO_SLOW: &str = "That check took too long, so the call is refused.";
const MAX_INPUT: u64 = 16 * 1024 * 1024;

pub type Resolve = Arc<dyn Fn(&Path) -> Option<PathBuf> + Send + Sync>;

fn decision(kind: &str, reason: &str) -> Value {
    json!({"hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": kind,
        "permissionDecisionReason": reason}})
}

pub fn deny_value(reason: &str) -> Value {
    decision("deny", reason)
}

pub fn allow_value() -> Value {
    decision("allow", ALLOWED)
}

pub fn fence_path(data: &Path, run: &str) -> Option<PathBuf> {
    Some(data.join(FENCE_DIR).join(file_name(run)?))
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

pub fn answer(event: Option<&Value>, data: &Path, run: &str) -> Option<Value> {
    answer_with(event, data, run, now_ms(), real_resolve(), DECISION_BUDGET)
}

pub fn answer_with(
    event: Option<&Value>,
    data: &Path,
    run: &str,
    now: i64,
    resolve: Resolve,
    budget: Duration,
) -> Option<Value> {
    let Some(event) = event else {
        return Some(deny_value(BAD_INPUT));
    };
    if event.get("hook_event_name").and_then(Value::as_str) != Some("PreToolUse") {
        return None;
    }
    let Some(path) = fence_path(data, run) else {
        return Some(deny_value(NO_FENCE));
    };
    let fence = match read_fence(&path) {
        Seen::Absent => return Some(deny_value(NO_FENCE)),
        Seen::Unreadable => return Some(deny_value(BAD_INPUT)),
        Seen::Bytes(bytes) => match BotFence::parse(&bytes) {
            Some(fence) if fence.run == run => fence,
            _ => return Some(deny_value(BAD_INPUT)),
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
        return Some(deny_value(TOO_SLOW));
    }
    Some(match rx.recv_timeout(budget) {
        Ok(Verdict::Allow) => allow_value(),
        Ok(Verdict::Deny(reason)) => deny_value(&reason),
        Err(_) => deny_value(TOO_SLOW),
    })
}

pub fn run(layout: &Layout, run: &str) -> i32 {
    let mut input = Vec::new();
    let read = std::io::stdin().take(MAX_INPUT).read_to_end(&mut input);
    let event: Option<Value> = read.ok().and_then(|_| serde_json::from_slice(&input).ok());
    if let Some(out) = answer(event.as_ref(), &layout.data_dir, run) {
        if let Ok(text) = serde_json::to_vec(&out) {
            let mut stdout = std::io::stdout();
            let _ = stdout.write_all(&text);
            let _ = stdout.flush();
        }
    }
    0
}

#[cfg(test)]
#[path = "hook_bots_tests.rs"]
mod tests;
