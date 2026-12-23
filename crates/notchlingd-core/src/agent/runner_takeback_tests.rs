use crate::agent_runner::tests::{rig, until, Rig, A, A_TEXT};
use crate::outbox_runners::Back;
use notchling_engine::tools::acp::fake::FakeHandle;
use notchling_local_api::ApiError;
use serde_json::json;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

const META: &str = r#"{"t":"meta","id":"a"}"#;
const QUEUED: &str =
    r#"{"t":"queued","id":"q1","text":"hi","delivery":"queue","source":"chat","outbox":"ob-1"}"#;
const USER: &str = r#"{"t":"user","id":"q1","text":"hi","source":"chat","outbox":"ob-1"}"#;
const DROPPED: &str = r#"{"t":"dropped","id":"q1","reason":"taken back"}"#;

fn write(r: &Rig, lines: &[&str]) {
    let path = format!("agent/sessions/2026/12/05/{A}.jsonl");
    r.dir.write(&path, &format!("{}\n", lines.join("\n")));
}

#[test]
fn a_closed_host_with_no_line_does_not_hold_the_message() {
    let r = rig(true, true);
    write(&r, &[META]);
    assert_eq!(r.hosts.take_back(A, "ob-1").unwrap(), Back::Absent);
}

#[test]
fn an_open_host_that_never_saw_the_message_does_not_hold_it() {
    let r = rig(true, true);
    let host = open(&r, &[]);
    let (rx, asked) = taking_back(&r, &host);
    let result = json!({"taken": false, "seen": false});
    host.push(&json!({"jsonrpc": "2.0", "id": asked["id"], "result": result}));
    assert_eq!(rx.recv_timeout(LONG).unwrap().unwrap(), Back::Absent);
}

#[test]
fn an_open_host_that_saw_the_message_before_its_line_keeps_it_delivered() {
    let r = rig(true, true);
    let host = open(&r, &[]);
    let (rx, asked) = taking_back(&r, &host);
    let result = json!({"taken": false, "seen": true});
    host.push(&json!({"jsonrpc": "2.0", "id": asked["id"], "result": result}));
    assert_eq!(rx.recv_timeout(LONG).unwrap().unwrap(), Back::Delivered);
}

#[test]
fn a_closed_host_answers_from_the_transcript() {
    let r = rig(true, true);
    write(&r, &[META, QUEUED]);
    assert!(
        r.hosts.take_back(A, "ob-1").unwrap().gone(),
        "queued can never run"
    );
    write(&r, &[META, QUEUED, DROPPED]);
    assert!(r.hosts.take_back(A, "ob-1").unwrap().gone());
    write(&r, &[META, QUEUED, USER]);
    assert!(
        !r.hosts.take_back(A, "ob-1").unwrap().gone(),
        "taken stays delivered"
    );
}

const LOST: &str = r#"{"t":"dropped","id":"q1","reason":"host_gone"}"#;
const LONG: Duration = Duration::from_secs(20);

fn open(r: &Rig, lines: &[&str]) -> FakeHandle {
    let mut all = vec![A_TEXT.trim_end()];
    all.extend(lines);
    write(r, &all);
    r.hosts.open(A).unwrap();
    until("the host", || !r.spawner.spawned().is_empty());
    let host = r.spawner.spawned().pop().unwrap();
    until("loaded", || !host.requests("session/load").is_empty());
    host
}

fn taking_back(
    r: &Rig,
    host: &FakeHandle,
) -> (Receiver<Result<Back, ApiError>>, serde_json::Value) {
    let (tx, rx) = channel();
    let hosts = r.hosts.clone();
    std::thread::spawn(move || {
        let _ = tx.send(hosts.take_back(A, "ob-1"));
    });
    until("the take back", || {
        host.requests("_notchling/take_back").len() == 1
    });
    (rx, host.requests("_notchling/take_back").pop().unwrap())
}

fn refused(r: &Rig, host: &FakeHandle) -> Result<bool, ApiError> {
    let (rx, asked) = taking_back(r, host);
    host.push(&json!({"jsonrpc": "2.0", "id": asked["id"], "result": {"taken": false}}));
    rx.recv_timeout(LONG).unwrap().map(Back::gone)
}

#[test]
fn a_reopened_host_that_dropped_the_message_at_load_lets_it_go() {
    let r = rig(true, true);
    let host = open(&r, &[QUEUED, LOST]);
    assert!(refused(&r, &host).unwrap(), "it was dropped: it never ran");
}

#[test]
fn an_open_host_that_took_the_message_keeps_it_delivered() {
    let r = rig(true, true);
    let host = open(&r, &[QUEUED, USER]);
    assert!(!refused(&r, &host).unwrap());
    write(&r, &[A_TEXT.trim_end(), QUEUED]);
    assert!(!refused_again(&r, &host), "a turn is taking it right now");
}

fn refused_again(r: &Rig, host: &FakeHandle) -> bool {
    let (tx, rx) = channel();
    let hosts = r.hosts.clone();
    std::thread::spawn(move || {
        let _ = tx.send(hosts.take_back(A, "ob-1"));
    });
    until("the second take back", || {
        host.requests("_notchling/take_back").len() == 2
    });
    let asked = host.requests("_notchling/take_back").pop().unwrap();
    host.push(&json!({"jsonrpc": "2.0", "id": asked["id"], "result": {"taken": false}}));
    rx.recv_timeout(LONG).unwrap().unwrap().gone()
}

#[test]
fn a_host_that_goes_away_under_a_take_back_answers_from_the_transcript() {
    let r = rig(true, true);
    let host = open(&r, &[QUEUED]);
    let (rx, _) = taking_back(&r, &host);
    host.die(None);
    let taken = rx.recv_timeout(LONG).unwrap();
    assert!(
        taken.unwrap().gone(),
        "queued in a host that is gone can never run"
    );
}

#[test]
fn an_older_open_host_that_does_not_say_seen_answers_from_the_transcript() {
    let r = rig(true, true);
    let host = open(&r, &[]);
    assert!(
        refused(&r, &host).unwrap(),
        "no line: the message never reached the host"
    );
}
