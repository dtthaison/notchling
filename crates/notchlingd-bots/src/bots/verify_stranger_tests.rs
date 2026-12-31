use super::*;
use crate::bots_verify::tests::{issue, rig, NOW_MS, PROJECT, REPO};
use crate::bots_verify::Repro;
use std::sync::Mutex;

const BUG: &str = r#"{"class":"bug","missing":[]}"#;

#[derive(Default)]
struct Asked {
    numbers: Mutex<Vec<u64>>,
}

impl StrangerAsk for Asked {
    fn ask(&self, _target: &Target, issue: &Issue, _on: &str, cards: u32) {
        if cards > 0 {
            self.numbers.lock().unwrap().push(issue.number);
        }
    }
}

fn stranger(number: u64) -> notchling_work::github::Issue {
    let mut found = issue(number, "Paste crashes", "Steps: paste.");
    found.association = "NONE".into();
    found
}

fn passes() -> Result<Repro, crate::bots_verify::ReproError> {
    Ok(Repro::NotReproduced {
        why: "passes".into(),
    })
}

#[test]
fn a_strangers_bug_waits_for_a_yes_and_a_collaborators_runs_at_once() {
    let r = rig("verify-stranger");
    let asked = Arc::new(Asked::default());
    r.verifier.set_stranger_ask(asked.clone());
    let row = r.verifier.verify_issue(&r.target(), &stranger(12), &[]);
    assert_eq!(row.outcome, "needs_maintainer");
    assert!(r.judge.asked().is_empty());
    assert!(r.repro.requests().is_empty());
    assert_eq!(*asked.numbers.lock().unwrap(), [12]);
    r.say(BUG);
    r.repro.reply(passes());
    let row = r
        .verifier
        .verify_issue(&r.target(), &issue(13, "Paste crashes", "x"), &[]);
    assert_eq!(row.outcome, "not_reproduced");
    assert_eq!(r.repro.requests().len(), 1);
}

#[test]
fn auto_queue_still_asks_and_only_an_allow_lets_a_strangers_bug_run() {
    let r = rig("verify-stranger-yes");
    let asked = Arc::new(Asked::default());
    r.verifier.set_stranger_ask(asked.clone());
    let mut settings = r.ops.store.verify_settings(PROJECT).unwrap();
    settings.auto_queue = true;
    r.ops.store.put_verify_settings(PROJECT, &settings).unwrap();
    r.say(BUG);
    r.repro.reply(passes());
    r.verifier.verify_issue(&r.target(), &stranger(12), &[]);
    assert!(r.repro.requests().is_empty());
    assert_eq!(*asked.numbers.lock().unwrap(), vec![12]);
    settings.auto_queue = false;
    r.ops.store.put_verify_settings(PROJECT, &settings).unwrap();
    r.put(14, "Paste crashes");
    let found = r.verifier.fetch(&r.target(), 14).unwrap();
    let answer = Answer::new(&r.verifier, r.target(), &found, "mac", Arc::new(|| true));
    let item = stranger_item(REPO, 14, "Paste crashes", NOW_MS);
    assert!(!answer.answered_by(&item, ActionId::Allow, "agent"));
    assert_eq!(
        answer.refusal_note().as_deref(),
        Some(t::inbox::refused_mac_only())
    );
    r.put(14, "Paste crashes");
    r.lists(&[], &[]);
    r.say(BUG);
    r.repro.reply(passes());
    assert!(answer.answered_by(&item, ActionId::Allow, "mac"));
    assert_eq!(r.repro.requests().len(), 1);
    assert_eq!(r.repro.requests()[0].number, 14);
}

#[test]
fn the_card_has_one_id_per_issue_and_a_try_and_a_not_now() {
    let item = stranger_item("Octo/Hello", 7, "Paste crashes", NOW_MS);
    assert_eq!(item.id, "verify-stranger:octo/hello#7");
    assert!(item.title.contains("#7"));
    assert!(item.detail.contains("Paste crashes"));
    let ids: Vec<ActionId> = item.actions.iter().map(|a| a.id).collect();
    assert_eq!(ids, [ActionId::Allow, ActionId::Deny]);
}

