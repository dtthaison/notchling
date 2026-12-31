use super::brain::Choice;
use super::home_tests::{installed, load, temp_dir};
use super::session::{
    budget_of, SessionPlan, IDLE_MS, REBUILD_BUDGET, REBUILD_CAP, REBUILD_CUT, REBUILD_HEAD,
    REBUILT_NOTE, RENEWED_NOTE,
};
use super::turns::{conversation_path, BrainEvent, Conversation, FakeSpawner, TurnError};
use super::{check_run, Pins};

fn rig() -> (std::path::PathBuf, super::BotHome, Pins) {
    let data = temp_dir();
    installed(&data);
    let (home, st) = load(&data, "Personal", "assistant").expect("load");
    let pins = check_run(&home, &st, "opus", "high").expect("pins");
    (data, home, pins)
}

fn answered(
    c: &mut Conversation,
    id: &str,
    text: &str,
    reply: &str,
    session: &str,
    pins: &Pins,
    at: i64,
) {
    c.begin(id, text, pins, at).expect("begin");
    c.feed(
        id,
        BrainEvent::Accepted {
            session: Some(session.into()),
        },
        at,
    )
    .expect("accept");
    c.feed(id, BrainEvent::Text(reply.into()), at)
        .expect("text");
    c.feed(id, BrainEvent::Done, at + 1).expect("done");
}

#[test]
fn a_conversation_resumes_its_session_inside_a_day() {
    let (data, home, pins) = rig();
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    answered(&mut c, "t1", "hi", "Hello.", "s1", &pins, 10);
    let t2 = c
        .begin("t2", "more", &pins, 10 + IDLE_MS - 10)
        .expect("begin");
    assert_eq!(c.plan(&t2, 1000), SessionPlan::Resume("s1".into()));
}

#[test]
fn a_day_idle_starts_a_new_session_with_nothing_carried() {
    let (data, home, pins) = rig();
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    answered(&mut c, "t1", "hi", "Hello.", "s1", &pins, 10);
    assert_eq!(c.current(11 + IDLE_MS - 1).len(), 1);
    assert!(c.current(11 + IDLE_MS).is_empty());
    let t2 = c.begin("t2", "more", &pins, 11 + IDLE_MS).expect("begin");
    assert_eq!(c.plan(&t2, 1000), SessionPlan::Fresh);
    assert_eq!(c.current(11 + IDLE_MS).len(), 1);
}

#[test]
fn new_chat_starts_a_new_session_and_survives_a_reopen() {
    let (data, home, pins) = rig();
    let path = conversation_path(&data, &home);
    {
        let mut c = Conversation::open(path.clone(), 1).expect("open");
        answered(&mut c, "t1", "hi", "Hello.", "s1", &pins, 10);
        c.new_chat(20).expect("new chat");
        assert!(c.current(21).is_empty());
    }
    let mut c = Conversation::open(path, 30).expect("reopen");
    assert!(c.current(31).is_empty());
    assert_eq!(c.turns().len(), 1);
    let t2 = c.begin("t2", "more", &pins, 40).expect("begin");
    assert_eq!(c.plan(&t2, 1000), SessionPlan::Fresh);
}

#[test]
fn new_chat_waits_for_the_running_turn() {
    let (data, home, pins) = rig();
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    c.begin("t1", "x", &pins, 1).expect("begin");
    assert_eq!(c.new_chat(2), Err(TurnError::Busy));
}

