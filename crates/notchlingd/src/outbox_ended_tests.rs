use crate::acting_ops_tests::app;
use crate::op_group::OpGroup;
use crate::outbox_testkit::{rig, Rig, IDLE, T0};
use notchling_engine::outbox::{State, Why, DONE_STOPS_AFTER_TRIES};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

fn respawned() -> Vec<String> {
    ["claude", "respawn", IDLE].map(String::from).to_vec()
}

fn listed(r: &Rig, id: &str) -> Value {
    let list = r
        .ops
        .call(&app(), "outbox.list", &json!({"session": "job-idle"}))
        .unwrap();
    list.as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(id))
        .expect("the row is listed")
        .clone()
}

#[test]
fn a_reply_to_an_ended_background_job_resumes_it_then_types() {
    let r = rig();
    r.files.set_state(IDLE, "done");
    let row = r.send("job-idle", "is the check green now?");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    assert_eq!(*r.launched.runs.lock().unwrap(), [respawned()]);
    assert!(r.typed().contains("is the check green now?"));
    assert_eq!(r.row(&row.id), None, "the reply went in");
}

#[test]
fn a_reply_to_an_ended_job_that_will_not_resume_says_why_at_once_and_types_nothing() {
    let r = rig();
    r.launched.refuses.store(true, Ordering::SeqCst);
    r.files.set_state(IDLE, "done");
    let row = r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    assert_eq!(*r.launched.runs.lock().unwrap(), [respawned()]);
    assert_eq!(r.typed(), "");
    assert_eq!(
        r.attaches(),
        0,
        "nothing attached to a job that is not there"
    );
    let now = r.row(&row.id).expect("the message is kept");
    assert_eq!((now.state, now.why), (State::Waiting, Some(Why::Retry)));
    let wire = listed(&r, &row.id);
    assert_eq!(wire["why"], "wake");
    assert_eq!(
        wire["error"],
        notchling_locale::chat::outbox_ended_unresumable()
    );
}

#[test]
fn an_ended_job_that_never_resumes_stops_after_its_tries_and_is_never_unsure() {
    let r = rig();
    r.launched.refuses.store(true, Ordering::SeqCst);
    r.files.set_state(IDLE, "done");
    let row = r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    let mut at = T0;
    for n in 1..=DONE_STOPS_AFTER_TRIES {
        p.pass(r.at(at));
        let now = r.row(&row.id).unwrap();
        assert_eq!(now.state, State::Waiting, "try {n}");
        at = now.next_ms.unwrap();
    }
    p.pass(r.at(at));
    assert_eq!(r.row(&row.id).unwrap().state, State::Stopped);
    assert_eq!(r.typed(), "");
}

#[test]
fn a_reply_to_a_live_job_is_not_resumed() {
    let r = rig();
    let row = r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    assert!(r.launched.runs.lock().unwrap().is_empty());
    assert_eq!(r.row(&row.id), None);
}
