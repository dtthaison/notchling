use crate::consent_testkit::{agent_caller, app_caller};
use crate::delivery_train::merge_ops::DeliveryMergeOps;
use crate::delivery_train::rig_tests::{pull, rig};
use crate::op_group::OpGroup;
use notchling_local_api::{ops, OpSpec};
use serde_json::{json, Value};

#[test]
fn the_tiers_let_an_agent_read_and_turn_off_but_not_on() {
    let rig = rig("merge-op-tier", Vec::new(), 3);
    let group = DeliveryMergeOps::new(rig.train.clone());
    assert_eq!(
        group.spec(ops::DELIVERY_MERGE_STATUS),
        Some(OpSpec::AGENT_READ)
    );
    assert_eq!(
        group.spec(ops::DELIVERY_MERGE_OFF),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(group.spec(ops::DELIVERY_MERGE_ON), Some(OpSpec::APP));
    assert!(group.spec(ops::DELIVERY_MERGE_ASK).is_none());
}

#[test]
fn the_status_is_off_and_names_what_is_missing() {
    let rig = rig("merge-op-status", vec![pull(1)], 3);
    rig.train.shadow(&rig.repo()).expect("record");
    let group = DeliveryMergeOps::new(rig.train.clone());
    let reply = group
        .call(
            &agent_caller(),
            ops::DELIVERY_MERGE_STATUS,
            &json!({"project": "octo/hello"}),
        )
        .expect("status");
    assert_eq!(reply["on"], false);
    assert_eq!(reply["canTurnOn"], false);
    let names: Vec<&str> = reply["missing"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["condition"].as_str())
        .collect();
    assert_eq!(
        names,
        vec![
            "gatePinned",
            "floorT2AtFull",
            "testChangesT2",
            "verifiedIssue",
            "shadowCompared",
            "betaFirst",
            "caps"
        ]
    );
    assert!(reply["missing"][0]["text"].is_string());
    assert_eq!(reply["shadow"]["counts"]["seen"], 1);
}

#[test]
fn turning_it_on_is_refused_while_a_condition_is_missing() {
    let rig = rig("merge-op-on", Vec::new(), 3);
    let group = DeliveryMergeOps::new(rig.train.clone());
    let error = group
        .call(
            &app_caller(),
            ops::DELIVERY_MERGE_ON,
            &json!({"project": "octo/hello"}),
        )
        .expect_err("missing");
    let reason = error
        .data
        .as_ref()
        .and_then(|d| d.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    assert_eq!(reason, "conditions_missing");
    assert!(!rig.train.merge_switch("octo/hello").is_on());
}

#[test]
fn turning_it_off_always_works_and_says_whether_it_changed() {
    let rig = rig("merge-op-off", Vec::new(), 3);
    let group = DeliveryMergeOps::new(rig.train.clone());
    let off = |g: &DeliveryMergeOps| {
        g.call(
            &agent_caller(),
            ops::DELIVERY_MERGE_OFF,
            &json!({"project": "octo/hello"}),
        )
        .expect("off")
    };
    assert_eq!(off(&group)["changed"], false);
    rig.train.merge_switch("octo/hello").set(true);
    let reply = off(&group);
    assert_eq!(reply["on"], false);
    assert_eq!(reply["changed"], true);
    assert!(!rig.train.merge_switch("octo/hello").is_on());
}

#[test]
fn the_switch_is_off_in_a_new_train() {
    let rig = rig("merge-op-fresh", Vec::new(), 3);
    assert!(!rig.train.merge_switch("octo/hello").is_on());
    assert!(!rig.train.gate_pinned("octo/hello"));
}
