use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::conformance::Checked;
use super::{Capability, Tool};
use crate::tools::acp::fake::{FakeHandle, FakeSpawner, Responder};
use crate::tools::notchling_agent::{
    list, remove, Change, Delivery, Pick, Route, Runner, Sink, Timing,
};

const PARENT: &str = "5a1b0001-0000-4000-8000-000000000001";
const LATER_MS: i64 = 4_000_000_000_000;
const WAIT: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Seen(Mutex<Vec<Change>>);

impl Sink for Seen {
    fn changed(&self, _session: &str, change: Change) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(change);
    }
}

fn until(done: impl Fn() -> bool) -> bool {
    let end = Instant::now() + WAIT;
    while !done() {
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

fn responder() -> Responder {
    let next = Arc::new(AtomicUsize::new(0));
    Arc::new(move |message: &serde_json::Value, host: &FakeHandle| {
        let (Some(method), Some(id)) = (message["method"].as_str(), message.get("id")) else {
            return;
        };
        if method == "session/prompt" {
            if let Some(outbox) = message["params"]["_meta"]["outbox"].as_str() {
                host.push(
                    &serde_json::json!({"jsonrpc": "2.0", "method": "_notchling/accepted",
                    "params": {"sessionId": message["params"]["sessionId"], "outbox": outbox}}),
                );
            }
            return;
        }
        let result = match method {
            "initialize" => serde_json::json!({}),
            "session/new" => serde_json::json!({
                "sessionId": format!("s{}", next.fetch_add(1, Ordering::SeqCst)),
                "configOptions": [],
            }),
            "_notchling/take_back" => serde_json::json!({"taken": true}),
            "_notchling/queue" | "_notchling/steer" => serde_json::json!({}),
            _ => return,
        };
        host.push(&serde_json::json!({"jsonrpc": "2.0", "id": id, "result": result}));
    })
}

struct Drive {
    runner: Runner,
    spawner: Arc<FakeSpawner>,
    seen: Arc<Seen>,
}

fn drive() -> Drive {
    let spawner = Arc::new(FakeSpawner::with_responder(responder()));
    let seen = Arc::new(Seen::default());
    let runner = Runner::new(
        spawner.clone(),
        Some("/fake/notchling".to_string()),
        seen.clone(),
        Arc::new(|| 1_000.0),
        Timing {
            kill_after: 0.05,
            ..Timing::default()
        },
    );
    Drive {
        runner,
        spawner,
        seen,
    }
}

fn pick() -> Pick {
    Pick {
        endpoint: "local".into(),
        model: Some("m1".into()),
        mode: Some("ask".into()),
        ..Pick::default()
    }
}

fn working(d: &Drive) -> Option<(String, FakeHandle)> {
    let id = d.runner.start("/work", &pick()).ok()?;
    d.runner
        .prompt(&id, "/work", "go", "o1", Delivery::Queue)
        .ok()?;
    let host = d.spawner.spawned().pop()?;
    until(|| d.runner.is_working(&id)).then_some((id, host))
}

fn new(_: &Path) -> bool {
    let d = drive();
    let Ok(id) = d.runner.start("/work", &pick()) else {
        return false;
    };
    let (program, args, folder) = d.spawner.calls().remove(0);
    let Some(host) = d.spawner.spawned().pop() else {
        return false;
    };
    let made = host.requests("session/new");
    let started = until(|| d.seen.0.lock().unwrap().contains(&Change::Started));
    d.runner.close_all();
    program == "/fake/notchling"
        && args == ["agent", "acp"]
        && folder == "/work"
        && id == "s0"
        && made.len() == 1
        && made[0]["params"]["cwd"] == "/work"
        && started
}

fn stop(_: &Path) -> bool {
    let d = drive();
    let Ok(id) = d.runner.start("/work", &pick()) else {
        return false;
    };
    let Some(host) = d.spawner.spawned().pop() else {
        return false;
    };
    d.runner.close(&id);
    until(|| !d.runner.is_open(&id))
        && host.input_closed()
        && until(|| d.seen.0.lock().unwrap().contains(&Change::Closed))
}

fn interrupt(_: &Path) -> bool {
    let d = drive();
    let Some((id, host)) = working(&d) else {
        return false;
    };
    d.runner.cancel(&id);
    let sent = until(|| {
        host.written()
            .iter()
            .any(|m| m["method"] == "session/cancel")
    });
    d.runner.close_all();
    sent
}

fn send(_: &Path) -> bool {
    let d = drive();
    let Ok(id) = d.runner.start("/work", &pick()) else {
        return false;
    };
    let Some(host) = d.spawner.spawned().pop() else {
        return false;
    };
    let route = d
        .runner
        .prompt(&id, "/work", "hello", "o1", Delivery::Queue);
    let sent = until(|| !host.requests("session/prompt").is_empty());
    let prompt = host.requests("session/prompt").pop();
    d.runner.close_all();
    route == Ok(Route::Prompt)
        && sent
        && prompt.is_some_and(|p| {
            p["params"]["prompt"][0]["text"] == "hello" && p["params"]["_meta"]["outbox"] == "o1"
        })
}

fn hold(_: &Path) -> bool {
    let d = drive();
    let Some((id, host)) = working(&d) else {
        return false;
    };
    let queued = d
        .runner
        .prompt(&id, "/work", "later", "o2", Delivery::Queue);
    let steered = d.runner.prompt(&id, "/work", "now", "o3", Delivery::Steer);
    let held = until(|| {
        !host.requests("_notchling/queue").is_empty()
            && !host.requests("_notchling/steer").is_empty()
    });
    let turns = host.requests("session/prompt").len();
    d.runner.close_all();
    queued == Ok(Route::Queue) && steered == Ok(Route::Steer) && held && turns == 1
}

fn take_back(_: &Path) -> bool {
    let d = drive();
    let Some((id, host)) = working(&d) else {
        return false;
    };
    if d.runner
        .prompt(&id, "/work", "later", "o2", Delivery::Queue)
        != Ok(Route::Queue)
    {
        return false;
    }
    let taken = d.runner.take_back(&id, "o2");
    let asked = host.requests("_notchling/take_back").pop();
    d.runner.close_all();
    taken == Ok(true) && asked.is_some_and(|a| a["params"]["outbox"] == "o2")
}

fn finished(_: &Path) -> bool {
    let d = drive();
    let Some((id, host)) = working(&d) else {
        return false;
    };
    let Some(prompt) = host.requests("session/prompt").pop() else {
        return false;
    };
    host.push(&serde_json::json!({"jsonrpc": "2.0", "id": prompt["id"],
        "result": {"stopReason": "end_turn"}}));
    let ended = until(|| {
        d.seen.0.lock().unwrap().iter().any(
            |c| matches!(c, Change::TurnEnded { stop: Some(s), error: None } if s == "end_turn"),
        )
    });
    d.runner.close_all();
    ended && !d.runner.is_working(&id)
}

fn reply_to(host: &FakeHandle, rpc: i64) -> Option<serde_json::Value> {
    host.written()
        .into_iter()
        .find(|m| m["id"] == rpc && m.get("method").is_none())
}

fn permission(_: &Path) -> bool {
    let d = drive();
    let Some((id, host)) = working(&d) else {
        return false;
    };
    host.push(
        &serde_json::json!({"jsonrpc": "2.0", "id": 7, "method": "session/request_permission",
        "params": {"toolCall": {"toolCallId": "t1", "title": "Edit a.rs", "kind": "edit"},
            "options": [
                {"optionId": "yes", "name": "Allow", "kind": "allow_once"},
                {"optionId": "no", "name": "Reject", "kind": "reject_once"}]}}),
    );
    let asked = until(|| {
        d.seen
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|c| matches!(c, Change::Permission(_)))
    });
    let waiting = d.runner.permission(&id).map(|p| p.rpc_text());
    let answered =
        waiting.is_some_and(|rpc| d.runner.answer_permission(&id, &rpc, Some("yes")).is_ok());
    let delivered = until(|| reply_to(&host, 7).is_some());
    let result = reply_to(&host, 7).map(|m| m["result"]["outcome"].clone());
    d.runner.close_all();
    asked
        && answered
        && delivered
        && result == Some(serde_json::json!({"outcome": "selected", "optionId": "yes"}))
}

fn question(_: &Path) -> bool {
    let d = drive();
    let Some((id, host)) = working(&d) else {
        return false;
    };
    host.push(
        &serde_json::json!({"jsonrpc": "2.0", "id": 8, "method": "_notchling/ask",
        "params": {"question": "Which file?", "options": ["a.rs", "b.rs"]}}),
    );
    let asked = until(|| {
        d.seen.0.lock().unwrap().iter().any(|c| {
            matches!(c, Change::Ask { question, options, .. }
                if question == "Which file?" && options == &["a.rs", "b.rs"])
        })
    });
    let seen = d.seen.0.lock().unwrap_or_else(|e| e.into_inner());
    let waiting = seen.iter().find_map(|c| match c {
        Change::Ask { rpc_id, .. } => Some(rpc_id.clone()),
        _ => None,
    });
    drop(seen);
    let answered = waiting.is_some_and(|rpc| d.runner.answer_ask(&id, &rpc, Some("a.rs")).is_ok());
    let delivered = until(|| reply_to(&host, 8).is_some());
    let result = reply_to(&host, 8).map(|m| m["result"].clone());
    d.runner.close_all();
    asked && answered && delivered && result == Some(serde_json::json!({"answer": "a.rs"}))
}

fn needs_you(_: &Path) -> bool {
    let d = drive();
    let Some((id, host)) = working(&d) else {
        return false;
    };
    host.push(
        &serde_json::json!({"jsonrpc": "2.0", "id": 9, "method": "session/request_permission",
        "params": {"toolCall": {"toolCallId": "t2", "title": "Run ls", "kind": "execute"},
            "options": [{"optionId": "no", "name": "Reject", "kind": "reject_once"}]}}),
    );
    let waiting = until(|| {
        d.seen
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|c| matches!(c, Change::Permission(_)))
    }) && d.runner.is_working(&id);
    let rpc = d.runner.permission(&id).map(|p| p.rpc_text());
    let rpc = rpc.unwrap_or_default();
    let _ = d.runner.answer_permission(&id, &rpc, None);
    let gone = until(|| {
        d.seen
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|c| matches!(c, Change::PermissionGone { rpc_id, .. } if *rpc_id == rpc))
    });
    d.runner.close_all();
    waiting && gone
}

