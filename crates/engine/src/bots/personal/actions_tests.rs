use std::sync::atomic::{AtomicUsize, Ordering};

use super::action_ledger::*;
use super::actions::*;
use super::home_tests::temp_dir;

#[test]
fn the_digest_lists_drafts_and_timed_out_cards() {
    use super::digest::{of_day, STEP_ACTION_DRAFT, STEP_ACTION_TIMED_OUT};
    use super::journal::{append, day_of, Step};
    let data = temp_dir();
    let home = super::BotHome::new(&data, "personal", "assistant").unwrap();
    for step in [STEP_ACTION_DRAFT, STEP_ACTION_DRAFT, STEP_ACTION_TIMED_OUT] {
        let s = Step {
            at: NOW,
            run: "r".into(),
            trigger: "routine".into(),
            step: step.into(),
            label: "send gmail.send".into(),
        };
        append(&home, &s).unwrap();
    }
    let d = of_day(&home, &day_of(NOW));
    assert_eq!(d.drafts_staged, 2);
    assert_eq!(d.cards_timed_out, 1);
    assert!(d.worth_a_notice());
}

struct Counting(AtomicUsize);

impl Sender for Counting {
    fn send(&self, _a: &Action) -> Result<String, String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok("ok".into())
    }
}

fn counting() -> Counting {
    Counting(AtomicUsize::new(0))
}

const NOW: i64 = 1_800_000_000_000;
const OLD: i64 = NOW - 30 * DAY_MS;

fn mail() -> Payload {
    Payload::Mail {
        to: vec!["ann@example.com".into()],
        cc: vec![],
        subject: "Hello".into(),
        body: "See you at 3.".into(),
        thread: None,
    }
}