#[test]
fn try_it_cannot_be_replayed_or_used_while_paused() {
    let r = rig("try-once");
    let item = stranger_item(REPO, 14, "Paste crashes", NOW_MS);
    r.put(14, "Paste crashes");
    let found = r.verifier.fetch(&r.target(), 14).unwrap();
    let answer = Answer::new(&r.verifier, r.target(), &found, "mac", Arc::new(|| true));
    r.put(14, "Paste crashes");
    r.ops.store.set_paused(Some(PROJECT), true).unwrap();
    assert!(!answer.answered_by(&item, ActionId::Allow, "mac"));
    r.ops.store.set_paused(Some(PROJECT), false).unwrap();
    r.lists(&[], &[]);
    r.say(BUG);
    r.repro.reply(passes());
    assert!(answer.answered_by(&item, ActionId::Allow, "mac"));
    assert!(!answer.answered_by(&item, ActionId::Allow, "mac"));
    assert_eq!(r.repro.requests().len(), 1);
}

#[test]
fn try_it_requires_the_same_context_and_live_switch() {
    let r = rig("try-context");
    let item = stranger_item(REPO, 14, "Paste crashes", NOW_MS);
    r.put(14, "Paste crashes");
    let found = r.verifier.fetch(&r.target(), 14).unwrap();
    let mut answer = Answer::new(&r.verifier, r.target(), &found, "mac", Arc::new(|| false));
    assert!(!answer.grant.active(&r.verifier));
    answer.grant.enabled = Arc::new(|| true);
    assert!(answer.grant.valid(&r.verifier, &r.target(), &found));
    let mut another = r.target();
    another.project.push('x');
    assert!(!answer.grant.valid(&r.verifier, &another, &found));
    let mut edited = found.clone();
    edited.body_hash.push('x');
    assert!(!answer.grant.valid(&r.verifier, &r.target(), &edited));
    answer.grant.on = "other".into();
    assert!(!answer.answered_by(&item, ActionId::Allow, "phone"));
    answer.grant.on = "mac".into();
    answer.grant.organization.push('x');
    assert!(!answer.answered_by(&item, ActionId::Allow, "mac"));
    assert!(r.repro.requests().is_empty());
}

#[test]
fn stranger_cards_and_try_it_respect_caps() {
    let r = rig("try-capped");
    let asked = Arc::new(Asked::default());
    r.verifier.set_stranger_ask(asked.clone());
    let mut settings = r.ops.store.verify_settings(PROJECT).unwrap();
    settings.caps.insert("cards".into(), 0);
    settings.caps.insert("verdicts".into(), 0);
    r.ops.store.put_verify_settings(PROJECT, &settings).unwrap();
    r.say(BUG);
    r.verifier.verify_issue(&r.target(), &stranger(14), &[]);
    assert!(asked.numbers.lock().unwrap().is_empty());
    r.put(14, "Paste crashes");
    let found = r.verifier.fetch(&r.target(), 14).unwrap();
    r.put(14, "Paste crashes");
    let answer = Answer::new(&r.verifier, r.target(), &found, "mac", Arc::new(|| true));
    assert!(!answer.answered_by(
        &stranger_item(REPO, 14, "Paste crashes", NOW_MS),
        ActionId::Allow,
        "mac"
    ));
    assert!(r.repro.requests().is_empty());
}

#[test]
fn a_restarted_responder_reissues_a_pending_question_only_once() {
    let r = rig("try-restart");
    let inbox = InboxOps::new(
        r.root.join("inbox"),
        Arc::new(crate::acting_ops_tests::FakeRoom::default()),
    );
    let new = || {
        InboxStrangerAsk::new(
            inbox.clone(),
            Arc::new(|| true),
            &r.verifier,
            Arc::new(|| NOW_MS),
        )
    };
    r.put(14, "Paste crashes");
    let issue = r.verifier.fetch(&r.target(), 14).unwrap();
    new().ask(&r.target(), &issue, "mac", 1);
    let old = inbox.own_items()[0].id.clone();
    inbox.withdraw(&old);
    let again = new();
    again.restore();
    again.restore();
    let open: Vec<_> = inbox
        .own_items()
        .into_iter()
        .filter(|i| i.state == State::Open)
        .collect();
    assert_eq!(open.len(), 1);
    assert_ne!(old, open[0].id);
    r.put(14, "Paste crashes");
    r.lists(&[], &[]);
    r.say(BUG);
    r.repro.reply(passes());
    assert!(
        inbox
            .decide(&open[0].id, ActionId::Allow, "mac")
            .unwrap()
            .answered
    );
    assert_eq!(r.repro.requests().len(), 1);
    assert!(r.ops.store.open_asks().unwrap().is_empty());
    inbox.close();
}

