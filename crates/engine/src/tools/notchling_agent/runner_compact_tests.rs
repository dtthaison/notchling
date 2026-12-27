use super::race_tests::{ignoring, long_close};
use super::tests::{methods, responder, rig, rig_timed, rig_with, say, started, until, Rig};
use super::*;
use crate::tools::acp::fake::{FakeHandle, FakeSpawner, Responder};
use crate::tools::notchling_agent::Change;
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
    assert!(!rig.runner.can_compact(&id));
    assert!(!rig.runner.can_compact("not-open"));
}

#[test]
fn compact_is_asked_of_the_agent_that_announces_it() {
    let done = json!({"result": {"compacted": true}});
    let rig = rig_with(FakeSpawner::with_responder(announcing(Some(done))));
    let (id, host) = started(&rig);
    assert!(rig.runner.can_compact(&id));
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

fn said(rig: &Rig) -> Vec<Change> {
    let heard = rig.events.all().into_iter();
    heard
        .filter(|c| !matches!(c, Change::Started | Change::Chunk | Change::Config))
        .collect()
}

fn over(stop: &str, compacted: bool, error: Option<&str>, reason: Option<&str>) -> Change {
    Change::Compacted {
        stop: Some(stop.to_string()),
        compacted: Some(compacted),
        error: error.map(String::from),
        reason: reason.map(String::from),
    }
}

fn announce(host: &FakeHandle, note: &str, id: &str) {
    host.push(
        &json!({"jsonrpc": "2.0", "method": format!("_notchling/turn_{note}"),
        "params": {"sessionId": id, "kind": "compact", "stopReason": "end_turn",
            "compacted": true, "error": null}}),
    );
}

fn silent_rig() -> Rig {
    rig_with(FakeSpawner::with_responder(announcing(None)))
}

fn answered_compaction(answer: Value) -> Vec<Change> {
    let rig = waiting_rig();
    let (id, host) = started(&rig);
    rig.runner.compact(&id, "").unwrap();
    assert!(rig.runner.compacting(&id));
    let asked = host.requests("session/compact")[0]["id"].clone();
    answered(&host, &asked, answer);
    until("the end of it", || said(&rig).len() == 2);
    assert!(!rig.runner.compacting(&id));
    said(&rig)
}

#[test]
fn an_asked_compaction_is_told_like_an_announced_one() {
    let done = json!({"result": {"compacted": true}});
    assert_eq!(
        answered_compaction(done),
        [Change::Compacting, over("end_turn", true, None, None)]
    );
    let nothing = json!({"result": {"compacted": false, "reason": "Too short."}});
    assert_eq!(
        answered_compaction(nothing),
        [
            Change::Compacting,
            over("end_turn", false, None, Some("Too short."))
        ]
    );
}

#[test]
fn a_message_queued_behind_an_asked_compaction_leaves_it_compacting() {
    let rig = waiting_rig();
    let (id, _host) = started(&rig);
    rig.runner.compact(&id, "").unwrap();
    assert_eq!(say(&rig, &id, "next", "o1", Delivery::Queue), Route::Queue);
    assert!(rig.runner.compacting(&id));
    assert!(!rig.runner.turn_runs(&id));
}

#[test]
fn stop_ends_an_asked_compaction_and_it_is_not_an_error() {
    let rig = silent_rig();
    let (id, host) = started(&rig);
    let compaction = rig.runner.ask_compact(&id, "").unwrap();
    rig.runner.cancel(&id);
    until("the stop to reach the agent", || {
        methods(&host).iter().any(|m| m == "session/cancel")
    });
    let asked = host.requests("session/compact")[0]["id"].clone();
    let cancelled = json!({"error": {"code": -32603, "message": "cancelled"}});
    answered(&host, &asked, cancelled);
    compaction.wait().unwrap();
    until("the end of it", || said(&rig).len() == 2);
    assert_eq!(said(&rig)[1], over("cancelled", false, None, None));
    assert!(!rig.runner.is_working(&id));
}

#[test]
fn stop_ends_an_announced_compaction() {
    let rig = silent_rig();
    let (id, host) = started(&rig);
    announce(&host, "start", &id);
    until("compacting", || rig.runner.compacting(&id));
    rig.runner.cancel(&id);
    until("the stop to reach the agent", || {
        methods(&host).iter().any(|m| m == "session/cancel")
    });
}

#[test]
fn a_refused_request_does_not_end_a_compaction_the_agent_announced() {
    let rig = silent_rig();
    let (id, host) = started(&rig);
    let compaction = rig.runner.ask_compact(&id, "").unwrap();
    let asked = host.requests("session/compact")[0]["id"].clone();
    announce(&host, "start", &id);
    let busy = json!({"error": {"code": -32602, "message": "It is already compacting."}});
    answered(&host, &asked, busy);
    compaction.wait().unwrap_err();
    assert!(rig.runner.compacting(&id));
    announce(&host, "end", &id);
    until("the end of it", || !rig.runner.is_working(&id));
    until("told", || said(&rig).len() == 2);
    assert_eq!(said(&rig)[0], Change::Compacting);
    assert!(matches!(said(&rig)[1], Change::Compacted { .. }));
}

#[test]
fn a_compaction_waiting_on_a_load_that_fails_says_why() {
    let rig = rig_timed(ignoring("session/load"), long_close());
    rig.runner.open("old", "/w").unwrap();
    let host = rig.spawner.spawned().remove(0);
    until("session/load", || !host.requests("session/load").is_empty());
    let id = host.requests("session/load")[0]["id"].clone();
    let late = host.clone();
    let pusher = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        let refusal = json!({"error": {"code": -32603, "message": "the history is broken"}});
        answered(&late, &id, refusal);
    });
    let offered = rig.runner.compact_offered("old");
    pusher.join().unwrap();
    assert!(
        format!("{offered:?}").contains("the history is broken"),
        "{offered:?}"
    );
}

#[test]
fn closing_a_session_ends_its_compaction_without_an_error() {
    let rig = silent_rig();
    let (id, host) = started(&rig);
    rig.runner.ask_compact(&id, "").unwrap();
    rig.runner.close(&id);
    host.die(None);
    until("the end of it", || {
        said(&rig).contains(&Change::Closed) && said(&rig).len() >= 3
    });
    assert_eq!(said(&rig)[1], over("cancelled", false, None, None));
}
