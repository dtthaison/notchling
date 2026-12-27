use super::tests::{end_turn, responder, rig_with, say, started, until, Rig};
use super::*;
use crate::tools::acp::fake::{FakeHandle, FakeSpawner};
use crate::tools::notchling_agent::Change;
use serde_json::json;
use std::sync::atomic::Ordering;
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

fn working(rig: &Rig) -> usize {
    rig.events.count(|c| matches!(c, Change::Working))
}

fn drained(rig: &Rig, host: &FakeHandle) -> Vec<&'static str> {
    host.die(None);
    rig.events.wait("closed", |c| *c == Change::Closed);
    let all = rig.events.all();
    all.iter()
        .filter_map(|c| match c {
            Change::Working => Some("working"),
            Change::Compacting => Some("compacting"),
            Change::TurnEnded { .. } => Some("ended"),
            _ => None,
        })
        .collect()
}

const NONE: [&str; 0] = [];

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
    assert_eq!(
        drained(&rig, &host),
        ["working", "ended", "working", "ended"]
    );
    let failed = rig
        .events
        .count(|c| matches!(c, Change::TurnEnded { error: Some(_), .. }));
    assert_eq!(failed, 0);
}

fn compaction(host: &FakeHandle, method: &str, id: &str) {
    compaction_said(host, method, id, None);
}

fn compaction_said(host: &FakeHandle, method: &str, id: &str, error: Option<&str>) {
    host.push(&json!({"jsonrpc": "2.0", "method": method, "params":
        {"sessionId": id, "kind": "compact", "stopReason": "end_turn", "error": error}}));
}

fn compacted(rig: &Rig) -> Vec<Option<String>> {
    let all = rig.events.all().into_iter();
    all.filter_map(|c| match c {
        Change::Compacted { error, .. } => Some(error),
        _ => None,
    })
    .collect()
}

#[test]
fn a_compaction_keeps_the_host_busy_and_ends_without_a_finished_turn() {
    let rig = rig_with(FakeSpawner::with_responder(responder()));
    let (id, host) = started(&rig);
    compaction(&host, "_notchling/turn_start", &id);
    until("working", || rig.runner.is_working(&id));
    compaction(&host, "_notchling/turn_end", &id);
    until("idle", || !rig.runner.is_working(&id));
    assert_eq!(drained(&rig, &host), ["compacting"]);
    assert_eq!(compacted(&rig), [None]);
}

#[test]
fn a_failed_compaction_carries_why() {
    let rig = rig_with(FakeSpawner::with_responder(responder()));
    let (id, host) = started(&rig);
    compaction(&host, "_notchling/turn_start", &id);
    compaction_said(&host, "_notchling/turn_end", &id, Some("no summary today"));
    until("the end", || !compacted(&rig).is_empty());
    assert_eq!(compacted(&rig), [Some("no summary today".to_string())]);
    assert_eq!(drained(&rig, &host), ["compacting"]);
}

#[test]
fn a_stopped_compaction_is_told_apart_from_one_that_compacted() {
    let rig = rig_with(FakeSpawner::with_responder(responder()));
    let (id, host) = started(&rig);
    let ends = [("cancelled", false), ("end_turn", true)];
    for (at, (stop, did)) in ends.into_iter().enumerate() {
        compaction(&host, "_notchling/turn_start", &id);
        host.push(
            &json!({"jsonrpc": "2.0", "method": "_notchling/turn_end", "params":
            {"sessionId": id, "kind": "compact", "stopReason": stop, "compacted": did, "error": null}}),
        );
        until("the end", || compacted(&rig).len() == at + 1);
    }
    let told = rig.events.all().into_iter();
    let told: Vec<_> = told
        .filter_map(|c| match c {
            Change::Compacted {
                stop, compacted, ..
            } => Some((stop.unwrap_or_default(), compacted)),
            _ => None,
        })
        .collect();
    assert_eq!(
        told,
        [
            ("cancelled".to_string(), Some(false)),
            ("end_turn".to_string(), Some(true))
        ]
    );
}

#[test]
fn a_turn_queued_behind_a_compaction_is_a_turn() {
    let rig = rig_with(FakeSpawner::with_responder(responder()));
    let (id, host) = started(&rig);
    compaction(&host, "_notchling/turn_start", &id);
    note(&host, "_notchling/turn_start", &id);
    compaction(&host, "_notchling/turn_end", &id);
    until("the compaction's end", || compacted(&rig).len() == 1);
    assert!(rig.runner.is_working(&id), "the queued turn still runs");
    note(&host, "_notchling/turn_end", &id);
    until("idle at the end", || !rig.runner.is_working(&id));
    assert_eq!(drained(&rig, &host), ["compacting", "working", "ended"]);
}

#[test]
fn a_host_lost_while_compacting_shows_no_finished_turn() {
    let rig = rig_with(FakeSpawner::with_responder(responder()));
    let (id, host) = started(&rig);
    compaction(&host, "_notchling/turn_start", &id);
    until("working", || rig.runner.is_working(&id));
    assert_eq!(drained(&rig, &host), ["compacting"]);
    assert_eq!(compacted(&rig).len(), 1);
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
    assert_eq!(
        drained(&rig, &host),
        ["working", "ended", "working", "ended"]
    );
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
    assert_eq!(drained(&rig, &host), NONE, "no turn ran, so none is shown");
}

