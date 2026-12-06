use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::conformance::Checked;
use super::{Capability, Tool};
use crate::tools::acp::fake::{FakeHandle, FakeSpawner, Responder};
use crate::tools::notchling_agent::{Change, Pick, Runner, Sink, Timing};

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

fn choice(id: &str, current: &str, values: &[&str]) -> serde_json::Value {
    serde_json::json!({"id": id, "name": id, "type": "select", "currentValue": current,
        "options": values.iter().map(|v| serde_json::json!({"value": v, "name": v}))
            .collect::<Vec<_>>()})
}

fn options() -> serde_json::Value {
    serde_json::json!([
        choice("model", "m1", &["m1", "m2"]),
        choice("mode", "ask", &["plan", "ask", "edits"]),
        choice("effort", "default", &["default", "low", "high"]),
    ])
}

fn responder() -> Responder {
    let next = Arc::new(AtomicUsize::new(0));
    Arc::new(move |message: &serde_json::Value, host: &FakeHandle| {
        let (Some(method), Some(id)) = (message["method"].as_str(), message.get("id")) else {
            return;
        };
        let result = match method {
            "initialize" => serde_json::json!({}),
            "session/new" => serde_json::json!({
                "sessionId": format!("s{}", next.fetch_add(1, Ordering::SeqCst)),
                "configOptions": options(),
            }),
            "session/set_config_option" => serde_json::json!({}),
            _ => return,
        };
        host.push(&serde_json::json!({"jsonrpc": "2.0", "id": id, "result": result}));
    })
}

fn current(runner: &Runner, id: &str, option: &str) -> Option<String> {
    runner
        .config(id)
        .into_iter()
        .find(|o| o.id == option)
        .map(|o| o.current)
}

fn tuned(_: &Path) -> bool {
    let spawner = Arc::new(FakeSpawner::with_responder(responder()));
    let runner = Runner::new(
        spawner.clone(),
        Some("/fake/notchling".to_string()),
        Arc::new(Seen::default()),
        Arc::new(|| 1_000.0),
        Timing {
            kill_after: 0.05,
            ..Timing::default()
        },
    );
    let pick = Pick {
        endpoint: "local".into(),
        model: Some("m1".into()),
        mode: Some("ask".into()),
        ..Pick::default()
    };
    let Ok(id) = runner.start("/work", &pick) else {
        return false;
    };
    let Some(host) = spawner.spawned().pop() else {
        return false;
    };
    let model = runner.set_option(&id, "model", "m2").is_ok();
    let effort = runner.set_option(&id, "effort", "high").is_ok();
    let sent = host.requests("session/set_config_option");
    let refused = runner.set_option(&id, "model", "zz").is_err()
        && runner.set_option(&id, "mode", "full").is_err()
        && runner.set_option(&id, "colour", "red").is_err();
    let unsent = host.requests("session/set_config_option").len() == sent.len();
    let same = current(&runner, &id, "model").as_deref() == Some("m2")
        && current(&runner, &id, "effort").as_deref() == Some("high");
    runner.close_all();
    model
        && effort
        && sent.len() == 2
        && sent[0]["params"]["sessionId"] == id.as_str()
        && sent[0]["params"]["configId"] == "model"
        && sent[0]["params"]["value"] == "m2"
        && sent[1]["params"]["configId"] == "effort"
        && refused
        && unsent
        && same
}

pub fn check(tool: Tool, c: Capability, root: &Path) -> Checked {
    if tool != Tool::Notchling || c != Capability::TurnOptions {
        return Checked::NotWritten;
    }
    assert!(
        tuned(root),
        "notchling {} failed its conformance check",
        c.id()
    );
    Checked::Passed
}

#[cfg(test)]
#[path = "conformance_notchling_options_tests.rs"]
mod tests;
