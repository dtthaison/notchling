use super::tests::{rig, started};
use crate::checks::turn_gate::{GateTool, TurnEnd, TurnGate, TurnVerdict};
use crate::tools::acp::fake::FakeHandle;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Gate(Mutex<Vec<TurnEnd>>);

impl TurnGate for Gate {
    fn ended(&self, end: &TurnEnd) -> TurnVerdict {
        self.0.lock().unwrap().push(end.clone());
        TurnVerdict::Fail {
            feedback: "Checks failed: test failed".to_string(),
            attempt: 1,
            max: 3,
        }
    }
}

fn answered(host: &FakeHandle, rpc: &str) -> Value {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(reply) = host
            .written()
            .into_iter()
            .find(|m| m["id"] == rpc && m.get("method").is_none())
        {
            return reply;
        }
        assert!(
            Instant::now() < end,
            "no reply to {rpc}: {:?}",
            host.written()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn ask(host: &FakeHandle, rpc: &str) {
    host.push(
        &json!({"jsonrpc": "2.0", "id": rpc, "method": "_notchling/gate",
        "params": {"provider": "notchling", "session": "someone-else", "project": "/work",
            "changedFiles": [], "retry": true}}),
    );
}

#[test]
fn the_daemon_answers_a_gate_request_with_the_verdict_for_its_own_session() {
    let rig = rig();
    let gate = Arc::new(Gate::default());
    rig.runner.link_turn_gate(gate.clone());
    let (id, host) = started(&rig);
    ask(&host, "g1");
    let reply = answered(&host, "g1");
    assert_eq!(
        reply["result"],
        json!({"verdict": "fail", "feedback": "Checks failed: test failed", "attempt": 1, "max": 3})
    );
    let asked = gate.0.lock().unwrap().clone();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].provider, GateTool::Notchling);
    assert_eq!(asked[0].session, id);
    assert_eq!(asked[0].project, "/work");
    assert!(asked[0].retry);
}

fn offered(host: &FakeHandle) -> Value {
    let opened = host
        .written()
        .into_iter()
        .find(|m| m["method"] == "session/new")
        .expect("no session/new");
    opened["params"]["_meta"]["turnGate"].clone()
}

#[test]
fn the_daemon_offers_the_gate_on_a_new_session_only_when_one_is_linked() {
    let linked = rig();
    linked.runner.link_turn_gate(Arc::new(Gate::default()));
    let (_, host) = started(&linked);
    assert_eq!(offered(&host), json!(true));
    let bare = rig();
    let (_, host) = started(&bare);
    assert!(offered(&host).is_null());
}

#[test]
fn without_a_gate_the_daemon_answers_pass() {
    let rig = rig();
    let (_, host) = started(&rig);
    ask(&host, "g2");
    assert_eq!(answered(&host, "g2")["result"], json!({"verdict": "pass"}));
}

struct Panics;

impl TurnGate for Panics {
    fn ended(&self, _end: &TurnEnd) -> TurnVerdict {
        panic!("the checks panicked")
    }
}

#[test]
fn a_gate_that_panics_is_answered_with_a_pass_at_once() {
    let rig = rig();
    rig.runner.link_turn_gate(Arc::new(Panics));
    let (_id, host) = started(&rig);
    ask(&host, "g9");
    let reply = answered(&host, "g9");
    assert_eq!(reply["result"], json!({"verdict": "pass"}));
}