#[test]
fn a_try_it_that_cannot_start_says_why_on_its_card() {
    let r = rig("try-why");
    let inbox = InboxOps::new(
        r.root.join("inbox"),
        Arc::new(crate::acting_ops_tests::FakeRoom::default()),
    );
    let on = Arc::new(AtomicBool::new(true));
    let switch = on.clone();
    let ask = InboxStrangerAsk::new(
        inbox.clone(),
        Arc::new(move || switch.load(Ordering::SeqCst)),
        &r.verifier,
        Arc::new(|| NOW_MS),
    );
    r.put(14, "Paste crashes");
    let issue = r.verifier.fetch(&r.target(), 14).unwrap();
    ask.ask(&r.target(), &issue, "mac", 1);
    let id = inbox.own_items()[0].id.clone();
    on.store(false, Ordering::SeqCst);
    assert!(!inbox.decide(&id, ActionId::Allow, "mac").unwrap().answered);
    let card = inbox.own_items().into_iter().find(|i| i.id == id).unwrap();
    assert_eq!(card.state, State::Open);
    assert_eq!(
        card.note.as_deref(),
        Some(t::inbox::github_verify_stranger_changed())
    );
    assert!(r.repro.requests().is_empty());
    inbox.close();
}

#[test]
fn an_approved_first_try_is_not_a_recheck() {
    let r = rig("try-first");
    let mut settings = r.ops.store.verify_settings(PROJECT).unwrap();
    settings.caps.insert("rechecks".into(), 0);
    r.ops.store.put_verify_settings(PROJECT, &settings).unwrap();
    let inbox = InboxOps::new(
        r.root.join("inbox"),
        Arc::new(crate::acting_ops_tests::FakeRoom::default()),
    );
    let ask = InboxStrangerAsk::new(
        inbox.clone(),
        Arc::new(|| true),
        &r.verifier,
        Arc::new(|| NOW_MS),
    );
    r.put(14, "Paste crashes");
    let issue = r.verifier.fetch(&r.target(), 14).unwrap();
    r.put_verdict(14, "unverified", NOW_MS - 10);
    ask.ask(&r.target(), &issue, "mac", 1);
    let id = inbox.own_items()[0].id.clone();
    r.repro.reply(passes());
    assert!(inbox.decide(&id, ActionId::Allow, "mac").unwrap().answered);
    inbox.close();
}

fn inbox_ask(
    r: &crate::bots_verify::tests::Rig,
    inbox: &Arc<InboxOps>,
    at: i64,
) -> InboxStrangerAsk {
    InboxStrangerAsk::new(
        inbox.clone(),
        Arc::new(|| true),
        &r.verifier,
        Arc::new(move || at),
    )
}

fn open_cards(inbox: &InboxOps) -> Vec<Item> {
    inbox
        .own_items()
        .into_iter()
        .filter(|i| i.state == State::Open)
        .collect()
}

#[test]
fn a_ticket_older_than_a_week_is_dropped_at_restart() {
    let r = rig("try-old");
    let inbox = InboxOps::new(
        r.root.join("inbox"),
        Arc::new(crate::acting_ops_tests::FakeRoom::default()),
    );
    r.put(14, "Paste crashes");
    let issue = r.verifier.fetch(&r.target(), 14).unwrap();
    inbox_ask(&r, &inbox, NOW_MS).ask(&r.target(), &issue, "mac", 1);
    inbox.withdraw(&inbox.own_items()[0].id.clone());
    let week = 7 * 24 * 3600 * 1000;
    inbox_ask(&r, &inbox, NOW_MS + week).restore();
    assert_eq!(open_cards(&inbox).len(), 1);
    inbox.withdraw(&open_cards(&inbox)[0].id.clone());
    inbox_ask(&r, &inbox, NOW_MS + week + 1).restore();
    assert!(open_cards(&inbox).is_empty());
    assert!(r.ops.store.open_asks().unwrap().is_empty());
    inbox.close();
}

#[test]
fn the_ticket_and_the_card_quota_are_written_together() {
    let r = rig("try-spend");
    let inbox = InboxOps::new(
        r.root.join("inbox"),
        Arc::new(crate::acting_ops_tests::FakeRoom::default()),
    );
    r.put(14, "Paste crashes");
    let issue = r.verifier.fetch(&r.target(), 14).unwrap();
    let ask = inbox_ask(&r, &inbox, NOW_MS);
    ask.ask(&r.target(), &issue, "mac", 0);
    assert!(open_cards(&inbox).is_empty());
    assert!(r.ops.store.open_asks().unwrap().is_empty());
    let who = format!("cards:{PROJECT}");
    assert_eq!(r.ops.store.quota_used(&who, "cards", NOW_MS).unwrap(), 0);
    ask.ask(&r.target(), &issue, "mac", 1);
    assert_eq!(open_cards(&inbox).len(), 1);
    assert_eq!(r.ops.store.open_asks().unwrap().len(), 1);
    assert_eq!(r.ops.store.quota_used(&who, "cards", NOW_MS).unwrap(), 1);
    inbox.close();
}