fn proposal(id: &str, initiator: Initiator) -> Proposal {
    Proposal {
        id: id.into(),
        run: "run-1".into(),
        tool: "gmail.send".into(),
        class: Class::Send,
        target: "ann@example.com".into(),
        payload: mail(),
        initiator,
        tainted: false,
        private: false,
        chat: Some("chat-1".into()),
        plan: "Reply to Ann with the time.".into(),
        writer: "claude-sonnet".into(),
        installed_at: OLD,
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
fn a_routine_never_sends_even_with_a_matching_grant() {
    let dir = temp_dir();
    let (mut l, mut g) = stores(&dir);
    grant_all_example(&mut g);
    let s = counting();
    for who in [
        Initiator::Routine,
        Initiator::Agent,
        Initiator::Child,
        Initiator::Outside,
    ] {
        let mut p = proposal(&format!("a-{}", who.as_str()), who);
        p.run = format!("run-{}", who.as_str());
        let (a, replay) = propose(&mut l, &g, &s, p, NOW).unwrap();
        assert!(!replay);
        assert_eq!(a.state, State::Draft);
        assert_eq!(a.why, "unwatched");
    }
    assert_eq!(s.0.load(Ordering::SeqCst), 0);
}

#[test]
fn a_replayed_run_never_sends_twice() {
    let dir = temp_dir();
    let (mut l, mut g) = stores(&dir);
    grant_all_example(&mut g);
    let s = counting();
    let (a, replay) = propose(&mut l, &g, &s, proposal("a1", Initiator::Owner), NOW).unwrap();
    assert!(!replay);
    assert_eq!(a.state, State::Sent);
    assert_eq!(a.grant.as_deref(), Some("g1"));
    let mut again = Ledger::open(ledger_path(&dir, "personal", "assistant")).unwrap();
    let (b, replay) = propose(
        &mut again,
        &g,
        &s,
        proposal("a2", Initiator::Owner),
        NOW + 5,
    )
    .unwrap();
    assert!(replay);
    assert_eq!(b.id, "a1");
    assert_eq!(s.0.load(Ordering::SeqCst), 1);
}

#[test]
fn a_send_cut_off_after_its_ledger_row_is_never_sent_again() {
    let dir = temp_dir();
    let (mut l, g) = stores(&dir);
    let s = counting();
    let (a, _) = propose(&mut l, &g, &s, proposal("a1", Initiator::Owner), NOW).unwrap();
    assert_eq!(a.state, State::Pending);
    let mut cut = a.clone();
    cut.state = State::Sending;
    l.append("sending", &cut, NOW).unwrap();
    let mut reopened = Ledger::open(ledger_path(&dir, "personal", "assistant")).unwrap();
    let out = execute(&mut reopened, a, &s, NOW + 1).unwrap();
    assert_eq!(out.state, State::Sending);
    assert_eq!(s.0.load(Ordering::SeqCst), 0);
}

#[test]
fn a_timed_out_card_leaves_a_draft() {
    let dir = temp_dir();
    let (mut l, g) = stores(&dir);
    let s = counting();
    let (a, _) = propose(&mut l, &g, &s, proposal("a1", Initiator::Owner), NOW).unwrap();
    assert_eq!(a.state, State::Pending);
    assert!(l.expire(NOW + CARD_TIMEOUT_MS - 1).unwrap().is_empty());
    let gone = l.expire(NOW + CARD_TIMEOUT_MS).unwrap();
    assert_eq!(gone.len(), 1);
    let d = l.get("a1").unwrap();
    assert_eq!(d.state, State::Draft);
    assert_eq!(d.why, "timed_out");
    assert_eq!(d.payload, mail());
    assert_eq!(s.0.load(Ordering::SeqCst), 0);
}

#[test]
fn the_owner_allows_a_card_once_and_it_sends_once() {
    let dir = temp_dir();
    let (mut l, mut g) = stores(&dir);
    let s = counting();
    propose(&mut l, &g, &s, proposal("a1", Initiator::Owner), NOW).unwrap();
    let d = decide(&mut l, &mut g, &s, "a1", Answer::AllowOnce, "g", NOW + 1).unwrap();
    assert_eq!(d.action.state, State::Sent);
    let again = decide(&mut l, &mut g, &s, "a1", Answer::AllowOnce, "g", NOW + 2);
    assert_eq!(again.err(), Some(ActionError::NotOpen));
    assert_eq!(s.0.load(Ordering::SeqCst), 1);
}

#[test]
fn the_owner_can_send_a_routine_draft_after_reading_it() {
    let dir = temp_dir();
    let (mut l, mut g) = stores(&dir);
    let s = counting();
    propose(&mut l, &g, &s, proposal("a1", Initiator::Routine), NOW).unwrap();
    let d = decide(&mut l, &mut g, &s, "a1", Answer::AllowOnce, "g", NOW + 1).unwrap();
    assert_eq!(d.action.state, State::Sent);
    assert_eq!(s.0.load(Ordering::SeqCst), 1);
}

#[test]
fn an_edit_changes_the_payload_and_its_key_and_keeps_the_card_open() {
    let dir = temp_dir();
    let (mut l, mut g) = stores(&dir);
    let s = counting();
    let (a, _) = propose(&mut l, &g, &s, proposal("a1", Initiator::Owner), NOW).unwrap();
    let edited = Payload::Text {
        text: "Changed".into(),
    };
    let d = decide(
        &mut l,
        &mut g,
        &s,
        "a1",
        Answer::Edit {
            payload: edited.clone(),
        },
        "g",
        NOW + 1,
    )
    .unwrap();
    assert_eq!(d.action.state, State::Pending);
    assert_eq!(d.action.payload, edited);
    assert_ne!(d.action.key, a.key);
    let bad = Payload::Mail {
        to: vec![],
        cc: vec![],
        subject: String::new(),
        body: String::new(),
        thread: None,
    };
    let e = decide(
        &mut l,
        &mut g,
        &s,
        "a1",
        Answer::Edit { payload: bad },
        "g",
        NOW + 2,
    );
    assert_eq!(e.err(), Some(ActionError::Unreadable));
    assert_eq!(s.0.load(Ordering::SeqCst), 0);
}

#[test]
fn three_denials_in_a_row_pause_the_bot() {
    let dir = temp_dir();
    let (mut l, mut g) = stores(&dir);
    let s = counting();
    let mut paused = Vec::new();
    for i in 0..3 {
        let mut p = proposal(&format!("a{i}"), Initiator::Owner);
        p.run = format!("run-{i}");
        propose(&mut l, &g, &s, p, NOW + i).unwrap();
        let d = decide(
            &mut l,
            &mut g,
            &s,
            &format!("a{i}"),
            Answer::Deny,
            "g",
            NOW + i,
        )
        .unwrap();
        paused.push(d.pause);
    }
    assert_eq!(paused, vec![false, false, true]);
}

#[test]
fn twenty_denials_in_a_day_pause_even_between_allows() {
    let mut d = Vec::new();
    for i in 0..20 {
        d.push((NOW + i, true));
        d.push((NOW + i, false));
    }
    assert!(denials_pause(&d, NOW + 100));
    assert!(!denials_pause(&d[..38], NOW + 100));
}

#[test]
fn the_shadow_week_keeps_every_send_a_draft() {
    let dir = temp_dir();
    let (mut l, mut g) = stores(&dir);
    grant_all_example(&mut g);
    let s = counting();
    let mut p = proposal("a1", Initiator::Owner);
    p.installed_at = NOW - DAY_MS;
    let (a, _) = propose(&mut l, &g, &s, p, NOW).unwrap();
    assert_eq!(a.state, State::Draft);
    assert_eq!(a.why, "shadow");
    assert_eq!(a.level, Level::Watch);
    assert_eq!(level(NOW - SHADOW_DAYS * DAY_MS, NOW), Level::Act);
    assert_eq!(s.0.load(Ordering::SeqCst), 0);
}

#[test]
fn a_tainted_private_run_needs_a_card_whatever_grants_exist() {
    let dir = temp_dir();
    let (mut l, mut g) = stores(&dir);
    grant_all_example(&mut g);
    let s = counting();
    let mut p = proposal("a1", Initiator::Owner);
    p.tainted = true;
    p.private = true;
    let (a, _) = propose(&mut l, &g, &s, p, NOW).unwrap();
    assert_eq!(a.state, State::Pending);
    assert!(a.expires.is_some());
}

#[test]
fn a_send_without_a_plan_is_refused() {
    let dir = temp_dir();
    let (mut l, g) = stores(&dir);
    let mut p = proposal("a1", Initiator::Owner);
    p.plan = "  ".into();
    let e = propose(&mut l, &g, &NoConnector, p, NOW);
    assert_eq!(e.err(), Some(ActionError::PlanNeeded));
    assert!(plan_ok(Class::Read, "").is_ok());
    assert!(plan_ok(Class::Destroy, "").is_err());
}

#[test]
fn an_unreadable_payload_is_denied_not_asked() {
    let dir = temp_dir();
    let (mut l, g) = stores(&dir);
    let mut p = proposal("a1", Initiator::Owner);
    p.payload = Payload::Mail {
        to: vec!["not an address".into()],
        cc: vec![],
        subject: "x".into(),
        body: "y".into(),
        thread: None,
    };
    let e = propose(&mut l, &g, &NoConnector, p, NOW);
    assert_eq!(e.err(), Some(ActionError::Unreadable));
    assert!(l.rows().is_empty());
}

#[test]
fn a_failed_connector_closes_the_action_with_a_reason() {
    let dir = temp_dir();
    let (mut l, mut g) = stores(&dir);
    propose(
        &mut l,
        &g,
        &NoConnector,
        proposal("a1", Initiator::Owner),
        NOW,
    )
    .unwrap();
    let d = decide(
        &mut l,
        &mut g,
        &NoConnector,
        "a1",
        Answer::AllowOnce,
        "g",
        NOW,
    )
    .unwrap();
    assert_eq!(d.action.state, State::Failed);
    assert_eq!(d.action.why, "no_connector");
}

#[test]
fn grants_are_narrow_short_and_never_for_destroy_or_spend() {
    let g = |class, target: &str, days: i64| {
        new_grant(
            "g",
            "gmail.send",
            class,
            target,
            NOW + days * DAY_MS,
            None,
            NOW,
        )
    };
    assert_eq!(
        g(Class::Destroy, "a@b.com", 1).err(),
        Some(ActionError::NotGrantable)
    );
    assert_eq!(
        g(Class::Spend, "a@b.com", 1).err(),
        Some(ActionError::NotGrantable)
    );
    assert_eq!(g(Class::Send, "*", 1).err(), Some(ActionError::TooWide));
    assert_eq!(g(Class::Send, "*@*", 1).err(), Some(ActionError::TooWide));
    assert_eq!(
        g(Class::Send, "*@example.com", 15).err(),
        Some(ActionError::TooLong)
    );
    assert!(g(Class::Send, "*@example.com", 14).is_ok());
    assert!(g(Class::Read, "notion:tasks", 90).is_ok());
    assert_eq!(
        g(Class::Send, "*@example.com", 0).err(),
        Some(ActionError::Past)
    );
}

#[test]
fn an_allow_in_this_chat_grant_covers_only_that_chat() {
    let dir = temp_dir();
    let (mut l, mut g) = stores(&dir);
    let s = counting();
    propose(&mut l, &g, &s, proposal("a1", Initiator::Owner), NOW).unwrap();
    let d = decide(&mut l, &mut g, &s, "a1", Answer::AllowChat, "g1", NOW).unwrap();
    let grant = d.grant.unwrap();
    assert!(grant.covers(
        "gmail.send",
        Class::Send,
        "ann@example.com",
        Some("chat-1"),
        NOW
    ));
    assert!(!grant.covers(
        "gmail.send",
        Class::Send,
        "ann@example.com",
        Some("chat-2"),
        NOW
    ));
    assert!(!grant.covers("gmail.send", Class::Send, "ann@example.com", None, NOW));
    assert!(!grant.covers(
        "gmail.send",
        Class::Send,
        "ann@example.com",
        Some("chat-1"),
        NOW + DAY_MS
    ));
}

#[test]
fn an_always_grant_must_cover_the_target_it_was_raised_for() {
    let dir = temp_dir();
    let (mut l, mut g) = stores(&dir);
    let s = counting();
    propose(&mut l, &g, &s, proposal("a1", Initiator::Owner), NOW).unwrap();
    let wrong = Answer::Always {
        target: "*@other.org".into(),
        until: NOW + DAY_MS,
    };
    assert_eq!(
        decide(&mut l, &mut g, &s, "a1", wrong, "g1", NOW).err(),
        Some(ActionError::Target)
    );
    let right = Answer::Always {
        target: "*@example.com".into(),
        until: NOW + DAY_MS,
    };
    let d = decide(&mut l, &mut g, &s, "a1", right, "g1", NOW).unwrap();
    assert_eq!(d.action.state, State::Sent);
    assert_eq!(g.live(NOW).len(), 1);
    assert_eq!(g.revoke("g1").unwrap().map(|x| x.id), Some("g1".into()));
    assert!(g.live(NOW).is_empty());
}

#[test]
fn patterns_match_case_blind_with_stars() {
    assert!(pattern_matches("*@workflow.com.vn", "Ann@Workflow.com.vn"));
    assert!(!pattern_matches(
        "*@workflow.com.vn",
        "ann@workflow.com.vn.evil.example"
    ));
    assert!(pattern_matches("notion:tasks/*", "notion:tasks/row-1"));
    assert!(!pattern_matches("a@b.com", "xa@b.com"));
}

#[test]
fn an_unknown_class_is_a_send() {
    assert_eq!(Class::parse("post"), Class::Send);
    assert_eq!(Class::parse("draft"), Class::Draft);
}

#[test]
fn the_judge_is_never_of_the_writers_family() {
    let pool: Vec<String> = ["claude-opus", "gpt-6.2-sol", "gemini-4-carbon"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(
        pick_judge("claude-sonnet", &pool).as_deref(),
        Some("gpt-6.2-sol")
    );
    assert_eq!(pick_judge("gpt-6", &pool).as_deref(), Some("claude-opus"));
    let same: Vec<String> = vec!["claude-opus".into(), "fable".into()];
    assert_eq!(pick_judge("claude-sonnet", &same), None);
    assert_eq!(pick_judge("mystery-model", &pool), None);
    for writer in ["claude-x", "gpt-x", "gemini-x"] {
        if let Some(j) = pick_judge(writer, &pool) {
            assert_ne!(family_of(&j), family_of(writer));
        }
    }
}

#[test]
fn a_judge_verdict_never_changes_the_state() {
    let dir = temp_dir();
    let (mut l, g) = stores(&dir);
    let (a, _) = propose(
        &mut l,
        &g,
        &NoConnector,
        proposal("a1", Initiator::Routine),
        NOW,
    )
    .unwrap();
    assert!(wants_judge(&a));
    let v = Verdict {
        judge: "gpt-6".into(),
        family: "openai".into(),
        issues: 0,
        notes: vec![],
    };
    let j = l.judged("a1", Some(v), NOW).unwrap();
    assert_eq!(j.state, State::Draft);
    assert!(j.judged);
    let n = l.judged("a1", None, NOW).unwrap();
    assert!(!n.judged);
    assert_eq!(n.state, State::Draft);
}
