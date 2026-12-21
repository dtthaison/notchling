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
fn an_existing_project_keeps_working_and_the_defaults_are_recorded() {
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
        .all(|p| p["detail"].is_string()));
    let on: Vec<bool> = reply["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["on"].as_bool().unwrap())
        .collect();
    assert_eq!(on, [true, true, true, true, false, true]);
    for p in [
        Permission::Issues,
        Permission::Comment,
        Permission::Push,
        Permission::Pr,
    ] {
        assert!(rig.train.allows(PROJECT, p));
    }
    assert!(!rig.train.allows(PROJECT, Permission::Merge));
    assert!(rig.train.allows(PROJECT, Permission::Release));
    let recorded =
        std::fs::read_to_string(rig.train.data_dir().join("github-permissions.json")).unwrap();
    assert!(recorded.contains("\"issues\": true") && recorded.contains("\"release\": true"));
}

#[test]
fn a_recorded_off_survives_a_new_train_over_the_same_folder() {
    let (rig, group) = group("perm-recorded");
    group
        .call(&agent_caller(), ops::DELIVERY_PERMISSION_OFF, &args("push"))
        .expect("off");
    group
        .call(
            &agent_caller(),
            ops::DELIVERY_PERMISSION_OFF,
            &args("release"),
        )
        .expect("off");
    let again = crate::delivery_train::permission_record::load(rig.train.data_dir(), PROJECT);
    assert!(!again[&Permission::Push]);
    assert!(!again[&Permission::Release]);
    assert!(again[&Permission::Issues]);
}

#[test]
fn turning_one_on_and_off_changes_only_that_gate() {
    let (rig, group) = group("perm-on-off");
    let on = group
        .call(&app_caller(), ops::DELIVERY_PERMISSION_ON, &args("release"))
        .expect("on");
    assert_eq!(on["changed"], false);
    group
        .call(&agent_caller(), ops::DELIVERY_PERMISSION_OFF, &args("push"))
        .expect("off");
    let back = group
        .call(&app_caller(), ops::DELIVERY_PERMISSION_ON, &args("push"))
        .expect("on");
    assert_eq!(back["changed"], true);
    assert!(rig.train.allows(PROJECT, Permission::Release));
    assert!(!rig.train.allows(PROJECT, Permission::Merge));
    let off = group
        .call(
            &agent_caller(),
            ops::DELIVERY_PERMISSION_OFF,
            &args("issues"),
        )
        .expect("off");
    assert_eq!(off["changed"], true);
    assert!(!rig.train.allows(PROJECT, Permission::Issues));
    assert!(rig.train.allows(PROJECT, Permission::Push));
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

#[test]
fn a_corrupt_record_reads_as_all_off_and_is_left_as_it_is() {
    let rig = rig("perm-corrupt", Vec::new(), 3);
    let file = rig.train.data_dir().join("github-permissions.json");
    std::fs::create_dir_all(rig.train.data_dir()).unwrap();
    std::fs::write(&file, b"{ not json").unwrap();
    for p in [
        Permission::Issues,
        Permission::Comment,
        Permission::Push,
        Permission::Pr,
        Permission::Release,
    ] {
        assert!(!rig.train.allows(PROJECT, p));
    }
    let refused = rig.train.set_permission(PROJECT, Permission::Issues, true);
    assert!(refused.is_err());
    assert!(!rig.train.allows(PROJECT, Permission::Issues));
    assert_eq!(std::fs::read(&file).unwrap(), b"{ not json");
}

#[test]
fn turning_off_works_even_when_the_record_broke_after_the_flags_were_loaded() {
    let rig = rig("perm-broke-after-load", Vec::new(), 3);
    assert!(rig.train.allows(PROJECT, Permission::Push));
    let file = rig.train.data_dir().join("github-permissions.json");
    std::fs::write(&file, b"{ not json").unwrap();
    let result = rig.train.set_permission(PROJECT, Permission::Push, false);
    assert!(result.is_err());
    assert!(!rig.train.allows(PROJECT, Permission::Push));
    assert!(!rig.train.allows(PROJECT, Permission::Issues));
}

#[test]
fn a_record_that_breaks_after_loading_reads_as_all_off() {
    let rig = rig("perm-broke-reads-off", Vec::new(), 3);
    assert!(rig.train.allows(PROJECT, Permission::Release));
    let file = rig.train.data_dir().join("github-permissions.json");
    std::fs::write(&file, b"{ not json").unwrap();
    assert!(!rig.train.allows(PROJECT, Permission::Release));
    std::fs::remove_file(&file).unwrap();
    assert!(rig.train.allows(PROJECT, Permission::Release));
}

#[test]
fn the_first_toggle_after_a_start_reports_a_real_change() {
    let rig = rig("perm-first-toggle", Vec::new(), 3);
    assert_eq!(
        rig.train.set_permission(PROJECT, Permission::Push, false),
        Ok(true)
    );
    assert_eq!(
        rig.train.set_permission(PROJECT, Permission::Push, false),
        Ok(false)
    );
    assert_eq!(
        rig.train.set_permission(PROJECT, Permission::Push, true),
        Ok(true)
    );
}

#[test]
fn a_fixed_record_is_read_again_without_a_restart() {
    let rig = rig("perm-fixed", Vec::new(), 3);
    let file = rig.train.data_dir().join("github-permissions.json");
    std::fs::create_dir_all(rig.train.data_dir()).unwrap();
    std::fs::write(&file, b"{ not json").unwrap();
    assert!(!rig.train.allows(PROJECT, Permission::Push));
    std::fs::remove_file(&file).unwrap();
    assert!(rig.train.allows(PROJECT, Permission::Push));
    assert!(rig.train.allows(PROJECT, Permission::Release));
}

#[test]
fn a_recorded_on_survives_a_new_train_over_the_same_folder() {
    let (rig, group) = group("perm-recorded-on");
    group
        .call(&agent_caller(), ops::DELIVERY_PERMISSION_OFF, &args("push"))
        .expect("off");
    let on = group
        .call(&app_caller(), ops::DELIVERY_PERMISSION_ON, &args("push"))
        .expect("on");
    assert_eq!(on["changed"], true);
    let again = crate::delivery_train::permission_record::load(rig.train.data_dir(), PROJECT);
    assert!(again[&Permission::Push]);
}

#[test]
fn a_user_merge_needs_only_the_project_permission_not_the_train_switch() {
    let (rig, _group) = group("perm-user-merge");
    assert!(!rig.train.allows(PROJECT, Permission::Merge));
    assert!(rig.train.allows_user(PROJECT, Permission::Merge));
}