#[test]
fn a_cancel_before_the_try_starts_gives_the_card_back() {
    let r = crate::bots_verify::tests::rig_with("try-cancel", "maintainer", true);
    let inbox = InboxOps::new(
        r.root.join("inbox"),
        Arc::new(crate::acting_ops_tests::FakeRoom::default()),
    );
    let ask = Arc::new(inbox_ask(&r, &inbox, NOW_MS));
    r.verifier.set_stranger_ask(ask.clone());
    r.put(14, "Paste crashes");
    let issue = r.verifier.fetch(&r.target(), 14).unwrap();
    ask.ask(&r.target(), &issue, "mac", 1);
    let first = open_cards(&inbox)[0].id.clone();
    r.put(14, "Paste crashes");
    assert!(
        inbox
            .decide(&first, ActionId::Allow, "mac")
            .unwrap()
            .answered
    );
    assert!(open_cards(&inbox).is_empty());
    r.verifier.stop(None);
    r.run_jobs();
    assert!(r.repro.requests().is_empty());
    assert_eq!(r.ops.store.open_asks().unwrap().len(), 1);
    let again = open_cards(&inbox);
    assert_eq!(again.len(), 1);
    assert_ne!(again[0].id, first);
    inbox.close();
}

#[test]
fn an_approved_check_stopped_while_it_reads_from_github_keeps_its_yes() {
    let r = crate::bots_verify::tests::rig_with("try-stop-read", "maintainer", true);
    let stopping = crate::bots_verify::turn::tests::Stopping::new(&r);
    let inbox = InboxOps::new(
        r.root.join("inbox"),
        Arc::new(crate::acting_ops_tests::FakeRoom::default()),
    );
    let (on, now) = (Arc::new(|| true), Arc::new(|| NOW_MS));
    let ask = InboxStrangerAsk::new(inbox.clone(), on, &stopping.verifier, now);
    let ask = Arc::new(ask);
    stopping.verifier.set_stranger_ask(ask.clone());
    r.put(14, "Paste crashes");
    r.lists(&[], &[]);
    let issue = r.verifier.fetch(&r.target(), 14).unwrap();
    ask.ask(&r.target(), &issue, "mac", 1);
    let id = open_cards(&inbox)[0].id.clone();
    assert!(inbox.decide(&id, ActionId::Allow, "mac").unwrap().answered);
    stopping.run_and_stop_at(&r, "repos/octo/hello/issues/14");
    assert!(r.stored(14).is_none());
    assert_eq!(r.ops.store.open_asks().unwrap().len(), 1);
    let who = crate::github_watch::verdicts_key(PROJECT);
    assert_eq!(r.ops.store.quota_used(&who, "verdicts", NOW_MS).unwrap(), 0);
    let again = open_cards(&inbox);
    assert_eq!(again.len(), 1);
    r.say(BUG);
    r.repro.reply(passes());
    let id = again[0].id.clone();
    assert!(inbox.decide(&id, ActionId::Allow, "mac").unwrap().answered);
    r.run_jobs();
    assert_eq!(r.repro.requests().len(), 1);
    assert!(r.ops.store.open_asks().unwrap().is_empty());
    inbox.close();
}

