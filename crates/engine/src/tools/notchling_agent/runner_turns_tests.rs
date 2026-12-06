use super::tests::{end_turn, responder, rig_with, say, started, until, Rig};
use super::*;
use crate::tools::acp::fake::{FakeHandle, FakeSpawner};
use crate::tools::notchling_agent::Change;
use serde_json::json;
use std::sync::mpsc::Receiver;

const WAIT: Duration = Duration::from_secs(10);

fn quiet(method: &'static str, outbox: &'static str) -> FakeSpawner {
    let good = responder();
    FakeSpawner::with_responder(Arc::new(move |m, host: &FakeHandle| {
        let named = m["params"]["outbox"] == outbox || m["params"]["_meta"]["outbox"] == outbox;
        if m["method"] != method || !named {
            good(m, host);
        }
    }))
}

fn note(host: &FakeHandle, method: &str, id: &str) {
    host.push(&json!({"jsonrpc": "2.0", "method": method,
        "params": {"sessionId": id, "stopReason": "end_turn", "error": null}}));
}

fn later(
    rig: &Rig,
    id: &str,
    outbox: &'static str,
    delivery: Delivery,
) -> Receiver<Result<Route, RunError>> {
    let (tx, rx) = channel();
    let (runner, id) = (rig.runner.clone(), id.to_string());
    std::thread::spawn(move || {
        let _ = tx.send(runner.prompt(&id, "/work", "more", outbox, delivery));
    });
    rx
}

fn asked(host: &FakeHandle, method: &str, count: usize) -> serde_json::Value {
    until("the request", || host.requests(method).len() == count);
    host.requests(method).pop().unwrap()
}

fn ended(rig: &Rig) -> usize {
    rig.events.count(|c| matches!(c, Change::TurnEnded { .. }))
}

#[test]
fn a_prompt_refused_while_a_queued_turn_runs_does_not_end_that_turn() {
    let rig = rig_with(quiet("session/prompt", "o3"));
    let (id, host) = started(&rig);
    say(&rig, &id, "first", "o1", Delivery::Queue);
    end_turn(&host);
    until("idle", || !rig.runner.is_working(&id));
    let sent = later(&rig, &id, "o3", Delivery::Queue);
    let prompt = asked(&host, "session/prompt", 2);
    note(&host, "_notchling/turn_start", &id);
    host.push(&json!({"jsonrpc": "2.0", "id": prompt["id"],
        "error": {"code": -32602, "message": "A turn is running."}}));
    assert_eq!(
        sent.recv_timeout(WAIT).unwrap(),
        Err(RunError::Refused("A turn is running.".into()))
    );
    assert!(rig.runner.is_working(&id), "the queued turn still runs");
    assert_eq!(rig.runner.close_unless_working(&id), Some(false));
    note(&host, "_notchling/turn_end", &id);
    until("idle at the end", || !rig.runner.is_working(&id));
    until("both ends", || ended(&rig) == 2);
    let failed = rig
        .events
        .count(|c| matches!(c, Change::TurnEnded { error: Some(_), .. }));
    assert_eq!(failed, 0);
}

#[test]
fn a_duplicate_prompt_answer_does_not_end_a_running_turn() {
    let rig = rig_with(quiet("session/prompt", "o3"));
    let (id, host) = started(&rig);
    say(&rig, &id, "first", "o1", Delivery::Queue);
    end_turn(&host);
    until("idle", || !rig.runner.is_working(&id));
    let sent = later(&rig, &id, "o3", Delivery::Queue);
    let prompt = asked(&host, "session/prompt", 2);
    note(&host, "_notchling/turn_start", &id);
    host.push(&json!({"jsonrpc": "2.0", "id": prompt["id"],
        "result": {"stopReason": "end_turn", "_meta": {"duplicate": true}}}));
    assert_eq!(sent.recv_timeout(WAIT).unwrap(), Ok(Route::Prompt));
    assert!(rig.runner.is_working(&id), "the queued turn still runs");
    note(&host, "_notchling/turn_end", &id);
    until("idle at the end", || !rig.runner.is_working(&id));
    until("both ends", || ended(&rig) >= 2);
    assert_eq!(ended(&rig), 2);
}

