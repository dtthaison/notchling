use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use notchling_engine::inbox::State;

fn fits(number: u64) -> VerdictRow {
    verdict(number, Outcome::Fits, Trust::Collaborator, Confidence::High)
}

fn inbox_rig(tag: &str) -> (PostRig, Arc<InboxOps>, TempDir) {
    let p = post_rig(tag, Post::Ask);
    p.statuses(true);
    let tmp = TempDir::new(tag);
    let seen = p.r.clock.clone();
    let inbox = InboxOps::with_clock(
        tmp.path("inbox"),
        Arc::new(FakeRoom::default()),
        Arc::new(move || seen.load(Ordering::SeqCst)),
    );
    let (raising, withdrawing) = (inbox.clone(), inbox.clone());
    let poster = Poster::new(
        p.r.ops.store.clone(),
        Ports {
            app: AppClient::new(p.spy.clone()),
            keys: Arc::new(Keyed),
            reads: p.r.github.clone(),
            gate: Arc::new(|| Ok(())),
            login: Arc::new(|_| Some(LOGIN.to_string())),
            raise: Arc::new(move |item, answer| {
                raising.raise(item, answer);
            }),
            withdraw: Arc::new(move |id| withdrawing.withdraw(id)),
            now: {
                let seen = p.r.clock.clone();
                Arc::new(move || seen.load(Ordering::SeqCst))
            },
        },
    );
    poster.bind_leaks(Arc::new(|_, _| Vec::new()));
    p.r.verifier.set_after(poster.clone());
    (PostRig { poster, ..p }, inbox, tmp)
}

fn open_cards(inbox: &InboxOps, number: u64) -> Vec<String> {
    let prefix = card_prefix(REPO, number);
    inbox
        .items()
        .into_iter()
        .filter(|i| i.id.starts_with(&prefix) && i.state == State::Open)
        .map(|i| i.id)
        .collect()
}

fn newer(number: u64, outcome: Outcome) -> VerdictRow {
    let mut row = verdict(number, outcome, Trust::Collaborator, Confidence::High);
    row.issue_hash = "d".repeat(64);
    row
}

#[test]
fn an_expired_card_replaced_by_a_new_verdict_leaves_one_open_card() {
    let (p, inbox, _tmp) = inbox_rig("inbox-replace-expired");
    p.run(&fits(350));
    let first = open_cards(&inbox, 350);
    assert_eq!(first.len(), 1);
    let before = p.r.stored(350).unwrap();
    p.r.clock.fetch_add(CARD_MS + 1, Ordering::SeqCst);
    let row = newer(350, Outcome::NeedsDetails);
    p.r.ops.store.put_verdict(&row).unwrap();
    p.poster.verdict(&p.r.target(), Some(&before), &row);
    let now = open_cards(&inbox, 350);
    assert_eq!(now.len(), 1);
    assert_ne!(now[0], first[0]);
}

#[test]
fn expiring_a_card_closes_its_inbox_item() {
    let (p, inbox, _tmp) = inbox_rig("inbox-expire");
    p.run(&fits(351));
    assert_eq!(open_cards(&inbox, 351).len(), 1);
    p.r.clock.fetch_add(CARD_MS + 1, Ordering::SeqCst);
    p.poster.expire();
    assert_eq!(p.r.stored(351).unwrap().posting.state, SKIPPED);
    assert!(open_cards(&inbox, 351).is_empty());
}

#[test]
fn a_card_asked_for_again_after_a_skip_is_open_and_can_be_sent() {
    let (p, inbox, _tmp) = inbox_rig("inbox-after-skip");
    p.run(&fits(352));
    let first = open_cards(&inbox, 352);
    inbox.decide(&first[0], ActionId::Discard, "mac").unwrap();
    assert_eq!(p.r.stored(352).unwrap().posting.state, SKIPPED);
    assert!(open_cards(&inbox, 352).is_empty());
    p.no_comments(352);
    p.r.clock.fetch_add(1000, Ordering::SeqCst);
    assert_eq!(p.poster.request(&p.r.target(), 352).unwrap().state, CARD);
    let again = open_cards(&inbox, 352);
    assert_eq!(again.len(), 1);
    assert_ne!(again[0], first[0]);
    inbox.decide(&again[0], ActionId::Send, "mac").unwrap();
    assert_eq!(p.r.stored(352).unwrap().posting.state, POSTED);
}

#[test]
fn a_card_asked_for_again_after_a_withdrawal_is_open() {
    let (p, inbox, _tmp) = inbox_rig("inbox-after-withdraw");
    p.run(&fits(353));
    let first = open_cards(&inbox, 353);
    assert_eq!(first.len(), 1);
    let before = p.r.stored(353).unwrap();
    let mut settings = p.r.ops.store.verify_settings(PROJECT).unwrap();
    settings.post = Post::Off;
    p.r.ops
        .store
        .put_verify_settings(PROJECT, &settings)
        .unwrap();
    let held = newer(353, Outcome::NeedsDetails);
    p.r.ops.store.put_verdict(&held).unwrap();
    p.poster.verdict(&p.r.target(), Some(&before), &held);
    assert_eq!(p.r.stored(353).unwrap().posting.state, HELD);
    assert!(open_cards(&inbox, 353).is_empty());
    p.r.clock.fetch_add(1000, Ordering::SeqCst);
    assert_eq!(p.poster.request(&p.r.target(), 353).unwrap().state, CARD);
    let again = open_cards(&inbox, 353);
    assert_eq!(again.len(), 1);
    assert_ne!(again[0], first[0]);
}

#[test]
fn asking_for_an_expired_card_mints_a_fresh_one() {
    let (p, inbox, _tmp) = inbox_rig("inbox-request-expired");
    p.run(&fits(354));
    let first = open_cards(&inbox, 354);
    p.r.clock.fetch_add(CARD_MS + 1, Ordering::SeqCst);
    assert_eq!(p.poster.request(&p.r.target(), 354).unwrap().state, CARD);
    let now = open_cards(&inbox, 354);
    assert_eq!(now.len(), 1);
    assert_ne!(now[0], first[0]);
    let stored = p.r.stored(354).unwrap();
    assert_eq!(stored.posting.card.unwrap().id, now[0]);
}
