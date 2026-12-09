use super::machine_asks_rig::{machine, reason, rig, Rig, PASSWORD};
use crate::consent_testkit::{agent_caller, app_caller, shell, verified};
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
fn a_machine_of_another_organization_or_a_mixed_request_gets_no_card() {
    let r = base("add-refused");
    let err = add(&r, json!({"machine": "theirs"})).unwrap_err();
    assert_eq!(reason(&err), "never");
    let err = add(&r, json!({})).unwrap_err();
    assert_eq!(err.code, notchling_local_api::ErrorCode::BadRequest);
    let both = json!({"machine": "mine", "address": "worker@box.test"});
    let err = add(&r, both).unwrap_err();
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

fn by_address(r: &Rig, args: Value) -> String {
    let reply = add(r, args).unwrap();
    assert_eq!(reply["state"], "waiting", "{reply}");
    reply["request"]["id"].as_str().unwrap().to_string()
}

fn node_of(r: &Rig, name: &str) -> Option<bool> {
    r.machines
        .all()
        .iter()
        .find(|m| m.name == name)
        .map(|m| m.node.is_some())
}

#[test]
fn an_address_gets_one_card_that_adds_turns_node_on_and_lists_every_step() {
    let r = base("add-address");
    let id = by_address(
        &r,
        json!({"address": "worker@newbox.test", "name": "newbox"}),
    );
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.change["action"], "cluster_add");
    assert_eq!(row.change["fresh"], true);
    assert_eq!(row.change["admin"], "password");
    let steps: Vec<&str> = row.change["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(steps, ["plain", "rooted", "node-joined"]);
    let lines: Vec<&str> = row
        .facts
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["line"].as_str())
        .collect();
    assert!(lines.contains(&"consent-machine-cluster-new"), "{lines:?}");
    assert!(
        lines.contains(&"consent-machine-cluster-node-on"),
        "{lines:?}"
    );
    assert_eq!(
        lines
            .iter()
            .filter(|l| **l == "consent-machine-cluster-later")
            .count(),
        3
    );
    assert_eq!(node_of(&r, "newbox"), None);
    assert_eq!(r.rows().len(), 1);
    assert!(r.fixed.lock().unwrap().is_empty() && r.ssh.calls().is_empty());
}

#[test]
fn one_allow_registers_the_machine_turns_node_on_joins_and_reports_health() {
    let r = base("add-address-run");
    let id = by_address(
        &r,
        json!({"address": "worker@newbox.test", "name": "newbox"}),
    );
    *r.members.node.lock().unwrap() = Some(("newbox".to_string(), "aaaa".to_string()));
    let waiting = status(&r, json!({"machine": "newbox"}));
    assert_eq!(waiting["state"], "waiting");
    assert!(waiting["steps"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["status"] == "waiting"));
    let done = r
        .apply_with(&id, Some(json!({"password": PASSWORD})))
        .unwrap();
    assert_eq!(node_of(&r, "newbox"), Some(true));
    assert_eq!(*r.fixed.lock().unwrap(), ["plain", "rooted", "node-joined"]);
    assert!(done["steps"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["status"] == "done" && s["reason"].is_null()));
    assert_eq!(done["health"]["reachable"], true);
    assert_eq!(done["health"]["version"], "2.3.0");
    let after = status(&r, json!({"id": id}));
    assert_eq!(after["state"], "applied");
    assert_eq!(after["health"]["line"], "newbox: reachable, version 2.3.0.");
}

#[test]
fn an_unreached_member_and_a_machine_that_is_not_one_yet_say_so() {
    let r = base("add-health");
    let id = by_address(
        &r,
        json!({"address": "worker@newbox.test", "name": "newbox"}),
    );
    let waiting = status(&r, json!({"id": id}));
    assert_eq!(waiting["health"]["member"], false);
    *r.members.node.lock().unwrap() = Some(("newbox".to_string(), "bbbb".to_string()));
    let off = status(&r, json!({"id": id}));
    assert_eq!(off["health"]["reachable"], false);
    assert!(off["health"]["line"]
        .as_str()
        .unwrap()
        .contains("not reachable"));
}

#[test]
fn a_failed_step_is_reported_with_its_reason() {
    let r = base("add-failed");
    let id = by_address(
        &r,
        json!({"address": "worker@newbox.test", "name": "newbox"}),
    );
    r.breaks.store(true, Ordering::SeqCst);
    let err = r
        .apply_with(&id, Some(json!({"password": PASSWORD})))
        .unwrap_err();
    assert!(!err.message.is_empty());
    let after = status(&r, json!({"id": id}));
    assert_eq!(after["state"], "failed");
    assert!(after["steps"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["status"] == "failed" && !s["reason"].as_str().unwrap_or("").is_empty()));
}

#[test]
fn generic_taken_and_bad_addresses_open_no_card_and_register_nothing() {
    let r = base("add-address-refused");
    let err = add(&r, json!({"address": "worker@box.test", "name": "server"})).unwrap_err();
    assert_eq!(err.code, notchling_local_api::ErrorCode::BadRequest);
    let err = add(&r, json!({"address": "worker@server"})).unwrap_err();
    assert_eq!(err.code, notchling_local_api::ErrorCode::BadRequest);
    let err = add(&r, json!({"address": "worker@box.test", "name": "mine"})).unwrap_err();
    assert_eq!(err.code, notchling_local_api::ErrorCode::BadRequest);
    let err = add(&r, json!({"address": "nohost"})).unwrap_err();
    assert_eq!(err.code, notchling_local_api::ErrorCode::BadRequest);
    let err = add(&r, json!({"address": "worker@box.test", "extra": 1}));
    assert!(err.is_err() || r.rows().len() == 1);
    assert_eq!(node_of(&r, "box"), None);
    assert!(r.ssh.calls().is_empty());
}

