use super::*;
use std::sync::atomic::AtomicBool;

fn issue(state: &str, status: Option<(&str, &str)>) -> String {
    let status = status.map(|(name, key)| json!({"name": name, "category": {"key": key}}));
    json!({"data": {"repository": {
        "issue": {"id": "I_1", "state": state, "status": status},
        "planningStatuses": {"nodes": [
            {"id": "S_todo", "name": "Todo", "category": {"key": "planned"}},
            {"id": "S_np", "name": "Not planned", "category": {"key": "not_planned"}},
        ]}
    }}})
    .to_string()
}

fn fits(number: u64) -> VerdictRow {
    verdict(number, Outcome::Fits, Trust::Collaborator, Confidence::High)
}

#[test]
fn with_no_leak_check_bound_nothing_is_posted() {
    let p = post_rig("review-unbound", Post::Auto);
    p.statuses(true);
    let poster = unbound_poster(
        &p.r,
        p.spy.clone(),
        p.raised.clone(),
        p.withdrawn.clone(),
        Arc::new(|| Ok(())),
    );
    let row = fits(201);
    p.no_comments(201);
    p.r.ops.store.put_verdict(&row).unwrap();
    poster.verdict(&p.r.target(), None, &row);
    let stored = p.r.stored(201).unwrap();
    assert_eq!(stored.posting.state, HELD);
    assert_eq!(stored.posting.reason.as_deref(), Some("no_leak_check"));
    assert!(p.write.calls().is_empty());
}

#[test]
fn send_with_the_switches_off_keeps_the_card_open_with_a_note() {
    let on = Arc::new(AtomicBool::new(false));
    let seen = on.clone();
    let gate: Gate = Arc::new(move || {
        if seen.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err(Failure::Refused("switch_off"))
        }
    });
    let p = post_rig_gated("review-gate", Post::Ask, gate);
    p.statuses(true);
    assert_eq!(p.run(&fits(202)).posting.state, CARD);
    let (item, answer) = p.card(202);
    assert!(!answer.answered_by(&item, ActionId::Send, "mac"));
    assert_eq!(
        answer.refusal_note().as_deref(),
        Some(t::bots::verify_not_sent_off())
    );
    assert_eq!(p.r.stored(202).unwrap().posting.state, CARD);
    assert!(p.posted().is_empty());
    on.store(true, Ordering::SeqCst);
    assert!(answer.answered_by(&item, ActionId::Send, "mac"));
    assert_eq!(answer.refusal_note(), None);
    assert_eq!(p.r.stored(202).unwrap().posting.state, POSTED);
    assert_eq!(p.posted().len(), 1);
}

#[test]
fn a_github_error_on_send_keeps_the_card_and_send_again_posts_once() {
    let p = post_rig("review-500", Post::Ask);
    p.statuses(true);
    p.run(&fits(203));
    p.write.fail_next("POST", "/issues/203/comments", 500);
    let (item, answer) = p.card(203);
    assert!(!answer.answered_by(&item, ActionId::Send, "phone"));
    assert_eq!(
        answer.refusal_note().as_deref(),
        Some(t::bots::verify_not_sent())
    );
    assert_eq!(p.r.stored(203).unwrap().posting.state, CARD);
    assert!(answer.answered_by(&item, ActionId::Send, "phone"));
    assert_eq!(p.posted().len(), 1);
}

#[test]
fn a_status_failure_after_the_comment_keeps_the_comment() {
    let p = post_rig("review-status-error", Post::Auto);
    p.r.github.transport().ok(
        "graphql",
        r#"{"data": null, "errors": [{"message": "Field 'planningStatuses' doesn't exist"}]}"#,
        None,
    );
    let row = p.run(&fits(204));
    assert_eq!(row.posting.state, POSTED, "{:?}", row.posting);
    assert!(row
        .posting
        .comment_url
        .as_deref()
        .is_some_and(|u| u.contains("issues/204#issuecomment-")));
    assert!(row
        .posting
        .reason
        .as_deref()
        .is_some_and(|r| r.starts_with("status_")));
    assert!(p.notices().is_empty());
}

#[test]
fn the_status_cap_after_the_comment_keeps_the_comment_and_tells_the_limit() {
    let p = post_rig("review-status-cap", Post::Auto);
    p.statuses(true);
    let mut settings = p.r.ops.store.verify_settings(PROJECT).unwrap();
    settings.caps.insert("status".into(), 0);
    p.r.ops
        .store
        .put_verify_settings(PROJECT, &settings)
        .unwrap();
    let row = p.run(&fits(205));
    assert_eq!(row.posting.state, POSTED);
    assert!(row.posting.comment_url.is_some());
    assert_eq!(row.posting.reason.as_deref(), Some("status_status"));
    assert!(p.write.statuses().is_empty());
    assert!(p
        .notices()
        .iter()
        .any(|id| id.ends_with(&format!(":status:{}", NOW_MS / DAY_MS))));
}

#[test]
fn status_never_moves_backwards_and_a_closed_issue_is_left_alone() {
    let p = post_rig("review-backwards", Post::Auto);
    p.r.github.transport().ok(
        "graphql",
        &issue("OPEN", Some(("In progress", "in_progress"))),
        None,
    );
    let row = p.run(&fits(206));
    assert_eq!(row.posting.state, POSTED);
    assert_eq!(row.posting.status.as_deref(), Some("In progress"));
    let closed = post_rig("review-closed", Post::Auto);
    closed
        .r
        .github
        .transport()
        .ok("graphql", &issue("CLOSED", None), None);
    let row = closed.run(&fits(207));
    assert_eq!(row.posting.state, POSTED);
    assert_eq!(row.posting.status, None);
    assert!(p.write.statuses().is_empty());
    assert!(closed.write.statuses().is_empty());
}

