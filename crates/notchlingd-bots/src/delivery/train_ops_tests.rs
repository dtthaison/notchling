use crate::delivery_train::ops::DeliveryTrainOps;
use crate::delivery_train::rig_tests::{landing_rig as rig, pull, MAIN};
use crate::op_group::OpGroup;
use notchling_local_api::{ops, ApiError, Tier};
use serde_json::{json, Value};

fn reason(error: &ApiError) -> String {
    error
        .data
        .as_ref()
        .and_then(|data| data.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn hello() -> Value {
    json!({"project": "octo/hello"})
}

#[test]
fn only_the_user_runs_or_resumes_and_an_agent_may_hold() {
    let rig = rig("tiers", Vec::new(), 3);
    let group = DeliveryTrainOps::new(rig.train.clone());
    let tier = |op: &str| group.spec(op).expect("spec").tier;
    assert_eq!(tier(ops::DELIVERY_TRAIN_STATUS), Tier::Agent);
    assert_eq!(tier(ops::DELIVERY_TRAIN_HOLD), Tier::Agent);
    assert_eq!(tier(ops::DELIVERY_TRAIN_RUN), Tier::App);
    assert_eq!(tier(ops::DELIVERY_TRAIN_RESUME), Tier::App);
    assert!(group.spec(ops::DELIVERY_STATUS).is_none());
}

#[test]
fn status_with_nothing_kept_gives_a_hint_and_the_switch() {
    let rig = rig("status-none", Vec::new(), 3);
    let group = DeliveryTrainOps::new(rig.train.clone());
    let reply = group.status(&json!({})).expect("status");
    assert_eq!(reply["on"], false);
    assert_eq!(reply["projects"], json!([]));
    assert!(reply["hint"].is_string());
}

#[test]
fn run_turns_the_switch_on_takes_a_step_and_off_turns_it_off() {
    let rig = rig("run", vec![pull(1)], 3);
    let group = DeliveryTrainOps::new(rig.train.clone());
    let reply = group.run(&hello()).expect("run");
    assert_eq!(reply["on"], true);
    assert_eq!(reply["projects"][0]["position"], "testing");
    assert!(rig.train.switch().is_on());
    let status = group.status(&hello()).expect("status");
    assert_eq!(status["on"], true);
    assert_eq!(status["projects"][0]["position"], "testing");
    assert_eq!(status["projects"][0]["run"]["pulls"], json!([1]));
    let off = group.run(&json!({"off": true})).expect("off");
    assert_eq!(off["on"], false);
    assert!(!rig.train.switch().is_on());
}

#[test]
fn run_says_which_project_when_none_is_known() {
    let rig = rig("run-none", Vec::new(), 3);
    let group = DeliveryTrainOps::new(rig.train.clone());
    let error = group
        .run(&json!({"project": "nonsense"}))
        .expect_err("error");
    assert_eq!(reason(&error), "no_project");
}

#[test]
fn hold_needs_a_reason_and_stops_the_project_until_resume() {
    let rig = rig("hold", vec![pull(1)], 3);
    let group = DeliveryTrainOps::new(rig.train.clone());
    let error = group.hold(&hello()).expect_err("no reason");
    assert_eq!(reason(&error), "bad_value");
    let error = group
        .hold(&json!({"project": "octo/hello", "reason": "x".repeat(300)}))
        .expect_err("long");
    assert_eq!(reason(&error), "bad_value");
    let held = group
        .hold(&json!({"project": "octo/hello", "reason": "checking the runners"}))
        .expect("hold");
    assert_eq!(held["held"], true);
    let report = group.run(&hello()).expect("run");
    assert_eq!(report["projects"][0]["position"], "idle");
    assert!(rig.host.with(|s| s.built.is_empty()));
    let status = group.status(&hello()).expect("status");
    assert_eq!(
        status["projects"][0]["held"]["project"],
        "checking the runners"
    );
    let resumed = group.resume(&hello()).expect("resume");
    assert_eq!(resumed["held"], false);
    let report = group.run(&hello()).expect("run");
    assert_eq!(report["projects"][0]["position"], "testing");
}

#[test]
fn a_pull_request_hold_keeps_only_that_pull_out() {
    let rig = rig("hold-pr", vec![pull(1), pull(2)], 3);
    let group = DeliveryTrainOps::new(rig.train.clone());
    group
        .hold(&json!({"project": "octo/hello", "pr": 1, "reason": "wait"}))
        .expect("hold");
    group.run(&hello()).expect("run");
    assert_eq!(rig.host.with(|s| s.built["cand1"].clone()), vec![2]);
    let bad = group
        .hold(&json!({"project": "octo/hello", "pr": 0, "reason": "wait"}))
        .expect_err("zero");
    assert_eq!(reason(&bad), "bad_value");
    assert_eq!(rig.main(), MAIN);
}

#[test]
fn resume_with_nothing_kept_says_so() {
    let rig = rig("resume-none", Vec::new(), 3);
    let group = DeliveryTrainOps::new(rig.train.clone());
    let error = group.resume(&hello()).expect_err("error");
    assert_eq!(reason(&error), "not_found");
}
