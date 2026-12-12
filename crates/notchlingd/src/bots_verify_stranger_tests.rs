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
    fn ask(&self, _target: &Target, issue: &Issue, _on: &str) {
        self.numbers.lock().unwrap().push(issue.number);
    }
}

fn stranger(number: u64) -> notchling_engine::github::Issue {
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
    r.say(BUG);
    let row = r.verifier.verify_issue(&r.target(), &stranger(12), &[]);
    assert_eq!(row.outcome, "unverified");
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
fn auto_queue_or_an_allow_lets_a_strangers_bug_run() {
    let r = rig("verify-stranger-yes");
    r.verifier.set_stranger_ask(Arc::new(Asked::default()));
    let mut settings = r.ops.store.verify_settings(PROJECT).unwrap();
    settings.auto_queue = true;
    r.ops.store.put_verify_settings(PROJECT, &settings).unwrap();
    r.say(BUG);
    r.repro.reply(passes());
    r.verifier.verify_issue(&r.target(), &stranger(12), &[]);
    assert_eq!(r.repro.requests().len(), 1);
    settings.auto_queue = false;
    r.ops.store.put_verify_settings(PROJECT, &settings).unwrap();
    r.put(14, "Paste crashes");
    let found = r.verifier.fetch(&r.target(), 14).unwrap();
    let answer = Answer::new(&r.verifier, r.target(), &found, "mac", Arc::new(|| true));
    let item = stranger_item(REPO, 14, "Paste crashes", NOW_MS);
    assert!(!answer.answered_by(&item, ActionId::Allow, "agent"));
    r.put(14, "Paste crashes");
    r.lists(&[], &[]);
    r.say(BUG);
    r.repro.reply(passes());
    assert!(answer.answered_by(&item, ActionId::Allow, "mac"));
    assert_eq!(r.repro.requests().len(), 2);
    assert_eq!(r.repro.requests()[1].number, 14);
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
    new().ask(&r.target(), &issue, "mac");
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
    ask.ask(&r.target(), &issue, "mac");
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
    ask.ask(&r.target(), &issue, "mac");
    let id = inbox.own_items()[0].id.clone();
    r.repro.reply(passes());
    assert!(inbox.decide(&id, ActionId::Allow, "mac").unwrap().answered);
    inbox.close();
}