struct Copy(PathBuf);

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copied(root: &Path) -> Option<(Copy, PathBuf, PathBuf)> {
    static N: AtomicUsize = AtomicUsize::new(0);
    let base = std::env::temp_dir().join(format!(
        "notchling-drive-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let guard = Copy(base.clone());
    let from = list::find(root, PARENT)?;
    let rel = from.strip_prefix(root).ok()?;
    let to = base.join("agent").join(rel);
    std::fs::create_dir_all(to.parent()?).ok()?;
    std::fs::copy(&from, &to).ok()?;
    Some((guard, base.join("agent"), base.join("trash")))
}

fn removal(root: &Path) -> bool {
    let id = format!("notchling:{PARENT}");
    let Some((_keep, home, trash)) = copied(root) else {
        return false;
    };
    let alive = |_: u32| true;
    let dead = |_: u32| false;
    let lock = home.join("run").join(format!("{PARENT}.lock"));
    let _ = std::fs::create_dir_all(lock.parent().unwrap_or(&home));
    let held = std::fs::write(
        &lock,
        crate::tools::notchling_agent::lease::render(
            crate::tools::notchling_agent::lease::Holder {
                pid: std::process::id(),
                start: crate::tools::notchling_agent::lease::start_of(std::process::id())
                    .unwrap_or(0),
            },
        ),
    )
    .is_ok();
    let refused =
        remove::remove(&home, &trash, &id, LATER_MS, &alive) == Err(remove::Refusal::Running);
    let kept = list::find(&home, PARENT).is_some();
    let _ = std::fs::remove_file(&lock);
    held && refused
        && kept
        && remove::remove(&home, &trash, &id, LATER_MS, &dead).is_ok()
        && list::find(&home, PARENT).is_none()
        && trash.join(format!("{PARENT}.jsonl")).is_file()
}

pub fn check(tool: Tool, c: Capability, root: &Path) -> Checked {
    if tool != Tool::Notchling {
        return Checked::NotWritten;
    }
    let passed = match c {
        Capability::SessionNew => new(root),
        Capability::SessionStop => stop(root),
        Capability::SessionRemove => removal(root),
        Capability::TurnInterrupt => interrupt(root),
        Capability::SignalTurnFinished => finished(root),
        Capability::TurnSend => send(root),
        Capability::TurnHold => hold(root),
        Capability::TurnTakeBack => take_back(root),
        Capability::PromptPermission => permission(root),
        Capability::PromptQuestion => question(root),
        Capability::SignalNeedsYou => needs_you(root),
        _ => return Checked::NotWritten,
    };
    assert!(passed, "notchling {} failed its conformance check", c.id());
    Checked::Passed
}

#[cfg(test)]
#[path = "conformance_notchling_drive_tests.rs"]
mod tests;
