use super::tests::{responder, rig_with, say, started, until};
use super::*;
use crate::tools::acp::fake::{FakeHandle, FakeSpawner};
use crate::tools::notchling_agent::Change;
use serde_json::json;

fn refusing(method: &'static str, why: &'static str) -> FakeSpawner {
    let good = responder();
    FakeSpawner::with_responder(Arc::new(move |m, host: &FakeHandle| {
        if m["method"] == method {
            host.push(&json!({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32602, "message": why}}));
        } else {
            good(m, host);
        }
    }))
}

fn note(host: &FakeHandle, method: &str, params: serde_json::Value) {
    host.push(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
}

#[test]
fn a_queue_the_host_refuses_is_an_error_not_a_route() {
    let rig = rig_with(refusing("_notchling/queue", "The session is closing."));
    let (id, _host) = started(&rig);
    say(&rig, &id, "first", "o1", Delivery::Queue);
    let sent = rig
        .runner
        .prompt(&id, "/work", "later", "o2", Delivery::Queue);
    assert_eq!(
        sent,
        Err(RunError::Refused("The session is closing.".into()))
    );
}

#[test]
fn a_steer_the_host_refuses_is_an_error_not_a_route() {
    let rig = rig_with(refusing("_notchling/steer", "That is not this session."));
    let (id, _host) = started(&rig);
    say(&rig, &id, "first", "o1", Delivery::Queue);
    let sent = rig
        .runner
        .prompt(&id, "/work", "now", "o2", Delivery::Steer);
    assert_eq!(
        sent,
        Err(RunError::Refused("That is not this session.".into()))
    );
}

#[test]
fn a_prompt_the_host_refuses_at_once_is_an_error() {
    let rig = rig_with(refusing("session/prompt", "The session is closing."));
    let (id, _host) = started(&rig);
    let sent = rig
        .runner
        .prompt(&id, "/work", "hello", "o1", Delivery::Queue);
    assert_eq!(
        sent,
        Err(RunError::Refused("The session is closing.".into()))
    );
    until("idle", || !rig.runner.is_working(&id));
}

#[test]
fn a_session_that_will_not_load_is_an_error_for_the_prompt() {
    let rig = rig_with(refusing(
        "session/load",
        "The session old is open somewhere else.",
    ));
    let sent = rig.runner.prompt("old", "/w", "x", "o1", Delivery::Queue);
    assert_eq!(
        sent,
        Err(RunError::Refused(
            "The session old is open somewhere else.".into()
        ))
    );
    assert!(rig.runner.hosts().is_empty());
}

#[test]
fn a_queued_turn_the_host_starts_by_itself_keeps_the_session_working() {
    let rig = rig_with(FakeSpawner::with_responder(responder()));
    let (id, host) = started(&rig);
    say(&rig, &id, "first", "o1", Delivery::Queue);
    assert_eq!(say(&rig, &id, "later", "o2", Delivery::Queue), Route::Queue);
    super::tests::end_turn(&host);
    until("idle", || !rig.runner.is_working(&id));
    note(&host, "_notchling/turn_start", json!({"sessionId": id}));
    until("working again", || rig.runner.is_working(&id));
    note(
        &host,
        "_notchling/turn_end",
        json!({"sessionId": id, "stopReason": "end_turn", "error": null}),
    );
    until("idle at the end", || !rig.runner.is_working(&id));
    let ended = || {
        rig.events.count(
            |c| matches!(c, Change::TurnEnded { stop: Some(s), error: None } if s == "end_turn"),
        )
    };
    until("both turns ended", || ended() >= 2);
    assert_eq!(ended(), 2);
}

#[test]
fn a_queued_turn_that_fails_reports_the_error() {
    let rig = rig_with(FakeSpawner::with_responder(responder()));
    let (id, host) = started(&rig);
    say(&rig, &id, "first", "o1", Delivery::Queue);
    super::tests::end_turn(&host);
    note(&host, "_notchling/turn_start", json!({"sessionId": id}));
    until("working", || rig.runner.is_working(&id));
    note(
        &host,
        "_notchling/turn_end",
        json!({"sessionId": id, "stopReason": "error", "error": "boom"}),
    );
    until("idle", || !rig.runner.is_working(&id));
    rig.events.wait(
        "the error",
        |c| matches!(c, Change::TurnEnded { error: Some(e), .. } if e == "boom"),
    );
}
