use super::machine_asks_rig::{machine, reason, rig, Rig, PASSWORD};
use crate::consent_testkit::agent_caller;
use crate::op_group::OpGroup;
use notchling_engine::machines::registry::NodeSettings;
use notchling_local_api::{ops, ApiError, OpSpec};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

fn base(tag: &str) -> Rig {
    let mut node = machine("mine", None);
    node.node = Some(NodeSettings::default());
    let mut theirs = machine("theirs", Some("Work"));
    theirs.node = Some(NodeSettings::default());
    rig(tag, vec![node, machine("plain", None), theirs])
}

fn add(r: &Rig, args: Value) -> Result<Value, ApiError> {
    r.asks.call(&agent_caller(), ops::CLUSTER_ADD, &args)
}

fn status(r: &Rig, args: Value) -> Value {
    r.asks
        .call(&agent_caller(), ops::CLUSTER_ADD_STATUS, &args)
        .unwrap()
}

fn card(r: &Rig) -> String {
    let reply = add(r, json!({"machine": "mine"})).unwrap();
    assert_eq!(reply["state"], "waiting", "{reply}");
    reply["request"]["id"].as_str().unwrap().to_string()
}

#[test]
fn the_tiers_are_kept() {
    let r = base("add-tiers");
    assert_eq!(r.asks.spec(ops::CLUSTER_ADD), Some(OpSpec::AGENT_ACTS));
    assert_eq!(
        r.asks.spec(ops::CLUSTER_ADD_STATUS),
        Some(OpSpec::AGENT_READ)
    );
}

#[test]
fn one_card_shows_every_step_the_user_and_the_admin_need() {
    let r = base("add-card");
    let id = card(&r);
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.change["action"], "cluster_add");
    assert_eq!(row.change["admin"], "password");
    let steps: Vec<&str> = row.change["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(steps, ["plain", "rooted", "node-joined"]);
    let facts = row.facts.as_array().unwrap();
    let machine = facts.iter().find(|f| f["line"] == "consent-machine");
    assert_eq!(machine.unwrap()["args"]["user"], "worker");
    let listed = facts
        .iter()
        .filter(|f| f["line"] == "consent-machine-step")
        .count();
    assert_eq!(listed, 3);
    assert_eq!(r.rows().len(), 1);
    assert!(r.fixed.lock().unwrap().is_empty());
}

#[test]
fn one_allow_runs_the_whole_plan_and_reports_each_step() {
    let r = base("add-run");
    let id = card(&r);
    let waiting = status(&r, json!({"machine": "mine"}));
    assert_eq!(waiting["state"], "waiting");
    assert_eq!(waiting["steps"].as_array().unwrap().len(), 3);
    let done = r
        .apply_with(&id, Some(json!({"password": PASSWORD})))
        .unwrap();
    assert_eq!(done["ran"], 3);
    assert_eq!(*r.fixed.lock().unwrap(), ["plain", "rooted", "node-joined"]);
    let steps = done["steps"].as_array().unwrap();
    assert!(steps.iter().all(|s| s["state"] == "pass"), "{done}");
    let after = status(&r, json!({"id": id}));
    assert_eq!(after["state"], "applied");
    assert_eq!(after["machine"], "mine");
    assert!(after["steps"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["state"] == "pass"));
    let again = r.apply_with(&id, Some(json!({"password": PASSWORD})));
    assert!(again.is_err());
    assert_eq!(r.fixed.lock().unwrap().len(), 3);
}

#[test]
fn the_cluster_switch_off_opens_nothing_and_names_the_switch() {
    let r = base("add-off");
    r.cluster.store(false, Ordering::SeqCst);
    let err = add(&r, json!({"machine": "mine"})).unwrap_err();
    assert_eq!(reason(&err), "switch_off");
    assert_eq!(
        err.data.as_ref().unwrap()["ask"]["command"],
        "notchling switch on cluster"
    );
    assert!(r.rows().is_empty() && r.ssh.calls().is_empty());
}

#[test]
fn switching_the_cluster_off_after_the_card_runs_nothing() {
    let r = base("add-off-late");
    let id = card(&r);
    r.cluster.store(false, Ordering::SeqCst);
    let err = r
        .apply_with(&id, Some(json!({"password": PASSWORD})))
        .unwrap_err();
    assert_eq!(reason(&err), "stale");
    assert!(r.fixed.lock().unwrap().is_empty());
}

#[test]
fn a_machine_without_cluster_node_or_of_another_organization_gets_no_card() {
    let r = base("add-refused");
    let err = add(&r, json!({"machine": "plain"})).unwrap_err();
    assert_eq!(reason(&err), "node_off");
    let err = add(&r, json!({"machine": "theirs"})).unwrap_err();
    assert_eq!(reason(&err), "never");
    let err = add(&r, json!({})).unwrap_err();
    assert_eq!(err.code, notchling_local_api::ErrorCode::BadRequest);
    assert!(r.rows().is_empty());
}

#[test]
fn a_step_outside_the_plan_asks_again() {
    let r = base("add-outside");
    let id = card(&r);
    r.sign_in.store(true, Ordering::SeqCst);
    r.read(ops::MACHINES_CHECK, json!({"machine": "mine"}))
        .unwrap();
    let err = r
        .apply_with(&id, Some(json!({"password": PASSWORD})))
        .unwrap_err();
    assert!(
        ["stale", "never"].contains(&reason(&err).as_str()),
        "{err:?}"
    );
    assert!(r.fixed.lock().unwrap().is_empty());
}

#[test]
fn a_dry_run_opens_no_card_and_a_joined_machine_has_nothing_to_join() {
    let r = base("add-dry");
    let dry = add(&r, json!({"machine": "mine", "dryRun": true})).unwrap();
    assert_eq!(dry["dryRun"], true);
    assert_eq!(dry["op"], ops::CLUSTER_ADD);
    assert!(r.rows().is_empty());
    let id = card(&r);
    r.apply_with(&id, Some(json!({"password": PASSWORD})))
        .unwrap();
    let err = add(&r, json!({"machine": "mine"})).unwrap_err();
    assert_eq!(reason(&err), "no_plan");
}

#[test]
fn the_join_step_stays_the_users_through_the_generic_requests() {
    let r = base("add-generic");
    let err = r
        .ask("cluster_add", json!({"machine": "mine"}))
        .unwrap_err();
    assert_eq!(err.code, notchling_local_api::ErrorCode::BadRequest);
    let err = r
        .ask("fix", json!({"machine": "mine", "step": "node-joined"}))
        .unwrap_err();
    assert_eq!(reason(&err), "never");
    let err = r.ask("join", json!({"machine": "mine"})).unwrap_err();
    assert_eq!(reason(&err), "never");
    assert!(r.rows().is_empty());
}

#[test]
fn status_without_a_run_says_none_and_a_bad_id_is_an_error() {
    let r = base("add-status");
    assert_eq!(status(&r, json!({}))["run"], Value::Null);
    let err = r
        .asks
        .call(
            &agent_caller(),
            ops::CLUSTER_ADD_STATUS,
            &json!({"id": "nope"}),
        )
        .unwrap_err();
    assert!(!err.message.is_empty());
}
