use super::*;
use crate::bots_ops::tests::{rig, Rig};
use notchling_local_api::ops;

fn phone(r: &Rig) -> Arc<WorkBridge> {
    let bridge = WorkBridge::new();
    bridge.bind_bots(r.ops.clone());
    bridge
}

fn proposed(r: &Rig) -> String {
    r.install("maintainer", "p");
    r.propose("p", "k1")["id"].as_str().unwrap().to_string()
}

#[test]
fn a_proposals_own_words_never_reach_the_phone() {
    let r = rig("phone-list", true);
    let id = proposed(&r);
    let app = r.app(ops::WORK_LIST, json!({})).unwrap();
    assert!(app["items"][0]["title"]
        .as_str()
        .unwrap()
        .contains("Fix the thing"));
    let bridge = phone(&r);
    let reply = bridge.call("work.list", json!({})).unwrap();
    let item = &reply["items"][0];
    assert_eq!(item["id"], id.as_str());
    assert!(!item["title"].as_str().unwrap().contains("Fix the thing"));
    assert!(item.get("detail").is_none());
    assert_eq!(reply["bots"]["enabled"], true);
    assert!(!reply.to_string().contains("null"));
}

#[test]
fn an_item_answers_with_tasks_and_notes_and_no_steering_text() {
    let r = rig("phone-get", true);
    let id = proposed(&r);
    r.app(
        ops::WORK_TASK_ADD,
        json!({"id": id, "title": "write the test"}),
    )
    .unwrap();
    r.app(
        ops::WORK_STEER,
        json!({"id": id, "text": "private steer words", "key": "k-steer"}),
    )
    .unwrap();
    let bridge = phone(&r);
    let reply = bridge.call("work.get", json!({"itemId": id})).unwrap();
    assert_eq!(reply["item"]["id"], id.as_str());
    assert_eq!(reply["tasks"][0]["title"], "write the test");
    assert!(reply["events"].is_array());
    assert!(!reply.to_string().contains("private steer words"));
    assert!(reply["item"].get("taskList").is_none());
    assert!(reply["item"].get("lease").is_none());
    let notes = reply["notes"].as_array().unwrap();
    assert!(notes
        .iter()
        .any(|n| n["kind"] == "steer" && n.get("text").is_none()));
}

#[test]
fn deciding_and_steering_go_through_the_app_ops() {
    let r = rig("phone-act", true);
    let id = proposed(&r);
    let bridge = phone(&r);
    let steered = bridge
        .call(
            "work.steer",
            json!({"itemId": id, "text": "keep it small", "key": "k-1"}),
        )
        .unwrap();
    assert_eq!(steered["noted"], true);
    assert!(steered["n"].is_number());
    let again = bridge
        .call(
            "work.steer",
            json!({"itemId": id, "text": "keep it small", "key": "k-1"}),
        )
        .unwrap();
    assert_eq!(again["n"], steered["n"]);
    let approved = bridge
        .call("work.decide", json!({"itemId": id, "action": "approve"}))
        .unwrap();
    assert!(approved["state"].is_string());
    let parked = bridge
        .call("work.decide", json!({"itemId": id, "action": "park"}))
        .unwrap_err();
    assert!(parked.message.contains("park refused"));
    let refused = bridge
        .call("work.decide", json!({"itemId": id, "action": "delete"}))
        .unwrap_err();
    assert!(refused.message.contains("not valid"));
}

#[test]
fn stop_holds_one_item_or_every_open_item_of_a_project() {
    let r = rig("phone-stop", true);
    let id = proposed(&r);
    r.propose("p", "k2");
    let bridge = phone(&r);
    assert_eq!(
        bridge.call("work.stop", json!({"itemId": id})).unwrap()["stopped"],
        1
    );
    assert_eq!(
        bridge.call("work.stop", json!({"project": "p"})).unwrap()["stopped"],
        2
    );
    assert!(bridge.call("work.stop", json!({})).is_err());
}