#[test]
fn a_restart_asks_again_for_an_approved_check_that_never_started() {
    let r = crate::bots_verify::tests::rig_with("try-lost", "maintainer", true);
    let room = || Arc::new(crate::acting_ops_tests::FakeRoom::default());
    let inbox = InboxOps::new(r.root.join("inbox"), room());
    r.put(14, "Paste crashes");
    let issue = r.verifier.fetch(&r.target(), 14).unwrap();
    inbox_ask(&r, &inbox, NOW_MS).ask(&r.target(), &issue, "mac", 1);
    let id = open_cards(&inbox)[0].id.clone();
    assert!(inbox.decide(&id, ActionId::Allow, "mac").unwrap().answered);
    let who = crate::github_watch::verdicts_key(PROJECT);
    let used = || r.ops.store.quota_used(&who, "verdicts", NOW_MS).unwrap();
    assert_eq!(used(), 0);
    inbox.close();

    let verifier = r.with_reproducer(r.repro.clone());
    let inbox = InboxOps::new(r.root.join("inbox-after"), room());
    let on = Arc::new(|| true);
    InboxStrangerAsk::new(inbox.clone(), on, &verifier, Arc::new(|| NOW_MS)).restore();
    let id = open_cards(&inbox)[0].id.clone();
    r.lists(&[], &[]);
    r.say(BUG);
    r.repro.reply(passes());
    assert!(inbox.decide(&id, ActionId::Allow, "mac").unwrap().answered);
    assert_eq!(r.repro.requests().len(), 1);
    assert!(r.ops.store.open_asks().unwrap().is_empty());
    assert_eq!(used(), 1);
    inbox.close();
}

#[test]
fn an_approved_check_whose_issue_was_edited_while_it_waited_asks_again() {
    let r = crate::bots_verify::tests::rig_with("try-edited", "maintainer", true);
    let inbox = InboxOps::new(
        r.root.join("inbox"),
        Arc::new(crate::acting_ops_tests::FakeRoom::default()),
    );
    let ask = Arc::new(inbox_ask(&r, &inbox, NOW_MS));
    r.verifier.set_stranger_ask(ask.clone());
    let put = |number: u64, title: &str, state: &str| {
        let updated = "2026-12-01T10:00:00Z";
        let mut found = crate::bots_verify::tests::issue_json(number, title, state, updated, false);
        found["author_association"] = "NONE".into();
        r.github.transport().ok(
            &format!("repos/octo/hello/issues/{number}"),
            &found.to_string(),
            None,
        );
    };
    r.lists(&[], &[]);
    for number in [14, 15] {
        put(number, "Paste crashes", "open");
        let issue = r.verifier.fetch(&r.target(), number).unwrap();
        ask.ask(&r.target(), &issue, "mac", 3);
        let id = open_cards(&inbox)[0].id.clone();
        assert!(inbox.decide(&id, ActionId::Allow, "mac").unwrap().answered);
    }
    put(14, "Paste deletes the disk", "open");
    put(15, "Paste crashes", "closed");
    for number in [14, 15] {
        assert!(r.verifier.read(&r.target(), number).is_ok());
    }
    r.run_jobs();
    assert!(r.repro.requests().is_empty());
    assert!(r.judge.asked().is_empty());
    assert_eq!(r.stored(14).unwrap().outcome, "needs_maintainer");
    assert!(r.stored(15).is_none());
    let cards = open_cards(&inbox);
    assert_eq!(cards.len(), 1);
    assert!(cards[0].detail.contains("Paste deletes the disk"));
    assert_eq!(r.ops.store.open_asks().unwrap().len(), 1);
    inbox.close();
}

#[test]
fn a_card_older_than_a_week_cannot_start_a_try() {
    let r = rig("try-expired");
    let inbox = InboxOps::new(
        r.root.join("inbox"),
        Arc::new(crate::acting_ops_tests::FakeRoom::default()),
    );
    r.put(14, "Paste crashes");
    let issue = r.verifier.fetch(&r.target(), 14).unwrap();
    inbox_ask(&r, &inbox, NOW_MS).ask(&r.target(), &issue, "mac", 1);
    let id = inbox.own_items()[0].id.clone();
    r.clock
        .store(NOW_MS + 7 * 24 * 3600 * 1000 + 1, Ordering::SeqCst);
    r.put(14, "Paste crashes");
    assert!(!inbox.decide(&id, ActionId::Allow, "mac").unwrap().answered);
    assert!(r.repro.requests().is_empty());
    inbox.close();
}

#[test]
fn an_outsiders_issue_makes_no_model_call_and_needs_a_maintainer() {
    let r = rig("verify-outsider-quiet");
    let asked = Arc::new(Asked::default());
    r.verifier.set_stranger_ask(asked.clone());
    let row = r.verifier.verify_issue(&r.target(), &stranger(12), &[]);
    assert_eq!(row.outcome, "needs_maintainer");
    assert_eq!(
        row.trust.as_deref(),
        Some(notchling_work::bots::verify_trust::Trust::Stranger.as_str())
    );
    assert!(r.judge.asked().is_empty());
    assert!(r.repro.requests().is_empty());
    assert_eq!(*asked.numbers.lock().unwrap(), vec![12]);
}