#[test]
fn a_prompt_the_host_refuses_before_taking_it_shows_no_turn() {
    let rig = rig_with(quiet("session/prompt", "o1"));
    let (id, host) = started(&rig);
    let sent = later(&rig, &id, "o1", Delivery::Queue);
    let prompt = asked(&host, "session/prompt", 1);
    host.push(&json!({"jsonrpc": "2.0", "id": prompt["id"],
        "error": {"code": -32602, "message": "A turn is running."}}));
    assert_eq!(
        sent.recv_timeout(WAIT).unwrap(),
        Err(RunError::Refused("A turn is running.".into()))
    );
    until("idle", || !rig.runner.is_working(&id));
    assert_eq!(drained(&rig, &host), NONE);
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
    until("working again", || working(&rig) == 2);
    note(&host, "_notchling/turn_end", &id);
    until("idle at the end", || !rig.runner.is_working(&id));
    assert_eq!(
        drained(&rig, &host),
        ["working", "ended", "working", "ended"]
    );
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
    let turn = ["working", "ended"];
    assert_eq!(drained(&rig, &host), [turn, turn, turn].concat());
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
    assert_eq!(drained(&rig, &host), ["working", "ended"]);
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

fn late_queue(rig: &Rig, id: &str) {
    let late = rig
        .runner
        .prompt(id, "/work", "more", "o2", Delivery::Queue);
    assert_eq!(late, Err(RunError::Refused(LATE.into())));
}

#[test]
fn a_queue_the_host_answers_late_keeps_counting_until_the_answer() {
    let rig = hurried(rig_with(silent("_notchling/queue")), SHORT, WAIT);
    let (id, host) = started(&rig);
    say(&rig, &id, "first", "o1", Delivery::Queue);
    late_queue(&rig, &id);
    end_turn(&host);
    until("the first end", || ended(&rig) == 1);
    assert!(rig.runner.is_working(&id), "it may still be on its way");
    assert_eq!(rig.runner.close_unless_working(&id), Some(false));
    let queue = asked(&host, "_notchling/queue", 1);
    host.push(&json!({"jsonrpc": "2.0", "id": queue["id"], "result": {}}));
    until("idle", || !rig.runner.is_working(&id));
    rig.clock.fetch_add(61, Ordering::SeqCst);
    rig.runner.reap();
    assert_eq!(rig.runner.hosts(), [id], "an answered host is not stuck");
}

#[test]
fn a_late_answer_to_the_first_try_does_not_uncount_the_retry() {
    let rig = hurried(rig_with(silent("_notchling/queue")), SHORT, WAIT);
    let (id, host) = started(&rig);
    say(&rig, &id, "first", "o1", Delivery::Queue);
    late_queue(&rig, &id);
    let again = later(&rig, &id, "o2", Delivery::Queue);
    until("both tries", || {
        host.requests("_notchling/queue").len() == 2
    });
    let tries = host.requests("_notchling/queue");
    host.push(&json!({"jsonrpc": "2.0", "id": tries[0]["id"], "result": {}}));
    end_turn(&host);
    until("the first end", || ended(&rig) == 1);
    assert!(rig.runner.is_working(&id), "the retry is still on its way");
    host.push(&json!({"jsonrpc": "2.0", "id": tries[1]["id"], "result": {}}));
    let retried = again.recv_timeout(WAIT).expect("the retry never returned");
    assert!(matches!(
        retried,
        Ok(Route::Queue) | Err(RunError::Refused(_))
    ));
    until("idle", || !rig.runner.is_working(&id));
}

#[test]
fn a_host_that_never_answers_a_prompt_is_closed_as_stuck() {
    let rig = hurried(rig_with(silent("session/prompt")), SHORT, WAIT);
    let (id, _host) = started(&rig);
    let first = rig
        .runner
        .prompt(&id, "/work", "hello", "o1", Delivery::Queue);
    assert_eq!(first, Err(RunError::Refused(LATE.into())));
    assert!(rig.runner.is_working(&id), "the host may still take it");
    rig.clock.fetch_add(30, Ordering::SeqCst);
    rig.runner.reap();
    assert_eq!(rig.runner.hosts(), vec![id.clone()], "not before the bound");
    rig.clock.fetch_add(31, Ordering::SeqCst);
    rig.runner.reap();
    assert!(rig.runner.hosts().is_empty(), "the stuck host is closed");
    assert!(!rig.runner.is_working(&id));
}

#[test]
fn a_host_that_never_answers_a_queued_message_is_closed_as_stuck() {
    let rig = hurried(rig_with(silent("_notchling/queue")), SHORT, WAIT);
    let (id, host) = started(&rig);
    say(&rig, &id, "first", "o1", Delivery::Queue);
    late_queue(&rig, &id);
    end_turn(&host);
    until("the first end", || ended(&rig) == 1);
    rig.clock.fetch_add(61, Ordering::SeqCst);
    rig.runner.reap();
    assert!(rig.runner.hosts().is_empty(), "the stuck host is closed");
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