#[test]
fn a_duplicate_prompt_answer_with_no_turn_goes_back_to_idle() {
    let rig = rig_with(quiet("session/prompt", "o1"));
    let (id, host) = started(&rig);
    let sent = later(&rig, &id, "o1", Delivery::Queue);
    let prompt = asked(&host, "session/prompt", 1);
    host.push(&json!({"jsonrpc": "2.0", "id": prompt["id"],
        "result": {"stopReason": "end_turn", "_meta": {"duplicate": true}}}));
    assert_eq!(sent.recv_timeout(WAIT).unwrap(), Ok(Route::Prompt));
    until("idle", || !rig.runner.is_working(&id));
}

#[test]
fn a_queued_turn_announced_before_the_answer_leaves_no_idle_gap() {
    let rig = rig_with(FakeSpawner::with_responder(responder()));
    let (id, host) = started(&rig);
    say(&rig, &id, "first", "o1", Delivery::Queue);
    assert_eq!(say(&rig, &id, "later", "o2", Delivery::Queue), Route::Queue);
    note(&host, "_notchling/turn_start", &id);
    end_turn(&host);
    until("the first end", || ended(&rig) == 1);
    assert!(rig.runner.is_working(&id), "the queued turn is running");
    assert_eq!(rig.runner.close_unless_working(&id), Some(false));
    rig.events
        .wait("working again", |c| matches!(c, Change::Working));
    note(&host, "_notchling/turn_end", &id);
    until("idle at the end", || !rig.runner.is_working(&id));
    assert_eq!(ended(&rig), 2);
    let working = rig.events.count(|c| matches!(c, Change::Working));
    assert_eq!(working, 2);
}

#[test]
fn two_queued_turns_back_to_back_stay_working_between_them() {
    let rig = rig_with(FakeSpawner::with_responder(responder()));
    let (id, host) = started(&rig);
    say(&rig, &id, "first", "o1", Delivery::Queue);
    note(&host, "_notchling/turn_start", &id);
    end_turn(&host);
    note(&host, "_notchling/turn_start", &id);
    note(&host, "_notchling/turn_end", &id);
    until("two ends", || ended(&rig) == 2);
    assert!(rig.runner.is_working(&id), "the second queued turn runs");
    note(&host, "_notchling/turn_end", &id);
    until("idle at the end", || !rig.runner.is_working(&id));
    assert_eq!(ended(&rig), 3);
}

#[test]
fn a_message_on_its_way_to_the_queue_keeps_the_host_busy() {
    let rig = rig_with(quiet("_notchling/queue", "o2"));
    let (id, host) = started(&rig);
    say(&rig, &id, "first", "o1", Delivery::Queue);
    let sent = later(&rig, &id, "o2", Delivery::Queue);
    let queue = asked(&host, "_notchling/queue", 1);
    end_turn(&host);
    until("the first end", || ended(&rig) == 1);
    assert!(rig.runner.is_working(&id), "a message is on its way");
    assert_eq!(rig.runner.close_unless_working(&id), Some(false));
    note(&host, "_notchling/turn_start", &id);
    host.push(&json!({"jsonrpc": "2.0", "id": queue["id"], "result": {}}));
    assert_eq!(sent.recv_timeout(WAIT).unwrap(), Ok(Route::Queue));
    assert!(rig.runner.is_working(&id));
    note(&host, "_notchling/turn_end", &id);
    until("idle at the end", || !rig.runner.is_working(&id));
}

#[test]
fn a_steer_answer_with_no_turn_behind_it_goes_back_to_idle() {
    let rig = rig_with(quiet("_notchling/steer", "o2"));
    let (id, host) = started(&rig);
    say(&rig, &id, "first", "o1", Delivery::Queue);
    let sent = later(&rig, &id, "o2", Delivery::Steer);
    let steer = asked(&host, "_notchling/steer", 1);
    end_turn(&host);
    until("the first end", || ended(&rig) == 1);
    assert!(rig.runner.is_working(&id), "a message is on its way");
    host.push(&json!({"jsonrpc": "2.0", "id": steer["id"], "result": {}}));
    assert_eq!(sent.recv_timeout(WAIT).unwrap(), Ok(Route::Steer));
    until("idle", || !rig.runner.is_working(&id));
    assert_eq!(ended(&rig), 1);
}

const SHORT: Duration = Duration::from_millis(500);
const LATE: &str = "Notchling Agent didn't answer in time.";

