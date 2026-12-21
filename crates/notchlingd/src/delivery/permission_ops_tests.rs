use crate::consent_testkit::{agent_caller, app_caller};
use crate::delivery_train::merge_ops::DeliveryMergeOps;
use crate::delivery_train::permission_ops::DeliveryPermissionOps;
use crate::delivery_train::rig_tests::rig;
use crate::op_group::OpGroup;
use notchling_engine::forge::permission::{Gate, Permission};
use notchling_local_api::{ops, OpSpec};
use serde_json::{json, Value};

const PROJECT: &str = "octo/hello";

fn group(
    name: &str,
) -> (
    crate::delivery_train::rig_tests::Rig,
    std::sync::Arc<DeliveryPermissionOps>,
) {
    let rig = rig(name, Vec::new(), 3);
    let merge = DeliveryMergeOps::new(rig.train.clone());
    let group = DeliveryPermissionOps::new(rig.train.clone(), merge);
    (rig, group)
}

fn args(name: &str) -> Value {
    json!({"project": PROJECT, "name": name})
}

#[test]
fn an_agent_reads_and_turns_off_but_only_the_app_turns_on() {
    let (_rig, group) = group("perm-tier");
    assert_eq!(
        group.spec(ops::DELIVERY_PERMISSION_LIST),
        Some(OpSpec::AGENT_READ)
    );
    assert_eq!(
        group.spec(ops::DELIVERY_PERMISSION_OFF),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(group.spec(ops::DELIVERY_PERMISSION_ON), Some(OpSpec::APP));
    assert!(group.spec(ops::DELIVERY_PERMISSION_ASK).is_none());
}

#[test]
fn all_six_start_off_and_the_list_names_each() {
    let (rig, group) = group("perm-list");
    let reply = group
        .call(
            &agent_caller(),
            ops::DELIVERY_PERMISSION_LIST,
            &json!({"project": PROJECT}),
        )
        .expect("list");
    let names: Vec<&str> = reply["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["issues", "comment", "push", "pr", "merge", "release"]
    );
    assert!(reply["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .all(|p| p["on"] == false && p["detail"].is_string()));
    for p in Permission::ALL {
        assert!(!rig.train.allows(PROJECT, p));
    }
}

#[test]
fn turning_one_on_and_off_changes_only_that_gate() {
    let (rig, group) = group("perm-on-off");
    let on = group
        .call(&app_caller(), ops::DELIVERY_PERMISSION_ON, &args("issues"))
        .expect("on");
    assert_eq!(on["changed"], true);
    assert!(rig.train.allows(PROJECT, Permission::Issues));
    assert!(!rig.train.allows(PROJECT, Permission::Push));
    let off = group
        .call(
            &agent_caller(),
            ops::DELIVERY_PERMISSION_OFF,
            &args("issues"),
        )
        .expect("off");
    assert_eq!(off["changed"], true);
    assert!(!rig.train.allows(PROJECT, Permission::Issues));
}

#[test]
fn a_bad_name_or_project_is_refused() {
    let (_rig, group) = group("perm-bad");
    let bad = group
        .call(
            &agent_caller(),
            ops::DELIVERY_PERMISSION_OFF,
            &args("deploy"),
        )
        .expect_err("name");
    assert!(bad.message.contains("delivery.permission"));
    let other = group
        .call(
            &agent_caller(),
            ops::DELIVERY_PERMISSION_OFF,
            &json!({"project": "x/y", "name": "pr"}),
        )
        .expect_err("project");
    assert!(other.message.contains("not one of your projects"));
}

#[test]
fn the_merge_entry_is_the_old_merge_switch() {
    let (rig, group) = group("perm-merge");
    let refused = group
        .call(&app_caller(), ops::DELIVERY_PERMISSION_ON, &args("merge"))
        .expect_err("conditions");
    assert_eq!(
        refused
            .data
            .as_ref()
            .and_then(|d| d.get("reason"))
            .and_then(Value::as_str),
        Some("conditions_missing")
    );
    rig.train.merge_switch(PROJECT).set(true);
    assert!(rig.train.allows(PROJECT, Permission::Merge));
    let listed = group
        .call(
            &agent_caller(),
            ops::DELIVERY_PERMISSION_LIST,
            &json!({"project": PROJECT}),
        )
        .expect("list");
    assert_eq!(listed["permissions"][4]["on"], true);
    group
        .call(
            &agent_caller(),
            ops::DELIVERY_PERMISSION_OFF,
            &args("merge"),
        )
        .expect("off");
    assert!(!rig.train.merge_switch(PROJECT).is_on());
}

#[test]
fn the_old_merge_command_still_turns_the_merge_entry_off() {
    let rig = rig("perm-alias", Vec::new(), 3);
    let old = DeliveryMergeOps::new(rig.train.clone());
    rig.train
        .permission_switch(PROJECT, Permission::Merge)
        .set(true);
    assert!(rig.train.allows(PROJECT, Permission::Merge));
    old.call(
        &agent_caller(),
        ops::DELIVERY_MERGE_OFF,
        &json!({"project": PROJECT}),
    )
    .expect("old off");
    assert!(!rig.train.allows(PROJECT, Permission::Merge));
    let status = old
        .call(
            &agent_caller(),
            ops::DELIVERY_MERGE_STATUS,
            &json!({"project": PROJECT}),
        )
        .expect("old status");
    assert_eq!(status["on"], false);
}
