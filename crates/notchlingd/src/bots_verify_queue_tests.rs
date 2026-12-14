use super::*;
use crate::bots_verify::post::queue::{auto_queued, ADDED, HELD as LABEL_HELD};
use notchling_engine::bots::preflight::QUEUED;
use notchling_engine::github::Repo;

fn serve_issue(p: &PostRig, number: u64, body: &str) {
    let issue = json!({
        "number": number,
        "state": "open",
        "title": format!("Crash {number}"),
        "body": body,
        "updated_at": "2026-12-01T10:00:00Z",
        "author_association": "MEMBER",
        "user": {"login": "someone"},
        "labels": [],
    });
    p.r.github.transport().ok(
        &format!("repos/octo/hello/issues/{number}"),
        &issue.to_string(),
        None,
    );
}

fn auto_queue_on(p: &PostRig, on: bool) {
    let mut settings = p.r.ops.store.verify_settings(PROJECT).unwrap();
    settings.auto_queue = on;
    p.r.ops
        .store
        .put_verify_settings(PROJECT, &settings)
        .unwrap();
}

fn label_calls(p: &PostRig) -> usize {
    p.write
        .calls()
        .iter()
        .filter(|(method, path)| method == "POST" && path.ends_with("/labels"))
        .count()
}

fn reproduced(p: &PostRig, number: u64, trust: Trust, confidence: Confidence) -> VerdictRow {
    serve_issue(p, number, "The list view crashes on open.");
    p.run(&verdict(number, Outcome::Reproduced, trust, confidence))
}

#[test]
fn with_auto_queue_off_no_label_call_is_ever_made() {
    let p = post_rig("queue-off", Post::Auto);
    p.statuses(true);
    for n in 40..45 {
        let row = reproduced(&p, n, Trust::Collaborator, Confidence::High);
        assert_eq!(row.posting.state, POSTED, "{n}");
        assert_eq!(row.posting.label, None);
    }
    assert_eq!(label_calls(&p), 0);
    assert!(p.write.labels(40).is_empty());
    let repo = Repo::parse(REPO).unwrap();
    assert!(!auto_queued(&p.r.ops.store, PROJECT, &repo, LOGIN, 40));
}

#[test]
fn auto_queue_labels_only_a_collaborators_confident_small_reproduction() {
    let p = post_rig("queue-on", Post::Auto);
    p.statuses(true);
    auto_queue_on(&p, true);
    let row = reproduced(&p, 50, Trust::Collaborator, Confidence::High);
    assert_eq!(row.posting.state, POSTED);
    assert_eq!(row.posting.label.as_deref(), Some(ADDED));
    assert_eq!(p.write.labels(50), [QUEUED]);
    assert!(*lock(&p.spy.ledger_before_write).last().unwrap());
    let low = reproduced(&p, 51, Trust::Collaborator, Confidence::Low);
    assert_eq!(low.posting.state, CARD);
    let stranger = reproduced(&p, 52, Trust::Stranger, Confidence::High);
    assert_eq!(stranger.posting.state, CARD);
    let (item, answer) = p.card(52);
    assert!(answer.answered_by(&item, ActionId::Send, "mac"));
    assert_eq!(p.r.stored(52).unwrap().posting.label, None);
    serve_issue(
        &p,
        53,
        "It breaks when I edit AGENTS.md and the settings file.",
    );
    let big = p.run(&verdict(
        53,
        Outcome::Reproduced,
        Trust::Collaborator,
        Confidence::High,
    ));
    assert_eq!(big.posting.state, POSTED);
    assert_eq!(big.posting.label, None);
    serve_issue(&p, 54, "Fits.");
    let fits = p.run(&verdict(
        54,
        Outcome::Fits,
        Trust::Collaborator,
        Confidence::High,
    ));
    assert_eq!(fits.posting.state, POSTED);
    assert_eq!(fits.posting.label, None);
    assert_eq!(label_calls(&p), 1);
    let repo = Repo::parse(REPO).unwrap();
    assert!(auto_queued(&p.r.ops.store, PROJECT, &repo, LOGIN, 50));
    assert!(!auto_queued(&p.r.ops.store, PROJECT, &repo, "someone", 50));
    assert!(!auto_queued(&p.r.ops.store, PROJECT, &repo, LOGIN, 53));
    auto_queue_on(&p, false);
    assert!(!auto_queued(&p.r.ops.store, PROJECT, &repo, LOGIN, 50));
}

#[test]
fn the_fourth_auto_queue_label_of_a_day_is_held_with_one_notice() {
    let p = post_rig("queue-cap", Post::Auto);
    p.statuses(true);
    auto_queue_on(&p, true);
    for n in 60..63 {
        let row = reproduced(&p, n, Trust::Collaborator, Confidence::High);
        assert_eq!(row.posting.label.as_deref(), Some(ADDED), "{n}");
    }
    for n in 63..65 {
        let row = reproduced(&p, n, Trust::Collaborator, Confidence::High);
        assert_eq!(row.posting.state, POSTED);
        assert_eq!(row.posting.label.as_deref(), Some(LABEL_HELD), "{n}");
        assert!(p.write.labels(n).is_empty());
    }
    assert_eq!(label_calls(&p), 3);
    let mut notices: Vec<String> = p
        .notices()
        .into_iter()
        .filter(|id| id.contains(":labels:"))
        .collect();
    notices.dedup();
    assert_eq!(notices.len(), 1);
}

#[test]
fn a_card_names_the_queue_label_only_when_send_would_add_it() {
    let p = post_rig("queue-card", Post::Ask);
    p.statuses(true);
    auto_queue_on(&p, true);
    let label = |n: u64| p.card(n).0.open.unwrap()["verdict"]["label"].clone();
    let small = reproduced(&p, 70, Trust::Collaborator, Confidence::High);
    assert_eq!(small.posting.state, CARD);
    assert_eq!(label(70), json!(QUEUED));
    serve_issue(
        &p,
        71,
        "It breaks when I edit AGENTS.md and the settings file.",
    );
    let big = p.run(&verdict(
        71,
        Outcome::Reproduced,
        Trust::Collaborator,
        Confidence::High,
    ));
    assert_eq!(big.posting.state, CARD);
    assert_eq!(label(71), Value::Null);
    let edited = p.poster.edit(REPO, 70, "Reproduced it, thanks").unwrap();
    assert_eq!(edited.card.unwrap().queue_label.as_deref(), Some(QUEUED));
    assert_eq!(label(70), json!(QUEUED));
    auto_queue_on(&p, false);
    reproduced(&p, 72, Trust::Collaborator, Confidence::High);
    assert_eq!(label(72), Value::Null);
}
