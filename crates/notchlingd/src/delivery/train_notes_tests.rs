use crate::acting_ops_tests::FakeRoom;
use crate::consent_testkit::app_caller;
use crate::delivery_train::notes::{
    ejected_item, held_item, landed_item, resumer, TrainNotes, ID_PREFIX, KEEP_MS,
};
use crate::delivery_train::ops::DeliveryTrainOps;
use crate::delivery_train::rig_tests::{landing_rig as rig, pull};
use crate::delivery_train::Notices;
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::delivery::train::history::{self, Kind as Logged};
use notchling_engine::inbox::{ActionId, Kind};
use notchling_local_api::ops;
use serde_json::json;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Seen(Mutex<Vec<String>>);

impl Notices for Seen {
    fn landed(&self, project: &str, prs: &[u64], sha: &str) {
        self.0
            .lock()
            .unwrap()
            .push(format!("landed {project} {prs:?} {sha}"));
    }

    fn ejected(&self, project: &str, pr: u64, reason: &str) {
        self.0
            .lock()
            .unwrap()
            .push(format!("ejected {project} #{pr} {reason}"));
    }

    fn held(&self, project: &str, reason: &str) {
        self.0
            .lock()
            .unwrap()
            .push(format!("held {project} {reason}"));
    }
}

#[test]
fn a_landed_notice_names_the_pull_requests_and_the_short_sha_and_closes_with_done() {
    let item = landed_item("octo/hello", &[3, 4], "0123456789abcdef", 1_000);
    assert_eq!(item.kind, Kind::Notice);
    assert!(item
        .id
        .starts_with(&format!("{ID_PREFIX}landed:octo/hello:")));
    assert_eq!(item.title, "The train landed 2 pull requests in octo/hello");
    assert_eq!(item.detail, "Now on main at 0123456: #3, #4.");
    assert_eq!(item.expires_ms, Some(1_000 + KEEP_MS));
    let actions: Vec<_> = item.actions.iter().map(|a| a.id).collect();
    assert_eq!(actions, vec![ActionId::Done]);
}

#[test]
fn an_ejected_notice_carries_the_reason_as_it_is() {
    let item = ejected_item("octo/hello", 7, "main moved under it", 1_000);
    assert_eq!(item.title, "The train sent #7 back in octo/hello");
    assert_eq!(item.detail, "main moved under it");
    assert_ne!(item.id, ejected_item("octo/hello", 7, "x", 1_001).id);
}

#[test]
fn a_held_notice_stays_until_resumed_and_only_the_mac_resumes() {
    let item = held_item("octo/hello", "three builds failed in a row", 1_000);
    assert_eq!(item.expires_ms, None);
    assert_eq!(item.actions.len(), 1);
    assert_eq!(item.actions[0].id, ActionId::Continue);
    assert!(item.actions[0].primary);
    assert_eq!(
        item.detail,
        "three builds failed in a row. It stays held until you resume it."
    );

    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let tmp = TempDir::new("train-notes-held");
    let inbox = InboxOps::new(tmp.path("inbox"), Arc::new(FakeRoom::default()));
    let log = seen.clone();
    let notes = TrainNotes::new(
        inbox.clone(),
        Arc::new(move |project: &str| {
            log.lock().unwrap().push(project.to_string());
            true
        }),
        Arc::new(|| 5_000),
    );
    notes.held("octo/hello", "three builds failed in a row");
    assert!(seen.lock().unwrap().is_empty());
    let id = inbox.items()[0].id.clone();
    let answered = inbox
        .call(
            &app_caller(),
            ops::INBOX_ANSWER,
            &json!({"id": id, "action": "continue"}),
        )
        .expect("answer");
    assert_eq!(answered["answered"], true, "{answered}");
    assert_eq!(*seen.lock().unwrap(), vec!["octo/hello".to_string()]);
}

