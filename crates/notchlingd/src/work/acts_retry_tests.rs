use crate::bots_ops::tests::{reason, rig, Rig};
use notchling_local_api::ops;
use serde_json::json;

fn state_of(r: &Rig, id: &str) -> String {
    r.app(ops::WORK_GET, json!({"id": id})).unwrap()["state"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn retry_of_a_proposed_item_is_refused_and_changes_nothing() {
    let r = rig("retry-proposed", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    let err = r.app(ops::WORK_RETRY, json!({"id": id})).unwrap_err();
    assert_eq!(reason(err), "bad_state");
    assert_eq!(state_of(&r, &id), "proposed");
    let err = r.agent(ops::WORK_RETRY, json!({"id": id})).unwrap_err();
    assert_eq!(reason(err), "bad_state");
    assert_eq!(state_of(&r, &id), "proposed");
}

#[test]
fn retry_of_a_waiting_item_that_is_not_held_is_refused() {
    let r = rig("retry-waiting", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    r.app(ops::WORK_APPROVE, json!({"id": id})).unwrap();
    let before = state_of(&r, &id);
    let err = r.app(ops::WORK_RETRY, json!({"id": id})).unwrap_err();
    assert_eq!(reason(err), "bad_state");
    assert_eq!(state_of(&r, &id), before);
}
