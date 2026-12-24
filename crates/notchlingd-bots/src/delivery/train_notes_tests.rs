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
use notchling_engine::inbox::{ActionId, Kind};
use notchling_local_api::ops;
use notchling_work::delivery::train::history::{self, Kind as Logged};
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
fn a_landing_records_the_changed_lines_of_its_pull_requests() {
    let rig = rig("notes-lines", vec![pull(1), pull(2)], 3);
    rig.host.with(|s| {
        s.lines.insert(1, 40);
        s.lines.insert(2, 2);
    });
    rig.settle(12);
    let events = history::load(rig.tmp.path(), Some("octo/hello")).expect("load");
    let landed = events.iter().find(|e| e.kind == Logged::Landed).unwrap();
    let expected: u64 = landed
        .prs
        .iter()
        .map(|n| if *n == 1 { 40 } else { 2 })
        .sum();
    assert!(expected > 0);
    assert_eq!(landed.lines, expected);
}

#[test]
fn a_landing_a_person_approved_is_not_unattended_and_arms_no_revert() {
    let rig = rig("notes-person", vec![pull(1), pull(2)], 3);
    rig.host
        .with(|s| s.persons = Some([1, 2].into_iter().collect()));
    rig.settle(12);
    let events = history::load(rig.tmp.path(), Some("octo/hello")).expect("load");
    let landed = events.iter().find(|e| e.kind == Logged::Landed).unwrap();
    assert!(!landed.unattended);
    let ready =
        notchling_work::delivery::revert::ready(rig.tmp.path(), "octo/hello").expect("ready");
    assert!(ready.is_empty(), "{ready:?}");
}

#[test]
fn a_landing_no_person_approved_is_unattended_and_arms_a_revert() {
    let rig = rig("notes-unattended", vec![pull(1), pull(2)], 3);
    rig.host.with(|s| s.persons = Some(Default::default()));
    rig.settle(12);
    let events = history::load(rig.tmp.path(), Some("octo/hello")).expect("load");
    let landed = events.iter().find(|e| e.kind == Logged::Landed).unwrap();
    assert!(landed.unattended);
    let ready =
        notchling_work::delivery::revert::ready(rig.tmp.path(), "octo/hello").expect("ready");
    assert_eq!(ready.len(), 1, "{ready:?}");
}

#[test]
fn a_landing_arms_a_revert_record_for_the_landed_commit() {
    let rig = rig("notes-revert", vec![pull(1), pull(2)], 3);
    rig.settle(12);
    let events = history::load(rig.tmp.path(), Some("octo/hello")).expect("load");
    let landed = events.iter().find(|e| e.kind == Logged::Landed).unwrap();
    let ready =
        notchling_work::delivery::revert::ready(rig.tmp.path(), "octo/hello").expect("ready");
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

struct PerPull {
    verified: Vec<u64>,
    beta: Option<bool>,
}

impl crate::delivery_facts::Stores for PerPull {
    fn now(&self) -> u64 {
        0
    }
    fn records(&self) -> Vec<notchling_engine::delegate::record::Delegation> {
        Vec::new()
    }
    fn events(&self, _: &str) -> Option<Vec<notchling_work::delivery::train::history::Event>> {
        Some(Vec::new())
    }
    fn reverts_armed(
        &self,
        _: &str,
        _: &notchling_work::delivery::config::Config,
        _: &[notchling_work::delivery::train::history::Event],
    ) -> bool {
        false
    }
    fn beta_ahead(&self, _feed: &str) -> Option<bool> {
        self.beta
    }
    fn issues_verified(
        &self,
        _: &notchling_work::github::Repo,
        pull: u64,
        _: &notchling_work::delivery::config::Config,
    ) -> bool {
        self.verified.contains(&pull)
    }
}

#[test]
fn verified_issue_and_beta_first_are_checked_per_pull_request_not_by_the_stores_being_there() {
    use notchling_work::delivery::shadow::Need;
    let ok = rig("merge-per-pull-ok", vec![pull(1), pull(2)], 3);
    ok.train.link_stores(Arc::new(PerPull {
        verified: vec![1, 2],
        beta: Some(true),
    }));
    let (_, missing) = ok.train.merge_state("octo/hello").expect("state");
    assert!(!missing.contains(&Need::VerifiedIssue), "{missing:?}");
    assert!(!missing.contains(&Need::BetaFirst), "{missing:?}");

    let bad = rig("merge-per-pull-bad", vec![pull(1), pull(2)], 3);
    bad.train.link_stores(Arc::new(PerPull {
        verified: vec![1],
        beta: Some(false),
    }));
    let (_, missing) = bad.train.merge_state("octo/hello").expect("state");
    assert!(missing.contains(&Need::VerifiedIssue), "{missing:?}");
    assert!(missing.contains(&Need::BetaFirst), "{missing:?}");

    let unreadable = rig("merge-per-pull-feed", vec![pull(1)], 3);
    unreadable.train.link_stores(Arc::new(PerPull {
        verified: vec![1],
        beta: None,
    }));
    let (_, missing) = unreadable.train.merge_state("octo/hello").expect("state");
    assert!(!missing.contains(&Need::VerifiedIssue), "{missing:?}");
    assert!(missing.contains(&Need::BetaFirst), "{missing:?}");
}

#[test]
fn a_broken_main_and_a_taken_back_landing_each_have_a_notice_of_their_own() {
    let of = |lowered| {
        super::notes::broken_item(
            "octo/hello",
            "main failed guard after #3 landed",
            lowered,
            1_000,
        )
    };
    let broken = of(false);
    assert_eq!(broken.title, "The train is held in octo/hello");
    let says =
        "main failed guard after #3 landed. The train takes it back and then goes on by itself.";
    assert_eq!(broken.detail, says);
    assert_eq!(broken.expires_ms, None);
    assert_eq!(
        of(true).detail,
        format!("{says} Autonomy went down one level: raise it again in Settings > Autonomy.")
    );
    let reverted = super::notes::reverted_item("octo/hello", 9, &[3, 4], "0123456789", 1_000);
    assert_eq!(
        reverted.title,
        "The train took a landing back in octo/hello"
    );
    assert_eq!(
        reverted.detail,
        "Taken back by #9: #3, #4. Now on main at 0123456."
    );
}
