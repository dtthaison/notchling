use serde_json::json;

use super::add_by::{AddRun, Dot, Phase, Status, Target};

fn status(state: &str, steps: &[(&str, &str, Option<&str>)]) -> serde_json::Value {
    let rows: Vec<_> = steps
        .iter()
        .map(|(title, status, reason)| {
            json!({"id": title, "title": title, "status": status, "reason": reason})
        })
        .collect();
    json!({"id": "c1", "machine": "m1", "state": state, "steps": rows,
        "health": {"member": false, "line": "m1 is not a member yet."}})
}

fn tracking(target: Target) -> AddRun {
    let mut run = AddRun::new(target);
    run.answered(Ok(json!({"state": "waiting", "request": {"id": "c1"}})));
    run
}

#[test]
fn an_address_needs_text_without_spaces() {
    assert!(Target::address("", "").is_none());
    assert!(Target::address("   ", "x").is_none());
    assert!(Target::address("ssh -p 22 me@host", "").is_none());
    assert!(Target::address(" me@host ", "").is_some());
}

#[test]
fn the_requests_carry_the_machine_or_the_address() {
    let machine = Target::Machine("m1".into()).request();
    assert_eq!(machine.op, "cluster.add");
    assert_eq!(machine.args, json!({"machine": "m1"}));
    let bare = Target::address("me@host", "  ").unwrap().request();
    assert_eq!(bare.args, json!({"address": "me@host"}));
    let named = Target::address("me@host", " box ").unwrap().request();
    assert_eq!(named.args, json!({"address": "me@host", "name": "box"}));
}

#[test]
fn a_refused_request_shows_the_reason_and_can_be_sent_again() {
    let mut run = AddRun::new(Target::Machine("m1".into()));
    assert!(run.sending());
    run.answered(Err("Cluster is off".into()));
    let card = run.card();
    assert_eq!(card.line.as_deref(), Some("Cluster is off"));
    assert!(card.problem && card.retry);
    assert!(run.poll_request().is_none());
    let again = run.retry().expect("a refused request can be retried");
    assert_eq!(again.args, json!({"machine": "m1"}));
    assert!(run.sending());
    assert!(run.retry().is_none());
}

#[test]
fn an_answer_without_a_request_id_is_a_refusal() {
    let mut run = AddRun::new(Target::Machine("m1".into()));
    run.answered(Ok(json!({"state": "waiting"})));
    assert!(matches!(run.phase, Phase::Refused(_)));
}

#[test]
fn polling_asks_for_the_request_until_the_steps_end() {
    let mut run = tracking(Target::Machine("m1".into()));
    let poll = run
        .poll_request()
        .expect("polls while waiting for the Allow");
    assert_eq!(poll.op, "cluster.add.status");
    assert_eq!(poll.args, json!({"id": "c1"}));
    assert!(run.card().line.unwrap().contains("Allow"));

    run.polled(Ok(status(
        "applying",
        &[("Check", "done", None), ("Join", "waiting", None)],
    )));
    assert!(run.polling());
    let card = run.card();
    assert_eq!(card.steps.len(), 2);
    assert_eq!(card.steps[0].dot, Dot::Done);
    assert_eq!(card.steps[1].dot, Dot::Waiting);
    assert_eq!(card.health.as_deref(), Some("m1 is not a member yet."));

    run.polled(Ok(status(
        "applied",
        &[("Check", "done", None), ("Join", "done", None)],
    )));
    assert!(!run.polling());
    assert!(run.poll_request().is_none());
    let card = run.card();
    assert!(!card.problem);
    assert!(card.line.unwrap().contains("done"));
}

#[test]
fn a_failed_step_stops_polling_and_keeps_its_reason() {
    let mut run = tracking(Target::address("me@host", "").unwrap());
    run.polled(Ok(status(
        "applying",
        &[
            ("Check", "done", None),
            ("Join", "failed", Some("No route")),
        ],
    )));
    assert!(!run.polling());
    let card = run.card();
    assert!(card.problem);
    assert_eq!(card.steps[1].dot, Dot::Failed);
    assert_eq!(card.steps[1].reason.as_deref(), Some("No route"));
}

#[test]
fn a_closed_request_ends_the_poll_with_its_own_line() {
    for (state, word) in [
        ("denied", "not allowed"),
        ("expired", "ran out of time"),
        ("withdrawn", "withdrawn"),
    ] {
        let mut run = tracking(Target::Machine("m1".into()));
        run.polled(Ok(status(state, &[("Check", "waiting", None)])));
        assert!(!run.polling(), "{state}");
        let card = run.card();
        assert!(card.problem, "{state}");
        assert!(card.line.unwrap().contains(word), "{state}");
    }
}

#[test]
fn three_missed_polls_in_a_row_end_the_run() {
    let mut run = tracking(Target::Machine("m1".into()));
    run.polled(Err("timeout".into()));
    run.polled(Ok(status("applying", &[])));
    run.polled(Err("timeout".into()));
    run.polled(Err("timeout".into()));
    assert!(run.polling());
    run.polled(Err("timeout".into()));
    let card = run.card();
    assert!(matches!(run.phase, Phase::Refused(_)));
    assert!(card.problem && card.retry);
    assert!(card.line.unwrap().contains("timeout"));
}

#[test]
fn a_run_with_no_row_ends_with_the_gone_line() {
    let mut run = tracking(Target::Machine("m1".into()));
    run.polled(Ok(json!({"run": null})));
    assert!(matches!(run.phase, Phase::Refused(_)));
}

#[test]
fn parse_reads_the_reply_shape_of_cluster_add_status() {
    let parsed = Status::parse(&status("applying", &[("Join", "failed", Some("x"))])).unwrap();
    assert_eq!(parsed.steps[0].reason.as_deref(), Some("x"));
    assert_eq!(parsed.health.as_deref(), Some("m1 is not a member yet."));
    assert!(Status::parse(&json!({"run": null})).is_none());
}