fn silent(method: &'static str) -> FakeSpawner {
    let good = responder();
    FakeSpawner::with_responder(Arc::new(move |m, host: &FakeHandle| {
        if m["method"] != method {
            good(m, host);
        }
    }))
}

fn hurried(rig: Rig, accept: Duration, load: Duration) -> Rig {
    Rig {
        runner: rig.runner.waits(accept, load),
        events: rig.events,
        spawner: rig.spawner,
        clock: rig.clock,
    }
}

#[test]
fn a_prompt_the_host_never_takes_is_an_error_and_the_retry_is_heard() {
    let rig = hurried(rig_with(silent("session/prompt")), SHORT, WAIT);
    let (id, host) = started(&rig);
    let first = rig
        .runner
        .prompt(&id, "/work", "hello", "o1", Delivery::Queue);
    assert_eq!(first, Err(RunError::Refused(LATE.into())));
    assert!(rig.runner.is_working(&id), "the host may still take it");
    let again = rig
        .runner
        .prompt(&id, "/work", "hello", "o1", Delivery::Queue);
    assert_eq!(again, Ok(Route::Queue), "the retry goes behind the prompt");
    let prompt = host.requests("session/prompt").pop().unwrap();
    host.push(&json!({"jsonrpc": "2.0", "id": prompt["id"],
        "error": {"code": -32603, "message": "boom"}}));
    until("idle", || !rig.runner.is_working(&id));
    let sent = later(&rig, &id, "o1", Delivery::Queue);
    let retry = asked(&host, "session/prompt", 2);
    host.push(&json!({"jsonrpc": "2.0", "method": "_notchling/accepted",
        "params": {"sessionId": id, "outbox": "o1"}}));
    assert_eq!(sent.recv_timeout(WAIT).unwrap(), Ok(Route::Prompt));
    host.push(&json!({"jsonrpc": "2.0", "id": retry["id"], "result": {"stopReason": "end_turn"}}));
    until("idle at the end", || !rig.runner.is_working(&id));
}

#[test]
fn a_queue_the_host_never_answers_is_an_error_and_stops_counting() {
    let rig = hurried(rig_with(silent("_notchling/queue")), SHORT, WAIT);
    let (id, host) = started(&rig);
    say(&rig, &id, "first", "o1", Delivery::Queue);
    let sent = later(&rig, &id, "o2", Delivery::Queue);
    asked(&host, "_notchling/queue", 1);
    end_turn(&host);
    until("the first end", || ended(&rig) == 1);
    assert!(rig.runner.is_working(&id), "a message is on its way");
    let late = sent.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(late, Err(RunError::Refused(LATE.into())));
    until("idle", || !rig.runner.is_working(&id));
}

#[test]
fn a_prompt_gives_up_on_a_slow_load_and_the_host_keeps_loading() {
    let rig = hurried(rig_with(silent("session/load")), SHORT, SHORT);
    let (tx, rx) = channel();
    let runner = rig.runner.clone();
    std::thread::spawn(move || {
        let _ = tx.send(runner.prompt("old", "/work", "x", "o1", Delivery::Queue));
    });
    let sent = rx
        .recv_timeout(WAIT)
        .expect("the prompt waited out the load");
    assert_eq!(sent, Err(RunError::Refused(LATE.into())));
    assert_eq!(rig.runner.hosts(), ["old"]);
    let host = rig.spawner.spawned().pop().unwrap();
    let load = asked(&host, "session/load", 1);
    host.push(&json!({"jsonrpc": "2.0", "id": load["id"], "result": {}}));
    assert_eq!(say(&rig, "old", "x", "o1", Delivery::Queue), Route::Prompt);
}

#[test]
fn a_prompt_waiting_on_a_load_hears_at_once_that_the_host_closes() {
    let rig = hurried(rig_with(silent("session/load")), SHORT, WAIT);
    let (tx, rx) = channel();
    let runner = rig.runner.clone();
    std::thread::spawn(move || {
        let _ = tx.send(runner.prompt("old", "/work", "x", "o1", Delivery::Queue));
    });
    until("the host", || !rig.spawner.spawned().is_empty());
    let host = rig.spawner.spawned().pop().unwrap();
    asked(&host, "session/load", 1);
    rig.runner.close("old");
    let sent = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(sent, Err(RunError::Closing));
}