#[test]
fn an_address_dry_run_registers_and_opens_nothing() {
    let r = base("add-address-dry");
    let dry = add(
        &r,
        json!({"address": "worker@newbox.test", "name": "newbox", "dryRun": true}),
    )
    .unwrap();
    assert_eq!(dry["dryRun"], true);
    assert!(r.rows().is_empty());
    assert_eq!(node_of(&r, "newbox"), None);
}

#[test]
fn a_machine_with_cluster_node_off_gets_it_turned_on_in_the_plan() {
    let r = base("add-node-on");
    let reply = add(&r, json!({"machine": "plain"})).unwrap();
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.change["late"], true);
    assert_eq!(row.change["fresh"], false);
    assert_eq!(node_of(&r, "plain"), Some(false));
    r.apply_with(&id, Some(json!({"password": PASSWORD})))
        .unwrap();
    assert_eq!(node_of(&r, "plain"), Some(true));
    assert_eq!(*r.fixed.lock().unwrap(), ["plain", "rooted", "node-joined"]);
}

#[test]
fn a_step_the_card_did_not_list_asks_again_after_the_machine_is_added() {
    let r = base("add-address-outside");
    let id = by_address(
        &r,
        json!({"address": "worker@newbox.test", "name": "newbox"}),
    );
    r.sign_in.store(true, Ordering::SeqCst);
    let err = r
        .apply_with(&id, Some(json!({"password": PASSWORD})))
        .unwrap_err();
    assert!(
        ["stale", "never"].contains(&reason(&err).as_str()),
        "{err:?}"
    );
    assert!(r.fixed.lock().unwrap().is_empty());
}

fn app_add(r: &Rig, args: Value) -> Result<Value, ApiError> {
    r.asks.call(&app_caller(), ops::CLUSTER_ADD, &args)
}

fn app_status(r: &Rig, args: Value) -> Result<Value, ApiError> {
    r.asks.call(&app_caller(), ops::CLUSTER_ADD_STATUS, &args)
}

fn app_card(r: &Rig) -> String {
    let reply = app_add(r, json!({"machine": "mine"})).unwrap();
    assert_eq!(reply["state"], "waiting", "{reply}");
    reply["request"]["id"].as_str().unwrap().to_string()
}

#[test]
fn a_shell_agent_is_still_refused_without_a_session() {
    let r = base("add-shell");
    *r.who.lock().unwrap() = shell("Terminal");
    let err = add(&r, json!({"machine": "mine"})).unwrap_err();
    assert_eq!(reason(&err), "no_session");
    assert!(r.rows().is_empty());
}

#[test]
fn the_app_gets_the_same_card_without_a_session() {
    let r = base("add-app-card");
    let id = app_card(&r);
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.change["action"], "cluster_add");
    assert_eq!(row.change["steps"].as_array().unwrap().len(), 3);
    assert!(row.session.is_none() && !row.verified);
    assert_eq!(r.rows().len(), 1);
    assert!(r.fixed.lock().unwrap().is_empty());
    assert!(r.ssh.calls().is_empty());
}

#[test]
fn the_app_keeps_every_other_check() {
    let r = base("add-app-checks");
    let err = app_add(&r, json!({"machine": "theirs"})).unwrap_err();
    assert_ne!(reason(&err), "no_session");
    assert!(r.rows().is_empty());
    let err = app_add(&r, json!({})).unwrap_err();
    assert_ne!(reason(&err), "no_session");
    r.cluster.store(false, Ordering::SeqCst);
    let err = app_add(&r, json!({"machine": "mine"})).unwrap_err();
    assert_eq!(reason(&err), "switch_off");
    assert!(r.rows().is_empty() && r.ssh.calls().is_empty());
}

#[test]
fn the_app_reads_its_own_status_and_one_allow_runs_the_plan() {
    let r = base("add-app-status");
    let id = app_card(&r);
    let waiting = app_status(&r, json!({"id": id})).unwrap();
    assert_eq!(waiting["state"], "waiting");
    assert_eq!(waiting["steps"].as_array().unwrap().len(), 3);
    let latest = app_status(&r, json!({"machine": "mine"})).unwrap();
    assert_eq!(latest["id"], json!(id));
    assert!(r.fixed.lock().unwrap().is_empty());
    let done = r
        .apply_with(&id, Some(json!({"password": PASSWORD})))
        .unwrap();
    assert_eq!(done["ran"], 3);
    let after = app_status(&r, json!({"id": id})).unwrap();
    assert_eq!(after["state"], "applied");
}

#[test]
fn another_agent_session_cannot_read_the_apps_status() {
    let r = base("add-app-other");
    let id = app_card(&r);
    *r.who.lock().unwrap() = verified("other");
    let err = r
        .asks
        .call(&agent_caller(), ops::CLUSTER_ADD_STATUS, &json!({"id": id}))
        .unwrap_err();
    assert_eq!(reason(&err), "no_run");
    let none = status(&r, json!({"machine": "mine"}));
    assert!(none["run"].is_null(), "{none}");
}

#[test]
fn the_app_cannot_read_an_agent_sessions_status() {
    let r = base("add-agent-app");
    let id = card(&r);
    let err = app_status(&r, json!({"id": id})).unwrap_err();
    assert_eq!(reason(&err), "no_run");
    let none = app_status(&r, json!({"machine": "mine"})).unwrap();
    assert!(none["run"].is_null(), "{none}");
}