#[test]
fn a_mac_with_bots_off_still_answers_the_reads_and_refuses_the_rest() {
    let r = rig("phone-off", true);
    let id = proposed(&r);
    r.switch.set(false);
    let bridge = phone(&r);
    assert!(bridge.call("work.list", json!({})).is_ok());
    let refused = bridge
        .call("work.steer", json!({"itemId": id, "text": "x", "key": "k"}))
        .unwrap_err();
    assert!(!refused.message.is_empty());
}

#[test]
fn without_bots_every_op_is_invalid() {
    let bridge = WorkBridge::new();
    assert!(bridge.call("work.list", json!({})).is_err());
    assert!(bridge
        .call("output.get", json!({"outputId": "o1"}))
        .is_err());
}

#[test]
fn model_text_is_stripped_and_capped() {
    assert_eq!(scrub("a\u{200B}b\u{202E}c\u{0007}d\ne", 100), "abcd\ne");
    assert_eq!(scrub("abcdef", 3), "abc");
    let cleaned = tidy(
        &json!({"title": "x".repeat(400), "text": "y".repeat(3000), "gone": null,
            "list": [{"a": null, "b": "ok\u{FEFF}"}]}),
        TEXT_CAP,
    );
    assert_eq!(cleaned["title"].as_str().unwrap().chars().count(), 300);
    assert_eq!(cleaned["text"].as_str().unwrap().chars().count(), 2000);
    assert!(cleaned.get("gone").is_none());
    assert_eq!(cleaned["list"][0], json!({"b": "ok"}));
}

#[test]
fn a_repeated_decide_with_the_same_key_answers_the_first_reply() {
    let r = rig("phone-decide-key", true);
    let id = proposed(&r);
    let bridge = phone(&r);
    let ask = json!({"itemId": id, "action": "approve", "key": "d-1"});
    let first = bridge.call("work.decide", ask.clone()).unwrap();
    let again = bridge.call("work.decide", ask).unwrap();
    assert_eq!(first["state"], again["state"]);
    assert!(bridge
        .call(
            "work.decide",
            json!({"itemId": id, "action": "approve", "key": "d-2"})
        )
        .is_err());
}

#[test]
fn rereview_phone_reject_records_the_phone_and_device() {
    let r = rig("phone-reject-device", true);
    let id = proposed(&r);
    let reply = phone(&r)
        .call(
            "work.decide",
            json!({"itemId": id, "action": "reject", "device": "phone-1"}),
        )
        .unwrap();
    assert_eq!(reply["state"], "closed");
    let events = r.store.events(&id).unwrap();
    let event = events.last().unwrap();
    assert_eq!(event.by, "phone");
    assert_eq!(event.device.as_deref(), Some("phone-1"));
}

fn keep_proof(r: &Rig, id: &str) -> std::path::PathBuf {
    use notchling_engine::bots::outputs::{NewOutput, OutputStore, Trust};
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let pid = std::process::id();
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nl-phone-proof-{id}-{pid}-{n}"));
    let _ = std::fs::remove_dir_all(&dir);
    let outputs = Arc::new(OutputStore::new(&dir));
    r.ops.bind_outputs(outputs.clone());
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../protocol/fixtures/WorkProofResponse.json"
    ))
    .unwrap();
    let mut proof = fixture["data"]["proof"].clone();
    proof["item"] = json!(id);
    let new = NewOutput {
        kind: crate::bots_build::PROOF_KIND,
        mime: "application/json",
        run: "run-1",
        item: Some(id),
        bot: "builder",
        project: "p",
        trust: Trust::Code,
        created_ms: 5,
    };
    outputs
        .put(&r.store, &new, &serde_json::to_vec(&proof).unwrap())
        .unwrap();
    dir
}