#[test]
fn a_lost_session_is_rebuilt_from_the_transcript_and_says_so() {
    let (data, home, pins) = rig();
    let fake = FakeSpawner::new(vec![vec![
        BrainEvent::Accepted {
            session: Some("s2".into()),
        },
        BrainEvent::Text("Back.".into()),
        BrainEvent::Done,
    ]]);
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    answered(&mut c, "t1", "first", "One.", "s1", &pins, 10);
    c.begin("t2", "second", &pins, 20).expect("begin");
    c.feed("t2", BrainEvent::Lost, 21).expect("lost");
    let t3 = c.begin("t3", "third", &pins, 30).expect("begin");
    let t3 = c
        .drive(&fake, &home, "assistant", &t3, &|| 31)
        .expect("drive");
    assert_eq!(t3.note.as_deref(), Some(REBUILT_NOTE));
    let (prompt, resume) = fake.sent()[0].clone();
    assert_eq!(resume, None);
    assert!(prompt.starts_with(REBUILD_HEAD));
    assert!(prompt.contains("first"));
    assert!(prompt.contains("One."));
    assert!(prompt.ends_with("third"));
    assert!(!prompt.contains(REBUILD_CUT));
}

#[test]
fn a_changed_config_hash_rebuilds_inside_the_byte_budget_newest_first() {
    let (data, home, pins) = rig();
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    answered(
        &mut c,
        "t1",
        "old question",
        &"a".repeat(200),
        "s1",
        &pins,
        10,
    );
    answered(&mut c, "t2", "new question", "Short.", "s1", &pins, 20);
    let mut changed = pins.clone();
    changed.config_hash = "other".into();
    let t3 = c.begin("t3", "now", &changed, 30).expect("begin");
    let SessionPlan::Rebuild {
        prompt, kept, left, ..
    } = c.plan(&t3, 100)
    else {
        panic!("expected a rebuild");
    };
    assert_eq!((kept, left), (1, 1));
    assert!(prompt.contains(REBUILD_CUT));
    assert!(prompt.contains("new question"));
    assert!(!prompt.contains("old question"));
}

#[test]
fn nothing_shown_before_means_a_fresh_session_not_a_rebuild() {
    let (data, home, pins) = rig();
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    c.begin("t1", "x", &pins, 1).expect("begin");
    c.feed(
        "t1",
        BrainEvent::Refused {
            reason: "limit".into(),
        },
        2,
    )
    .expect("refused");
    let mut changed = pins.clone();
    changed.config_hash = "other".into();
    let t2 = c.begin("t2", "y", &changed, 3).expect("begin");
    assert_eq!(c.plan(&t2, 1000), SessionPlan::Fresh);
}

#[test]
fn the_brain_of_a_turn_is_kept_and_read_back() {
    let (data, home, pins) = rig();
    let path = conversation_path(&data, &home);
    {
        let mut c = Conversation::open(path.clone(), 1).expect("open");
        answered(&mut c, "t1", "hi", "Hello.", "s1", &pins, 10);
        c.set_brain("t1", &codex_a(), Some(("claude:work".into(), Some(99))))
            .expect("brain");
    }
    let c = Conversation::open(path, 20).expect("reopen");
    assert_eq!(c.last_brain(), Some("codex:a"));
    assert_eq!(c.turns()[0].moved_from.as_deref(), Some("claude:work"));
    assert_eq!(c.turns()[0].moved_until, Some(99));
}

fn codex_a() -> Choice {
    Choice {
        tool: "codex".into(),
        account: "a".into(),
        model: "m".into(),
        effort: "high".into(),
        window: Some(1000),
    }
}

fn claude_work() -> Choice {
    Choice {
        tool: "claude".into(),
        account: "work".into(),
        ..codex_a()
    }
}

#[test]
fn a_session_written_by_another_brain_is_not_resumed() {
    let (data, home, pins) = rig();
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    answered(&mut c, "t1", "hi", "Hello.", "s1", &pins, 10);
    c.set_brain("t1", &claude_work(), None).expect("brain");
    c.begin("t2", "more", &pins, 20).expect("begin");
    let same = c.set_brain("t2", &claude_work(), None).expect("brain");
    assert_eq!(c.plan(&same, 1000), SessionPlan::Resume("s1".into()));
    let other = c.set_brain("t2", &codex_a(), None).expect("brain");
    assert!(matches!(c.plan(&other, 1000), SessionPlan::Rebuild { .. }));
}

