use super::{record_key, stuck_item, DelegateEscalate, CARD_PREFIX};
use crate::acting_ops_tests::FakeRoom;
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::delegate::options::{Options, Tool};
use notchling_engine::delegate::outcome::RoundNote;
use notchling_engine::delegate::record::{self, Delegation, KeptReview};
use notchling_local_api::{ops, ApiError, Caller, ClientKind, ErrorCode, Tier};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

fn rig(tag: &str) -> (DelegateEscalate, Arc<InboxOps>, TempDir) {
    let tmp = TempDir::new(tag);
    let inbox = InboxOps::new(tmp.path("inbox"), Arc::new(FakeRoom::default()));
    let group = DelegateEscalate::new(inbox.clone(), tmp.path("records"));
    (group, inbox, tmp)
}

fn call(group: &DelegateEscalate, op: &str, args: Value) -> Result<Value, ApiError> {
    group.call(
        &Caller {
            tier: Tier::Agent,
            client: ClientKind::Cli,
            peer: None,
            pid: None,
        },
        op,
        &args,
    )
}

fn kept(session: &str, review: KeptReview, tmp: &TempDir) {
    let options = Options {
        tool: Tool::Codex,
        prompt: "Fix it".into(),
        model: Some("gpt-6-astra".into()),
        effort: Some("high".into()),
        folder: "/work".into(),
        out: None,
        write: true,
        map: false,
        session: None,
        timeout: Duration::from_secs(60),
        commands: Vec::new(),
    };
    let mut r = Delegation::new("parent", "/work", &options, 10.0, 7);
    r.session = Some(session.into());
    r.ended = Some(20.0);
    r.outcome = Some(record::End::Failed);
    r.review = Some(review);
    std::fs::create_dir_all(tmp.path("records")).unwrap();
    record::write(&tmp.path("records"), &r).unwrap();
}

fn stuck() -> KeptReview {
    KeptReview {
        by: Some("gemini-4-carbon".into()),
        findings: "src/a.rs fails".into(),
        rounds: 3,
        exhausted: true,
        escalated_to: Some("gpt-6-terra".into()),
        needs_person: true,
        approved: false,
        log: vec![
            RoundNote {
                round: 1,
                kind: "checks".into(),
                summary: "tests failed".into(),
            },
            RoundNote {
                round: 4,
                kind: "escalation".into(),
                summary: "gpt-6-terra".into(),
            },
        ],
    }
}

#[test]
fn escalate_is_an_agent_acting_op_and_status_an_agent_read() {
    let (group, _, _tmp) = rig("esc-spec");
    let act = group.spec(ops::DELEGATE_ESCALATE).unwrap();
    assert_eq!(act.tier, Tier::Agent);
    assert!(act.acts);
    let read = group.spec(ops::DELEGATE_STATUS).unwrap();
    assert_eq!(read.tier, Tier::Agent);
    assert!(!read.acts);
    assert!(group.spec(ops::DELEGATE_FOLLOWUP).is_none());
}

#[test]
fn a_job_that_needs_a_person_raises_one_inbox_card_with_a_done_action() {
    let (group, inbox, tmp) = rig("esc-card");
    kept("s-stuck", stuck(), &tmp);
    let args = json!({
        "folder": "/work",
        "rounds": 3,
        "findings": "src/a.rs fails",
        "escalatedTo": "gpt-6-terra",
        "needsPerson": true,
    });
    let reply = call(&group, ops::DELEGATE_ESCALATE, args.clone()).unwrap();
    assert_eq!(reply["raised"], true);
    let items = inbox.items();
    assert_eq!(items.len(), 1);
    assert!(items[0].id.starts_with(CARD_PREFIX));
    assert_eq!(reply["card"], items[0].id.as_str());
    assert!(items[0].detail.contains("/work"), "{}", items[0].detail);
    assert!(
        items[0].detail.contains("src/a.rs fails"),
        "{}",
        items[0].detail
    );
    assert_eq!(items[0].actions.len(), 1);
    call(&group, ops::DELEGATE_ESCALATE, args).unwrap();
    assert_eq!(inbox.items().len(), 1, "the same job raises its card once");
}

#[test]
fn an_escalation_that_a_stronger_model_may_fix_raises_no_card() {
    let (group, inbox, _tmp) = rig("esc-quiet");
    let reply = call(
        &group,
        ops::DELEGATE_ESCALATE,
        json!({"folder": "/work", "rounds": 3, "escalatedTo": "gpt-6-terra"}),
    )
    .unwrap();
    assert_eq!(reply["raised"], false);
    assert_eq!(reply["escalatedTo"], "gpt-6-terra");
    assert!(inbox.items().is_empty());
}

#[test]
fn escalate_needs_a_folder_and_something_escalated() {
    let (group, _, _tmp) = rig("esc-bad");
    for args in [
        json!({"needsPerson": true}),
        json!({"folder": "/work"}),
        json!({"folder": "/work", "findings": 4, "needsPerson": true}),
    ] {
        let err = call(&group, ops::DELEGATE_ESCALATE, args).unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest);
    }
}

#[test]
fn the_card_id_is_a_stable_hash_of_the_record() {
    let a = stuck_item("one", "/work", 3, "x", 1);
    let b = stuck_item("two", "/work", 3, "x", 1);
    assert_ne!(a.id, b.id);
    assert_eq!(a.id, stuck_item("one", "/work", 9, "y", 9).id);
    assert_eq!(a.id, "delegate-stuck:7692c3ad3540bb80");
}