#[test]
fn a_build_items_pr_checks_and_proof_flag_reach_the_phone() {
    let r = rig("phone-build", true);
    let id = proposed(&r);
    let dir = keep_proof(&r, &id);
    let bridge = phone(&r);
    let bots = r.ops.clone();
    let mut item = json!({"id": id, "progress": {
        "state": "review", "detail": "ci", "fixRounds": 1,
        "pr": {"number": 57, "url": "https://github.com/example/notchling/pull/57", "draft": true},
        "checks": {"passed": 3, "failed": 0, "running": 1}}});
    bridge.build_facts(&bots, &id, &mut item);
    assert_eq!(item["pr"]["number"], 57);
    assert_eq!(item["checks"]["passed"], 3);
    assert_eq!(item["proofReady"], true);
    assert_eq!(item["progress"]["detail"], "ci");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_pr_link_outside_github_never_reaches_the_phone() {
    let r = rig("phone-build-link", true);
    let id = proposed(&r);
    let bridge = phone(&r);
    let bots = r.ops.clone();
    let mut item = json!({"id": id, "progress": {
        "pr": {"number": 7, "url": "https://evil.example/pull/7", "draft": false},
        "checks": {"passed": 0, "failed": 1, "running": 0}}});
    bridge.build_facts(&bots, &id, &mut item);
    assert!(item.get("pr").is_none());
    assert!(item["progress"].get("pr").is_none());
    assert_eq!(item["checks"]["failed"], 1);
    assert_eq!(item["proofReady"], false);
}

#[test]
fn an_item_with_no_build_gets_no_build_fields() {
    let r = rig("phone-no-build", true);
    let id = proposed(&r);
    let bridge = phone(&r);
    let reply = bridge.call("work.get", json!({"itemId": id})).unwrap();
    for key in ["progress", "pr", "checks", "proofReady"] {
        assert!(reply["item"].get(key).is_none(), "{key}");
    }
}

#[test]
fn the_proof_comes_from_the_kept_output_and_is_refused_when_there_is_none() {
    let r = rig("phone-proof", true);
    let id = proposed(&r);
    let bridge = phone(&r);
    let none = bridge
        .call("work.proof", json!({"itemId": id}))
        .unwrap_err();
    assert!(none.message.contains("no proof"), "{}", none.message);
    let dir = keep_proof(&r, &id);
    let reply = bridge.call("work.proof", json!({"itemId": id})).unwrap();
    assert_eq!(reply["proof"]["review"]["verdict"], "merge");
    assert_eq!(reply["proof"]["checks"][0]["kind"], "full");
    assert_eq!(reply["proof"]["scope"]["files"], 3);
    let missing = bridge.call("work.proof", json!({})).unwrap_err();
    assert!(missing.message.contains("itemId"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn two_kept_proofs_with_the_same_item_id_get_separate_folders() {
    let a = rig("phone-proof-a", true);
    let b = rig("phone-proof-b", true);
    let id = proposed(&a);
    assert_eq!(id, proposed(&b));
    let dir_a = keep_proof(&a, &id);
    let dir_b = keep_proof(&b, &id);
    assert_ne!(dir_a, dir_b);
    let _ = std::fs::remove_dir_all(&dir_b);
    let reply = phone(&a).call("work.proof", json!({"itemId": id})).unwrap();
    assert_eq!(reply["proof"]["review"]["verdict"], "merge");
    let _ = std::fs::remove_dir_all(dir_a);
}

#[test]
fn the_bots_state_carries_the_earliest_park_time() {
    let rows = vec![
        json!({"id": "a", "shown": "parked", "untilMs": 900}),
        json!({"id": "b", "shown": "parked", "untilMs": 400}),
        json!({"id": "c", "shown": "building", "untilMs": 100}),
        json!({"id": "d", "shown": "parked"}),
    ];
    assert_eq!(parked_until(&rows), Some(400));
    assert_eq!(parked_until(&[json!({"id": "x", "shown": "queued"})]), None);
}