#[test]
fn a_turn_passed_on_takes_the_next_pins_session_and_says_nothing_of_the_refused_one() {
    let (data, home, pins) = rig();
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    answered(&mut c, "t1", "hi", "Hello.", "s1", &pins, 10);
    c.set_brain("t1", &claude_work(), None).expect("brain");
    c.begin("t2", "more", &pins, 20).expect("begin");
    c.set_brain("t2", &codex_a(), Some(("claude:work".into(), None)))
        .expect("brain");
    c.mark("t2", "rebuilt").expect("mark");
    let next = c.pass_on("t2", &claude_work()).expect("pass on");
    assert_eq!(next.brain.as_deref(), Some("claude:work"));
    assert_eq!(next.pick, Some(claude_work()));
    assert!(!next.back);
    assert_eq!(next.note, None);
    assert_eq!(c.plan(&next, 1000), SessionPlan::Resume("s1".into()));
}

#[test]
fn going_back_is_only_after_a_move_in_the_current_conversation() {
    let (data, home, pins) = rig();
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    answered(&mut c, "t1", "hi", "Hello.", "s1", &pins, 10);
    c.set_brain("t1", &codex_a(), None).expect("brain");
    assert_eq!(c.last_brain(), Some("codex:a"));
    assert_eq!(c.moved_brain(20), None);
    answered(&mut c, "t2", "more", "Ok.", "s2", &pins, 20);
    c.set_brain("t2", &codex_a(), Some(("claude:work".into(), Some(99))))
        .expect("brain");
    assert_eq!(c.moved_brain(30), Some("codex:a"));
    c.new_chat(40).expect("new chat");
    assert_eq!(c.moved_brain(50), None);
    answered(&mut c, "t3", "x", "Ok.", "s3", &pins, 60);
    c.set_brain("t3", &codex_a(), Some(("claude:work".into(), Some(99))))
        .expect("brain");
    answered(&mut c, "t4", "y", "Ok.", "s4", &pins, 70);
    c.set_brain("t4", &claude_work(), Some(("codex:a".into(), None)))
        .expect("brain");
    assert_eq!(c.moved_brain(80), None);
}

#[test]
fn the_budget_is_half_the_window_and_a_session_near_its_window_is_renewed() {
    assert_eq!(budget_of(Some(1000)), 2000);
    assert_eq!(budget_of(None), REBUILD_BUDGET);
    assert_eq!(budget_of(Some(1_000_000)), REBUILD_CAP);
    assert_eq!(budget_of(Some(u64::MAX)), REBUILD_CAP);
    let (data, home, pins) = rig();
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    answered(&mut c, "t1", "hi", "Hello.", "s1", &pins, 10);
    let t2 = c.begin("t2", "more", &pins, 20).expect("begin");
    assert_eq!(c.plan_in(&t2, Some(1000)), SessionPlan::Resume("s1".into()));
    c.stop("t2", 21).expect("stop");
    let t3 = c.begin("t3", "again", &pins, 30).expect("begin");
    c.feed(
        "t3",
        BrainEvent::Accepted {
            session: Some("s1".into()),
        },
        31,
    )
    .expect("accept");
    c.feed(
        "t3",
        BrainEvent::Usage {
            context_tokens: 850,
        },
        32,
    )
    .expect("usage");
    c.feed("t3", BrainEvent::Text("Ok.".into()), 33)
        .expect("text");
    c.feed("t3", BrainEvent::Done, 34).expect("done");
    let t4 = c.begin("t4", "last", &pins, 40).expect("begin");
    let SessionPlan::Rebuild { prompt, note, .. } = c.plan_in(&t4, Some(1000)) else {
        panic!("expected a renewed session");
    };
    assert_eq!(note, RENEWED_NOTE);
    assert!(prompt.ends_with("last"));
    assert_eq!(
        c.plan_in(&t4, Some(100_000)),
        SessionPlan::Resume("s1".into())
    );
    assert_eq!(t3.text, "again");
}