#[test]
fn the_eleventh_open_card_is_held_and_restore_raises_the_ten_again() {
    let p = post_rig("review-cards", Post::Ask);
    for n in 300..310 {
        assert_eq!(p.run(&fits(n)).posting.state, CARD, "{n}");
    }
    let row = p.run(&fits(310));
    assert_eq!(row.posting.state, HELD);
    assert_eq!(row.posting.reason.as_deref(), Some("cards"));
    assert_eq!(p.notices().len(), 1);
    lock(&p.raised).clear();
    p.poster.restore();
    let cards: Vec<String> = lock(&p.raised)
        .iter()
        .filter(|(i, a)| i.kind == Kind::Consent && a.is_some())
        .map(|(i, _)| i.id.clone())
        .collect();
    assert_eq!(cards.len(), 10);
    assert!(cards.iter().any(|c| c.starts_with(&card_prefix(REPO, 300))));
    assert!(!cards.iter().any(|c| c.starts_with(&card_prefix(REPO, 310))));
}

#[test]
fn a_newer_verdict_replaces_the_card_or_withdraws_it_when_it_holds() {
    let p = post_rig("review-replace", Post::Ask);
    p.run(&fits(320));
    let first = p.card(320).0.detail;
    let before = p.r.stored(320).unwrap();
    let mut newer = verdict(
        320,
        Outcome::NeedsDetails,
        Trust::Collaborator,
        Confidence::High,
    );
    newer.issue_hash = "d".repeat(64);
    p.r.ops.store.put_verdict(&newer).unwrap();
    p.poster.verdict(&p.r.target(), Some(&before), &newer);
    let replaced = p.r.stored(320).unwrap();
    assert_eq!(replaced.posting.state, CARD);
    assert_ne!(p.card(320).0.detail, first);
    assert!(lock(&p.withdrawn).is_empty());
    let mut settings = p.r.ops.store.verify_settings(PROJECT).unwrap();
    settings.post = Post::Off;
    p.r.ops
        .store
        .put_verify_settings(PROJECT, &settings)
        .unwrap();
    let mut held = verdict(320, Outcome::Fits, Trust::Collaborator, Confidence::High);
    held.issue_hash = "e".repeat(64);
    p.r.ops.store.put_verdict(&held).unwrap();
    p.poster.verdict(&p.r.target(), Some(&replaced), &held);
    assert_eq!(p.r.stored(320).unwrap().posting.state, HELD);
    let withdrawn = lock(&p.withdrawn);
    assert_eq!(withdrawn.len(), 1);
    assert!(withdrawn[0].starts_with(&card_prefix(REPO, 320)));
}

#[test]
fn issue_status_follows_the_bots_switch() {
    use crate::bots_verify_ops::VerifyOps;
    use crate::consent_testkit::agent_caller;
    use crate::op_group::OpGroup;
    use notchling_local_api::ops;
    let p = post_rig("review-status-off", Post::Off);
    let g = VerifyOps::new(p.r.verifier.clone(), p.r.ops.ops.clone());
    g.bind_poster(p.poster.clone());
    p.r.ops.switch.set(false);
    let asked = g.call(
        &agent_caller(),
        ops::BOTS_ISSUE_STATUS_GET,
        &json!({"number": 5}),
    );
    assert!(asked.is_err());
    assert!(p.r.github.transport().graphql_requests().is_empty());
}

#[test]
fn an_expired_card_can_be_asked_for_again() {
    let p = post_rig("review-expired", Post::Ask);
    p.statuses(true);
    p.run(&fits(330));
    p.r.clock.fetch_add(CARD_MS + 1, Ordering::SeqCst);
    p.poster.expire();
    assert_eq!(p.r.stored(330).unwrap().posting.state, SKIPPED);
    assert_eq!(p.poster.request(&p.r.target(), 330).unwrap().state, CARD);
    let (item, answer) = p.card(330);
    assert!(answer.answered_by(&item, ActionId::Send, "mac"));
    assert_eq!(p.posted().len(), 1);
}

#[test]
fn a_card_asked_for_again_gets_an_id_the_inbox_book_accepts() {
    use notchling_engine::inbox::{Book, State};
    let p = post_rig("review-reraise", Post::Ask);
    p.statuses(true);
    p.run(&fits(340));
    let first = p.card(340).0;
    let mut book = Book::new();
    book.raise(first.clone());
    p.r.clock.fetch_add(CARD_MS + 1, Ordering::SeqCst);
    p.poster.expire();
    book.withdraw(&first.id, p.r.clock.load(Ordering::SeqCst));
    assert_eq!(p.poster.request(&p.r.target(), 340).unwrap().state, CARD);
    let second = p.card(340).0;
    assert_ne!(second.id, first.id);
    book.raise(second.clone());
    assert_eq!(book.get(&second.id).unwrap().state, State::Open);
    assert!(lock(&p.withdrawn).contains(&first.id));
}

#[test]
fn a_paused_verifier_still_posts_a_card_the_user_sends() {
    let p = post_rig("review-paused-send", Post::Ask);
    p.statuses(true);
    assert_eq!(p.run(&fits(204)).posting.state, CARD);
    assert!(p
        .r
        .ops
        .store
        .set_bot_paused(crate::bots_verify::BOT, crate::bots_verify::tests::PROJECT)
        .unwrap());
    let (item, answer) = p.card(204);
    assert!(answer.answered_by(&item, ActionId::Send, "mac"));
    assert_eq!(p.r.stored(204).unwrap().posting.state, POSTED);
    assert_eq!(p.posted().len(), 1);
}