#[test]
fn no_card_is_raised_without_a_record_that_needs_a_person() {
    let (group, inbox, tmp) = rig("esc-none");
    let args = json!({"folder": "/work", "rounds": 3, "needsPerson": true});
    let reply = call(&group, ops::DELEGATE_ESCALATE, args.clone()).unwrap();
    assert_eq!(reply["raised"], false);
    kept(
        "s-fine",
        KeptReview {
            rounds: 1,
            ..KeptReview::default()
        },
        &tmp,
    );
    let reply = call(&group, ops::DELEGATE_ESCALATE, args).unwrap();
    assert_eq!(reply["raised"], false);
    assert!(inbox.items().is_empty());
}

#[test]
fn two_records_in_one_folder_raise_two_cards_and_one_record_raises_one() {
    let (group, inbox, tmp) = rig("esc-two");
    kept("s-one", stuck(), &tmp);
    let args = json!({"folder": "/work", "needsPerson": true});
    call(&group, ops::DELEGATE_ESCALATE, args.clone()).unwrap();
    let again = call(&group, ops::DELEGATE_ESCALATE, args.clone()).unwrap();
    assert_eq!(again["raised"], false);
    assert_eq!(inbox.items().len(), 1);
    let first = record::read_all(&tmp.path("records"));
    assert_eq!(first.len(), 1);
    let _ = record_key(&first[0]);
}

#[test]
fn status_shows_the_review_log_the_stronger_model_and_that_a_person_is_needed() {
    let (group, _, tmp) = rig("esc-status");
    kept("s-stuck", stuck(), &tmp);
    let reply = call(&group, ops::DELEGATE_STATUS, json!({})).unwrap();
    let jobs = reply["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0]["session"], "s-stuck");
    assert_eq!(jobs[0]["state"], "failed");
    let review = &jobs[0]["review"];
    assert_eq!(review["escalatedTo"], "gpt-6-terra");
    assert_eq!(review["needsPerson"], true);
    assert_eq!(review["log"][0]["kind"], "checks");
    assert_eq!(review["log"][1]["kind"], "escalation");
}

#[test]
fn status_can_pick_one_job_or_only_those_that_need_a_person() {
    let (group, _, tmp) = rig("esc-pick");
    kept("s-stuck", stuck(), &tmp);
    kept(
        "s-fine",
        KeptReview {
            findings: String::new(),
            rounds: 1,
            ..KeptReview::default()
        },
        &tmp,
    );
    let all = call(&group, ops::DELEGATE_STATUS, json!({})).unwrap();
    assert_eq!(all["jobs"].as_array().unwrap().len(), 2);
    let one = call(&group, ops::DELEGATE_STATUS, json!({"job": "s-fine"})).unwrap();
    assert_eq!(one["jobs"].as_array().unwrap().len(), 1);
    let people = call(&group, ops::DELEGATE_STATUS, json!({"needsPerson": true})).unwrap();
    let jobs = people["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0]["session"], "s-stuck");
}

#[test]
fn status_lists_a_job_waiting_for_disk_with_the_free_and_needed_gb() {
    use crate::disk::queue::{post, Blocker, Waiting, STATE};
    let (group, _inbox, tmp) = rig("status-waiting-disk");
    let data = tmp.path("records").parent().unwrap().to_path_buf();
    let blocker = Blocker::Space {
        free_gb: 12,
        need_gb: 40,
    };
    assert!(post(
        &data,
        &Waiting::of(std::process::id(), "codex", "/work", &blocker)
    ));
    let all = call(&group, ops::DELEGATE_STATUS, json!({})).unwrap();
    let jobs = all["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0]["state"], STATE);
    assert_eq!(jobs[0]["freeGb"], 12);
    assert_eq!(jobs[0]["needGb"], 40);
    assert_eq!(jobs[0]["folder"], "/work");
    assert!(jobs[0]["description"].as_str().unwrap().contains("12 GB"));
    let one = call(&group, ops::DELEGATE_STATUS, json!({"job": "abc"})).unwrap();
    assert!(one["jobs"].as_array().unwrap().is_empty());
    let person = call(&group, ops::DELEGATE_STATUS, json!({"needsPerson": true})).unwrap();
    assert!(person["jobs"].as_array().unwrap().is_empty());
}

#[test]
fn records_are_parsed_once_and_a_new_one_is_seen_at_once() {
    let (group, _, tmp) = rig("escalate-cache");
    let folder = tmp.path("records");
    let parsed = || {
        let cache = notchling_engine::delegate::record_cache::shared();
        let cache = cache.lock().unwrap();
        cache.parsed_in(&folder)
    };
    let listed = || {
        let reply = call(&group, ops::DELEGATE_STATUS, json!({})).unwrap();
        reply["jobs"].as_array().map(Vec::len)
    };
    kept("j-1", stuck(), &tmp);
    assert_eq!(listed(), Some(1));
    assert_eq!(listed(), Some(1));
    let worked_in = record::read_all(&folder).remove(0).folder.unwrap();
    assert!(group.stuck_record(&worked_in).is_some());
    assert_eq!(parsed(), 1);

    kept("j-2", stuck(), &tmp);
    assert_eq!(listed(), Some(2));
    assert_eq!(parsed(), 2);
}
