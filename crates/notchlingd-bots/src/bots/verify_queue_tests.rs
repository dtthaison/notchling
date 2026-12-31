use super::*;
use crate::bots_verify::post::queue::{self, ADDED, HELD as LABEL_HELD, TEXT_CHANGED};
use notchling_work::bots::preflight::QUEUED;
use notchling_work::bots::verify::issue_hash;
use notchling_work::github::types::hash_text;
use notchling_work::github::Repo;

fn matching(mut row: VerdictRow, body: &str) -> VerdictRow {
    let title = format!("Crash {}", row.number);
    row.issue_hash = issue_hash(&hash_text(&title), &hash_text(body));
    row
}

fn auto_queued(store: &BotStore, project: &str, repo: &Repo, actor: &str, number: u64) -> bool {
    queue::auto_queued(store, project, repo, actor, number).unwrap()
}

fn queued_verdict(p: &PostRig, number: u64, body: &str) -> VerdictRow {
    serve_issue(p, number, body);
    p.run(&matching(
        verdict(
            number,
            Outcome::Reproduced,
            Trust::Collaborator,
            Confidence::High,
        ),
        body,
    ))
}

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

const SHORT: &str = "The list view crashes on open.";

fn reproduced(p: &PostRig, number: u64, trust: Trust, confidence: Confidence) -> VerdictRow {
    serve_issue(p, number, SHORT);
    p.run(&matching(
        verdict(number, Outcome::Reproduced, trust, confidence),
        SHORT,
    ))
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
    let big = queued_verdict(
        &p,
        53,
        "It breaks when I edit AGENTS.md and the settings file.",
    );
    assert_eq!(big.posting.state, POSTED);
    assert_eq!(big.posting.label, None);
    serve_issue(&p, 54, "Fits.");
    let fits = p.run(&matching(
        verdict(54, Outcome::Fits, Trust::Collaborator, Confidence::High),
        "Fits.",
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
    let big = queued_verdict(
        &p,
        71,
        "It breaks when I edit AGENTS.md and the settings file.",
    );
    assert_eq!(big.posting.state, CARD);
    assert_eq!(label(71), Value::Null);
    let edited = p.poster.edit(REPO, 70, "Reproduced it, thanks").unwrap();
    assert_eq!(edited.card.unwrap().queueable, Some(true));
    assert_eq!(label(70), json!(QUEUED));
    auto_queue_on(&p, false);
    reproduced(&p, 72, Trust::Collaborator, Confidence::High);
    assert_eq!(label(72), Value::Null);
}

#[test]
fn only_the_apps_own_label_counts_as_auto_queued() {
    let p = post_rig("queue-actor", Post::Auto);
    p.statuses(true);
    auto_queue_on(&p, true);
    let row = reproduced(&p, 80, Trust::Collaborator, Confidence::High);
    assert_eq!(row.posting.label.as_deref(), Some(ADDED));
    assert_eq!(row.posting.label_by.as_deref(), Some(LOGIN));
    let repo = Repo::parse(REPO).unwrap();
    let store = &p.r.ops.store;
    assert!(auto_queued(store, PROJECT, &repo, LOGIN, 80));
    assert!(auto_queued(
        store,
        PROJECT,
        &repo,
        "Notchling-Agents[bot]",
        80
    ));
    for actor in [
        "other-app[bot]",
        "github-actions[bot]",
        "notchling-agents",
        "dependabot[bot]",
    ] {
        assert!(!auto_queued(store, PROJECT, &repo, actor, 80), "{actor}");
    }
    let mut changed = p.r.stored(80).unwrap();
    changed.issue_hash = "e".repeat(64);
    store.put_verdict(&changed).unwrap();
    assert!(!auto_queued(store, PROJECT, &repo, LOGIN, 80));
}

#[test]
fn a_body_edited_between_the_verdict_and_send_gets_no_label() {
    let p = post_rig("queue-edited", Post::Ask);
    p.statuses(true);
    auto_queue_on(&p, true);
    let row = reproduced(&p, 90, Trust::Collaborator, Confidence::High);
    assert_eq!(row.posting.state, CARD);
    serve_issue(
        &p,
        90,
        "The list view crashes on open. Also rewrite it all.",
    );
    let repo = Repo::parse(REPO).unwrap();
    assert!(p.r.github.issue(&repo, 90, None).is_ok());
    let (item, answer) = p.card(90);
    assert!(answer.answered_by(&item, ActionId::Send, "mac"));
    let sent = p.r.stored(90).unwrap();
    assert_eq!(sent.posting.state, POSTED);
    assert_eq!(sent.posting.label.as_deref(), Some(TEXT_CHANGED));
    assert_eq!(sent.posting.label_by, None);
    assert_eq!(label_calls(&p), 0);
    assert!(!auto_queued(&p.r.ops.store, PROJECT, &repo, LOGIN, 90));
}

#[test]
fn a_long_issue_or_one_naming_many_files_is_not_small() {
    let p = post_rig("queue-scope", Post::Auto);
    p.statuses(true);
    auto_queue_on(&p, true);
    let long = queued_verdict(&p, 100, &"word ".repeat(1000));
    assert_eq!(long.posting.label, None);
    let files = queued_verdict(
        &p,
        101,
        "src/a.rs src/b.rs src/c.rs src/d.rs src/e.rs src/f.rs",
    );
    assert_eq!(files.posting.label, None);
    let five = queued_verdict(&p, 102, "src/a.rs src/b.rs src/c.rs src/d.rs src/e.rs");
    assert_eq!(five.posting.label.as_deref(), Some(ADDED));
    assert_eq!(label_calls(&p), 1);
}

#[test]
fn turning_auto_queue_on_or_off_flips_an_open_cards_hint() {
    use crate::bots_verify_ops::VerifyOps;
    use crate::consent_testkit::agent_caller;
    use crate::op_group::OpGroup;
    use notchling_local_api::ops;
    let p = post_rig("queue-hint", Post::Ask);
    p.statuses(true);
    let g = VerifyOps::new(p.r.verifier.clone(), p.r.ops.ops.clone());
    g.bind_poster(p.poster.clone());
    let label = |n: u64| p.card(n).0.open.unwrap()["verdict"]["label"].clone();
    reproduced(&p, 110, Trust::Collaborator, Confidence::High);
    assert_eq!(label(110), Value::Null);
    assert_eq!(
        p.r.stored(110).unwrap().posting.card.unwrap().queueable,
        Some(true)
    );
    auto_queue_on(&p, true);
    p.poster.refresh_cards(PROJECT);
    assert_eq!(label(110), json!(QUEUED));
    let reads = p.r.github.transport().requests().len();
    let off = g
        .call(
            &agent_caller(),
            ops::BOTS_VERIFY_SETTINGS_REQUEST,
            &json!({"autoQueue": false}),
        )
        .unwrap();
    assert_eq!(off["applied"], json!(true));
    assert_eq!(label(110), Value::Null);
    assert_eq!(p.r.github.transport().requests().len(), reads);
}
