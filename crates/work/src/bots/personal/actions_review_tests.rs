use super::action_ledger::{
    decide, grants_path, ledger_path, propose, Answer, Grants, Ledger, NoConnector, Proposal,
};
use super::actions::*;
use super::home_tests::temp_dir;

const NOW: i64 = 1_800_000_000_000;
const OLD: i64 = NOW - 30 * DAY_MS;

fn mail_to(to: &str) -> Payload {
    Payload::Mail {
        to: vec![to.into()],
        cc: vec![],
        subject: "Hello".into(),
        body: "See you at 3.".into(),
    }
}

fn proposal(id: &str, run: &str) -> Proposal {
    Proposal {
        id: id.into(),
        run: run.into(),
        tool: "gmail.send".into(),
        class: Class::Send,
        target: "ann@example.com".into(),
        payload: mail_to("ann@example.com"),
        initiator: Initiator::Owner,
        tainted: false,
        private: false,
        chat: Some("chat-1".into()),
        plan: "Reply to Ann with the time.".into(),
        writer: "claude-sonnet".into(),
        installed_at: OLD,
        floor: Class::Send,
    }
}

fn stores(dir: &std::path::Path) -> (Ledger, Grants) {
    let l = Ledger::open(ledger_path(dir, "personal", "assistant")).unwrap();
    let g = Grants::open(grants_path(dir, "personal", "assistant")).unwrap();
    (l, g)
}

fn grant_all_example(g: &mut Grants) {
    let grant = new_grant(
        "g1",
        "gmail.send",
        Class::Send,
        "*@example.com",
        NOW + DAY_MS,
        None,
        NOW,
    )
    .unwrap();
    g.add(grant, NOW).unwrap();
}

#[test]
fn deny_works_on_a_card_whatever_hash_the_owner_saw() {
    let dir = temp_dir();
    let (mut l, mut g) = stores(&dir);
    propose(&mut l, &g, &NoConnector, proposal("a1", "run-1"), NOW).unwrap();
    let d = decide(
        &mut l,
        &mut g,
        &NoConnector,
        "a1",
        Answer::Deny,
        Some("an-old-hash"),
        "g",
        NOW + 1,
    )
    .unwrap();
    assert_eq!(d.action.state, State::Denied);
    propose(&mut l, &g, &NoConnector, proposal("a2", "run-2"), NOW).unwrap();
    let stale = decide(
        &mut l,
        &mut g,
        &NoConnector,
        "a2",
        Answer::AllowOnce,
        Some("an-old-hash"),
        "g",
        NOW + 1,
    );
    assert_eq!(stale.err(), Some(ActionError::Stale));
}

#[test]
fn a_recipient_entry_holds_one_plain_address() {
    for bad in [
        "a@example.com, b@example.com",
        "a@example.com;b@example.com",
        "a b@example.com",
        "Ann <ann@example.com>",
        "a@b@example.com",
        "a@example.com\tb@example.com",
    ] {
        assert!(!mail_to(bad).readable(), "{bad}");
        let dir = temp_dir();
        let (mut l, g) = stores(&dir);
        let mut p = proposal("a1", "run-1");
        p.payload = mail_to(bad);
        let e = propose(&mut l, &g, &NoConnector, p, NOW);
        assert_eq!(e.err(), Some(ActionError::Unreadable), "{bad}");
    }
    assert!(mail_to(" ann@example.com ").readable());
}

#[test]
fn a_later_proposal_in_a_tainted_run_stays_tainted() {
    let dir = temp_dir();
    let (mut l, mut g) = stores(&dir);
    grant_all_example(&mut g);
    let mut first = proposal("a1", "run-1");
    first.tainted = true;
    first.private = true;
    let (a, _) = propose(&mut l, &g, &NoConnector, first, NOW).unwrap();
    assert!(a.tainted);
    let mut second = proposal("a2", "run-1");
    if let Payload::Mail { body, .. } = &mut second.payload {
        *body = "A second line.".into();
    }
    let (b, _) = propose(&mut l, &g, &NoConnector, second, NOW + 1).unwrap();
    assert!(b.tainted);
    assert!(b.private);
    assert_eq!(b.state, State::Pending);
    let (c, _) = propose(&mut l, &g, &NoConnector, proposal("a3", "run-2"), NOW + 2).unwrap();
    assert!(!c.tainted);
}

#[test]
fn an_unknown_writer_gets_a_judge_of_a_known_family() {
    let pool = vec!["mystery-x".to_string(), "gpt-6".to_string()];
    assert_eq!(pick_judge("mystery-model", &pool).as_deref(), Some("gpt-6"));
    assert_eq!(pick_judge("", &pool).as_deref(), Some("gpt-6"));
    assert_eq!(pick_judge("gpt-5", &pool), None);
}

#[test]
fn an_old_row_with_a_thread_still_reads() {
    let row = r#"{"kind": "mail", "to": ["ann@example.com"], "cc": [], "subject": "Hi", "body": "At 3.", "thread": "t-1"}"#;
    let p: Payload = serde_json::from_str(row).unwrap();
    assert_eq!(p, mail_to_subject("Hi", "At 3."));
}

fn mail_to_subject(subject: &str, body: &str) -> Payload {
    Payload::Mail {
        to: vec!["ann@example.com".into()],
        cc: vec![],
        subject: subject.into(),
        body: body.into(),
    }
}

#[test]
fn compaction_ages_out_old_drafts_but_keeps_open_cards() {
    let dir = temp_dir();
    let (mut l, g) = stores(&dir);
    let mut draft = proposal("d1", "run-1");
    draft.initiator = Initiator::Routine;
    draft.installed_at = OLD - 30 * DAY_MS;
    let (d, _) = propose(&mut l, &g, &NoConnector, draft, OLD).unwrap();
    assert_eq!(d.state, State::Draft);
    let mut card = proposal("p1", "run-2");
    card.installed_at = OLD - 30 * DAY_MS;
    let (c, _) = propose(&mut l, &g, &NoConnector, card, OLD).unwrap();
    assert_eq!(c.state, State::Pending);
    l.compact(NOW + 100 * DAY_MS).unwrap();
    assert!(l.get("d1").is_none());
    assert!(l.get("p1").is_some());
}

#[cfg(unix)]
#[test]
fn an_open_ledger_is_tightened_to_the_owner() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir();
    let path = ledger_path(&dir, "personal", "assistant");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    Ledger::open(path.clone()).unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}