#[test]
fn a_landing_and_a_send_back_are_logged_and_told() {
    let rig = rig("notes-log", vec![pull(1), pull(2)], 3);
    let seen = Arc::new(Seen::default());
    rig.train.set_notices(seen.clone());
    rig.host.with(|s| s.conflicts.insert(1));
    rig.settle(12);
    let told = seen.0.lock().unwrap().clone();
    assert!(
        told.iter()
            .any(|line| line.starts_with("ejected octo/hello #1 ")),
        "{told:?}"
    );
    assert!(
        told.iter()
            .any(|line| line.starts_with("landed octo/hello [2] ")),
        "{told:?}"
    );
    let events = history::load(rig.tmp.path(), Some("octo/hello")).expect("load");
    let kinds: Vec<Logged> = events.iter().map(|e| e.kind).collect();
    assert!(kinds.contains(&Logged::Ejected), "{kinds:?}");
    assert!(kinds.contains(&Logged::Landed), "{kinds:?}");
    let landed = events.iter().find(|e| e.kind == Logged::Landed).unwrap();
    assert_eq!(landed.prs, vec![2]);
    assert!(landed.sha.is_some());
}

#[test]
fn a_landing_arms_a_revert_record_for_the_landed_commit() {
    let rig = rig("notes-revert", vec![pull(1), pull(2)], 3);
    rig.settle(12);
    let events = history::load(rig.tmp.path(), Some("octo/hello")).expect("load");
    let landed = events.iter().find(|e| e.kind == Logged::Landed).unwrap();
    let ready =
        notchling_engine::delivery::revert::ready(rig.tmp.path(), "octo/hello").expect("ready");
    assert_eq!(ready.len(), 1, "{ready:?}");
    assert_eq!(Some(ready[0].sha.clone()), landed.sha);
    assert_eq!(ready[0].prs, landed.prs);
}

#[test]
fn the_log_op_lists_newest_first_with_a_summary_and_honours_the_limit() {
    let rig = rig("notes-op", vec![pull(1), pull(2)], 3);
    rig.host.with(|s| s.conflicts.insert(1));
    rig.settle(12);
    let ops = DeliveryTrainOps::new(rig.train.clone());
    let all = ops.log(&json!({})).expect("log");
    let events = all["events"].as_array().unwrap();
    assert!(events.len() >= 2, "{all}");
    let times: Vec<u64> = events.iter().map(|e| e["at"].as_u64().unwrap()).collect();
    let mut sorted = times.clone();
    sorted.sort_by(|a, b| b.cmp(a));
    assert_eq!(times, sorted);
    assert_eq!(all["metrics"]["last7"]["prs"], 1);
    assert_eq!(all["metrics"]["last7"]["ejected"], 1);
    assert!(all.get("hint").is_none());
    let one = ops.log(&json!({"limit": 1})).expect("log");
    assert_eq!(one["events"].as_array().unwrap().len(), 1);
    let bad = ops.log(&json!({"limit": 0})).expect_err("zero");
    assert_eq!(bad.data.as_ref().unwrap()["reason"], "bad_value");
    let none = ops.log(&json!({"project": "octo/other"})).expect("log");
    assert_eq!(none["events"], json!([]));
    assert!(none["hint"].is_string());
}

#[test]
fn resuming_from_the_notice_clears_the_hold_and_is_logged() {
    let rig = rig("notes-resume", vec![pull(1)], 3);
    let ops = DeliveryTrainOps::new(rig.train.clone());
    ops.hold(&json!({"project": "octo/hello", "reason": "checking"}))
        .expect("hold");
    let lift = resumer(ops.clone());
    assert!(lift("octo/hello"));
    let state = ops.state_of(&rig.repo()).expect("state");
    assert!(state.holds.project.is_none());
    let kinds: Vec<Logged> = history::load(rig.tmp.path(), None)
        .unwrap()
        .iter()
        .map(|e| e.kind)
        .collect();
    assert_eq!(kinds, vec![Logged::Held, Logged::Resumed]);
}
