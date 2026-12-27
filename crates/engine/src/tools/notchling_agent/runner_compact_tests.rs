use super::tests::{methods, responder, rig, rig_with, say, started, until, Rig};
use super::*;
use crate::tools::acp::fake::{FakeHandle, FakeSpawner, Responder};
use serde_json::json;
use std::sync::atomic::Ordering;

fn announcing(reply: Option<Value>) -> Responder {
    let plain = responder();
    Arc::new(move |message: &Value, host: &FakeHandle| {
        let (Some(method), Some(id)) = (message["method"].as_str(), message.get("id")) else {
            return;
        };
        let answer = match method {
            "initialize" => {
                json!({"result": {"agentCapabilities": {"_meta": {"notchling": {"compact": true}}}}})
            }
            "session/compact" => match &reply {
                Some(reply) => reply.clone(),
                None => return,
            },
            _ => return plain(message, host),
        };
        answered(host, id, answer);
    })
}

fn answered(host: &FakeHandle, id: &Value, mut answer: Value) {
    answer["jsonrpc"] = json!("2.0");
    answer["id"] = id.clone();
    host.push(&answer);
}

#[test]
fn an_agent_that_announces_nothing_has_no_compact() {
    let rig = rig();
    let (id, _host) = started(&rig);
    assert!(!rig.runner.compacts(&id));
    assert!(!rig.runner.compacts("not-open"));
}

#[test]
fn compact_is_asked_of_the_agent_that_announces_it() {
    let done = json!({"result": {"compacted": true}});
    let rig = rig_with(FakeSpawner::with_responder(announcing(Some(done))));
    let (id, host) = started(&rig);
    assert!(rig.runner.compacts(&id));
    rig.runner.compact(&id, "keep the tests").unwrap();
    assert_eq!(methods(&host).last().unwrap(), "session/compact");
    assert_eq!(
        host.requests("session/compact")[0]["params"],
        json!({"sessionId": id, "focus": "keep the tests"})
    );
    assert!(!rig.runner.is_working(&id));
}

#[test]
fn a_compact_the_agent_refuses_says_why() {
    let refusal =
        json!({"error": {"code": -32603, "message": "Couldn't compact the conversation"}});
    let rig = rig_with(FakeSpawner::with_responder(announcing(Some(refusal))));
    let (id, host) = started(&rig);
    let refused = rig.runner.compact(&id, "").unwrap_err();
    assert!(
        refused.to_string().contains("Couldn't compact"),
        "{refused}"
    );
    assert_eq!(
        host.requests("session/compact")[0]["params"],
        json!({"sessionId": id})
    );
    assert!(!rig.runner.is_working(&id));
}

#[test]
fn a_compact_that_compacted_nothing_says_why() {
    let nothing = json!({"result": {"compacted": false,
        "reason": "There's no earlier conversation to compact."}});
    let rig = rig_with(FakeSpawner::with_responder(announcing(Some(nothing))));
    let (id, _host) = started(&rig);
    let refused = rig.runner.compact(&id, "").unwrap_err();
    assert!(
        refused.to_string().contains("no earlier conversation"),
        "{refused}"
    );
}

#[test]
fn a_running_compaction_is_busy_but_is_not_a_turn() {
    let mut rig = rig_with(FakeSpawner::with_responder(announcing(None)));
    let wait = Duration::from_millis(200);
    rig.runner = rig.runner.waits(wait, Duration::from_secs(5));
    let (id, host) = started(&rig);

    rig.runner.compact(&id, "").unwrap();

    assert!(rig.runner.is_working(&id));
    assert!(!rig.runner.turn_runs(&id));
    assert_eq!(say(&rig, &id, "next", "o1", Delivery::Queue), Route::Queue);
    assert!(methods(&host).contains(&"_notchling/queue".to_string()));

    let asked = host.requests("session/compact")[0]["id"].clone();
    answered(&host, &asked, json!({"result": {"compacted": true}}));
    until("the compaction to end", || !rig.runner.is_working(&id));
}

fn waiting_rig() -> Rig {
    let mut rig = rig_with(FakeSpawner::with_responder(announcing(None)));
    let wait = Duration::from_millis(100);
    rig.runner = rig.runner.waits(wait, Duration::from_secs(5));
    rig
}

fn told(rig: &Rig, words: &str) -> usize {
    let heard = rig.events.all();
    heard
        .iter()
        .filter(|change| format!("{change:?}").contains(words))
        .count()
}

#[test]
fn a_late_refusal_is_published() {
    let rig = waiting_rig();
    let (id, host) = started(&rig);
    rig.runner.compact(&id, "").unwrap();
    let asked = host.requests("session/compact")[0]["id"].clone();
    let refusal = json!({"error": {"code": -32603, "message": "no summary came"}});
    answered(&host, &asked, refusal);
    until("the refusal to be told", || {
        told(&rig, "no summary came") == 1
    });
}

#[test]
fn a_compaction_never_answered_has_a_limit() {
    let rig = waiting_rig();
    let (id, _host) = started(&rig);
    rig.runner.compact(&id, "").unwrap();
    rig.clock.fetch_add(3_600, Ordering::SeqCst);
    rig.runner.reap();
    until("the compaction to be given up", || {
        !rig.runner.is_working(&id)
    });
    until("the limit to be told", || told(&rig, "answer in time") == 1);
}
