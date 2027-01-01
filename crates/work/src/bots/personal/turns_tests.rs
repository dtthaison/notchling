use super::brain::Choice;
use super::home_tests::{installed, load, store, temp_dir};
use super::turns::{
    conversation_path, BrainEvent, Conversation, FakeSpawner, Phase, Turn, TurnError, TurnState,
    RESTART_LINE,
};
use super::{check_run, Pins};

fn rig() -> (std::path::PathBuf, super::BotHome, Pins) {
    let data = temp_dir();
    installed(&data);
    let (home, st) = load(&data, "Personal", "assistant").expect("load");
    let pins = check_run(&home, &st, "opus", "high").expect("pins");
    (data, home, pins)
}

fn clock() -> i64 {
    5_000
}

#[test]
fn a_turn_answers_and_resumes_its_session_next_time() {
    let (data, home, pins) = rig();
    let fake = FakeSpawner::new(vec![
        vec![
            BrainEvent::Accepted {
                session: Some("s1".into()),
            },
            BrainEvent::Activity,
            BrainEvent::Text("Hello.".into()),
            BrainEvent::Done,
        ],
        vec![
            BrainEvent::Accepted {
                session: Some("s1".into()),
            },
            BrainEvent::Text("Again.".into()),
            BrainEvent::Done,
        ],
    ]);
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    let t = c.begin("t1", "hi", &pins, 1).expect("begin");
    let t = c
        .drive(&fake, &home, "assistant", &t, &clock)
        .expect("drive");
    assert_eq!(t.state, TurnState::Answered);
    assert_eq!(t.visible_reply(), "Hello.");
    let t2 = c.begin("t2", "more", &pins, 2).expect("begin");
    c.drive(&fake, &home, "assistant", &t2, &clock)
        .expect("drive");
    let sent = fake.sent();
    assert_eq!(sent[0], ("hi".to_string(), None));
    assert_eq!(sent[1], ("more".to_string(), Some("s1".to_string())));
}

#[test]
fn a_restart_mid_turn_ends_interrupted_and_is_never_resent() {
    let (data, home, pins) = rig();
    let path = conversation_path(&data, &home);
    {
        let mut c = Conversation::open(path.clone(), 1).expect("open");
        c.begin("t1", "book the table", &pins, 1).expect("begin");
        c.feed(
            "t1",
            BrainEvent::Accepted {
                session: Some("s1".into()),
            },
            2,
        )
        .expect("feed");
    }
    let mut c = Conversation::open(path.clone(), 10).expect("reopen");
    let t = c.get("t1").expect("turn").clone();
    assert_eq!(t.state, TurnState::Interrupted);
    assert_eq!(t.phase, Phase::AfterAccept);
    assert_eq!(t.ended, Some(10));
    assert_eq!(
        c.replay("t1", "t1b", &pins, 11),
        Err(TurnError::NotReplayable)
    );
    let next = c.begin("t2", "and the cake", &pins, 12).expect("begin");
    assert!(next.sent.starts_with(RESTART_LINE));
    assert!(next.sent.ends_with("and the cake"));
    assert_eq!(next.text, "and the cake");
    let again = Conversation::open(path, 20).expect("reopen");
    assert_eq!(again.turns().len(), 2);
    assert_eq!(
        again.get("t2").map(|t| t.state),
        Some(TurnState::Interrupted)
    );
}

#[test]
fn an_accepted_prompt_is_never_sent_twice_over_a_fake_driver() {
    let (data, home, pins) = rig();
    let fake = FakeSpawner::new(vec![vec![
        BrainEvent::Accepted { session: None },
        BrainEvent::Limit { reset_at: Some(9) },
    ]]);
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    let t = c.begin("t1", "send it", &pins, 1).expect("begin");
    let t = c
        .drive(&fake, &home, "assistant", &t, &clock)
        .expect("drive");
    assert_eq!(t.state, TurnState::Parked);
    assert_eq!(t.reset_at, Some(9));
    assert_eq!(
        c.replay("t1", "t1b", &pins, 2),
        Err(TurnError::NotReplayable)
    );
    assert_eq!(c.turns().len(), 1);
    assert!(c.get("t1b").is_none());
}

#[test]
fn a_turn_nothing_accepted_is_not_counted_and_one_that_ran_is() {
    let (data, home, pins) = rig();
    let limit = || BrainEvent::Limit { reset_at: None };
    let refused = BrainEvent::Refused {
        reason: "signed_out".into(),
    };
    let fake = FakeSpawner::new(vec![
        vec![limit()],
        vec![refused],
        vec![BrainEvent::Accepted { session: None }, limit()],
        vec![BrainEvent::Failed { reason: "x".into() }],
    ]);
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    for (id, counted) in [("t1", 0), ("t2", 0), ("t3", 1), ("t4", 2)] {
        let t = c.begin(id, "x", &pins, 1).expect("begin");
        c.drive(&fake, &home, "assistant", &t, &clock)
            .expect("drive");
        assert_eq!(c.counted_since(0), counted, "{id}");
    }
}

#[test]
fn an_unknown_state_is_not_replayed() {
    let (data, home, pins) = rig();
    let fake = FakeSpawner::new(vec![vec![
        BrainEvent::Activity,
        BrainEvent::Limit { reset_at: None },
    ]]);
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    let t = c.begin("t1", "x", &pins, 1).expect("begin");
    let t = c
        .drive(&fake, &home, "assistant", &t, &clock)
        .expect("drive");
    assert_eq!(t.phase, Phase::Unknown);
    assert_eq!(t.state, TurnState::Interrupted);
    assert_eq!(
        c.replay("t1", "t2", &pins, 2),
        Err(TurnError::NotReplayable)
    );
}

#[test]
fn a_refusal_before_activity_shows_nothing_and_may_start_again() {
    let (data, home, pins) = rig();
    let fake = FakeSpawner::new(vec![
        vec![BrainEvent::Refused {
            reason: "no_credential".into(),
        }],
        vec![
            BrainEvent::Accepted { session: None },
            BrainEvent::Text("Done.".into()),
            BrainEvent::Done,
        ],
    ]);
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    let t = c.begin("t1", "x", &pins, 1).expect("begin");
    let t = c
        .drive(&fake, &home, "assistant", &t, &clock)
        .expect("drive");
    assert_eq!(t.state, TurnState::Refused);
    assert!(!t.shown());
    assert_eq!(t.visible_reply(), "");
    let again = c.replay("t1", "t2", &pins, 2).expect("replay");
    let again = c
        .drive(&fake, &home, "assistant", &again, &clock)
        .expect("drive");
    assert_eq!(again.state, TurnState::Answered);
    assert_eq!(fake.sent()[1].0, "x");
}

#[test]
fn events_are_held_until_the_first_activity() {
    let (data, home, pins) = rig();
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    c.begin("t1", "x", &pins, 1).expect("begin");
    let t = c
        .feed("t1", BrainEvent::Accepted { session: None }, 2)
        .expect("feed");
    assert!(!t.shown());
    let t = c
        .feed("t1", BrainEvent::Text("hi".into()), 3)
        .expect("feed");
    assert!(t.shown());
    assert_eq!(t.visible_reply(), "hi");
}

#[test]
fn a_soul_change_rebuilds_the_session() {
    let (data, home, pins) = rig();
    let fake = FakeSpawner::new(vec![
        vec![
            BrainEvent::Accepted {
                session: Some("s1".into()),
            },
            BrainEvent::Done,
        ],
        vec![
            BrainEvent::Accepted {
                session: Some("s2".into()),
            },
            BrainEvent::Done,
        ],
    ]);
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    let t = c.begin("t1", "x", &pins, 1).expect("begin");
    c.drive(&fake, &home, "assistant", &t, &clock)
        .expect("drive");
    let (_, mut st) = load(&data, "Personal", "assistant").expect("load");
    let blue = super::soul::ASSISTANT_SOUL.replace("colour: teal", "colour: blue");
    super::apply_soul(&store(&data), &home, &mut st, &blue, "owner", 2, &[]).expect("apply");
    let pins2 = check_run(&home, &st, "opus", "high").expect("pins");
    let t2 = c.begin("t2", "y", &pins2, 3).expect("begin");
    c.drive(&fake, &home, "assistant", &t2, &clock)
        .expect("drive");
    assert_eq!(fake.sent()[1].1, None);
}

#[test]
fn one_turn_at_a_time_and_stop_interrupts() {
    let (data, home, pins) = rig();
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    c.begin("t1", "x", &pins, 1).expect("begin");
    assert_eq!(c.begin("t2", "y", &pins, 2).err(), Some(TurnError::Busy));
    let t = c.stop("t1", 3).expect("stop");
    assert_eq!(t.state, TurnState::Interrupted);
    assert!(c.begin("t2", "y", &pins, 4).is_ok());
}

#[test]
fn a_brain_that_exits_without_done_fails_the_turn() {
    let (data, home, pins) = rig();
    let fake = FakeSpawner::new(vec![vec![BrainEvent::Accepted { session: None }]]);
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    let t = c.begin("t1", "x", &pins, 1).expect("begin");
    let t = c
        .drive(&fake, &home, "assistant", &t, &clock)
        .expect("drive");
    assert_eq!(t.state, TurnState::Failed);
}

#[test]
fn a_stop_sends_no_restart_line_and_a_lost_session_is_not_resumed() {
    let (data, home, pins) = rig();
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    c.begin("t1", "a", &pins, 1).expect("begin");
    c.feed(
        "t1",
        BrainEvent::Accepted {
            session: Some("s".into()),
        },
        2,
    )
    .expect("feed");
    c.stop("t1", 3).expect("stop");
    let t2 = c.begin("t2", "b", &pins, 4).expect("begin");
    assert_eq!(t2.sent, "b");
    assert_eq!(c.resume_for(&t2).as_deref(), Some("s"));
    c.feed("t2", BrainEvent::Lost, 5).expect("lost");
    let t3 = c.begin("t3", "c", &pins, 6).expect("begin");
    assert_eq!(c.resume_for(&t3), None);
}

#[test]
fn text_events_stay_in_memory_and_the_log_is_outside_the_home() {
    let (data, home, pins) = rig();
    let path = conversation_path(&data, &home);
    assert!(!path.starts_with(home.root()));
    assert!(path.ends_with("turns.jsonl"));
    let mut c = Conversation::open(path.clone(), 1).expect("open");
    c.begin_as("t1", "hi", &pins, 1, Some("agent"))
        .expect("begin");
    c.feed("t1", BrainEvent::Accepted { session: None }, 2)
        .expect("accept");
    c.feed("t1", BrainEvent::Text("a".into()), 3).expect("text");
    let lines = || {
        std::fs::read_to_string(&path)
            .expect("read")
            .lines()
            .count()
    };
    let after_first = lines();
    for _ in 0..5 {
        c.feed("t1", BrainEvent::Text("b".into()), 4).expect("text");
    }
    assert_eq!(lines(), after_first);
    assert_eq!(c.get("t1").map(|t| t.reply.as_str()), Some("abbbbb"));
    c.feed("t1", BrainEvent::Done, 5).expect("done");
    let again = Conversation::open(path.clone(), 6).expect("reopen");
    let t = again.get("t1").expect("turn");
    assert_eq!(t.reply, "abbbbb");
    assert_eq!(t.initiator.as_deref(), Some("agent"));
}

fn pick(account: &str) -> Choice {
    Choice {
        tool: "claude".into(),
        account: account.into(),
        model: "m".into(),
        effort: "high".into(),
        window: None,
    }
}

#[test]
fn a_turn_ends_in_memory_when_its_log_cannot_be_written() {
    let (data, home, pins) = rig();
    let path = conversation_path(&data, &home);
    let mut c = Conversation::open(path.clone(), 1).expect("open");
    for (id, now) in [("t1", 1), ("t2", 10), ("t3", 20)] {
        c.begin(id, "x", &pins, now).expect("begin");
        std::fs::rename(&path, path.with_extension("kept")).expect("move the log");
        std::fs::create_dir(&path).expect("a folder where the log goes");
        c.set_brain(id, &pick("home"), None).expect("a brain");
        let passed = c.pass_on(id, &pick("work")).expect("the next brain");
        assert_eq!(passed.brain.as_deref(), Some("claude:work"));
        let session = Some("s".to_string());
        c.feed(id, BrainEvent::Accepted { session }, now + 1)
            .expect("a session");
        let ended = match id {
            "t1" => c.fail(id, "guard_unsaved", now + 2),
            "t2" => c.stop(id, now + 2),
            _ => c.feed(id, BrainEvent::Done, now + 2),
        };
        let ended = ended.expect("ended all the same");
        assert_ne!(ended.state, TurnState::Running);
        assert_eq!(ended.session.as_deref(), Some("s"));
        assert_eq!(c.get(id), Some(&ended));
        assert!(c.running().is_none(), "{id}");
        std::fs::remove_dir(&path).expect("remove the folder");
        std::fs::rename(path.with_extension("kept"), &path).expect("log back");
    }
    assert_eq!(
        c.get("t1").and_then(|t| t.reason.as_deref()),
        Some("guard_unsaved")
    );
}

fn logged(path: &std::path::Path, id: &str) -> Vec<Turn> {
    std::fs::read_to_string(path)
        .expect("log")
        .lines()
        .filter_map(|l| serde_json::from_str::<Turn>(l).ok())
        .filter(|t| t.id == id)
        .collect()
}

#[test]
fn a_turn_kept_in_memory_is_written_once_when_there_is_room() {
    let (data, home, pins) = rig();
    let path = conversation_path(&data, &home);
    let mut c = Conversation::open(path.clone(), 1).expect("open");
    c.begin("t1", "x", &pins, 1).expect("begin");
    std::fs::rename(&path, path.with_extension("kept")).expect("move the log");
    std::fs::create_dir(&path).expect("a folder where the log goes");
    c.feed("t1", BrainEvent::Text("the reply".into()), 2)
        .expect("text");
    c.feed("t1", BrainEvent::Done, 3).expect("done");
    assert!(c.begin("t2", "y", &pins, 4).is_err(), "still no room");
    std::fs::remove_dir(&path).expect("remove the folder");
    std::fs::rename(path.with_extension("kept"), &path).expect("log back");
    c.begin("t2", "y", &pins, 5).expect("room again");
    c.feed("t2", BrainEvent::Done, 6).expect("done");
    let kept = logged(&path, "t1");
    assert_eq!(kept.len(), 2, "begun, then ended once: {kept:?}");
    let again = Conversation::open(path, 7).expect("after a restart");
    let t = again.get("t1").expect("t1");
    assert_eq!(t.state, TurnState::Answered);
    assert_eq!(t.reply, "the reply");
    assert_eq!(again.turns().len(), 2);
}

#[test]
fn a_forgotten_turn_that_was_only_in_memory_does_not_come_back() {
    let (data, home, pins) = rig();
    let path = conversation_path(&data, &home);
    let mut c = Conversation::open(path.clone(), 1).expect("open");
    c.begin("t1", "x", &pins, 1).expect("begin");
    std::fs::rename(&path, path.with_extension("kept")).expect("move the log");
    std::fs::create_dir(&path).expect("a folder where the log goes");
    c.feed("t1", BrainEvent::Done, 2).expect("done");
    std::fs::remove_dir(&path).expect("remove the folder");
    std::fs::rename(path.with_extension("kept"), &path).expect("log back");
    assert_eq!(c.forget_turns("t1", 1), Ok(1));
    c.begin("t2", "y", &pins, 3).expect("begin");
    assert!(logged(&path, "t1").is_empty());
}

#[test]
fn a_half_written_line_is_ended_before_the_next() {
    for half in [
        b"{\"id\":\"t0\",\"tex".as_slice(),
        b"{\"id\":\"t0\",\"text\":\"\xe1\xba".as_slice(),
    ] {
        let (data, home, pins) = rig();
        let path = conversation_path(&data, &home);
        std::fs::create_dir_all(path.parent().expect("folder")).expect("dir");
        std::fs::write(&path, half).expect("half a line");
        let mut c = Conversation::open(path.clone(), 1).expect("open");
        c.begin("t1", "x", &pins, 1).expect("begin");
        c.feed("t1", BrainEvent::Done, 2).expect("done");
        let mut again = Conversation::open(path.clone(), 3).expect("again");
        assert_eq!(
            again.get("t1").map(|t| t.state),
            Some(TurnState::Answered),
            "{half:?}"
        );
        again.begin("t2", "y", &pins, 4).expect("begin");
        again.feed("t2", BrainEvent::Done, 5).expect("done");
        assert_eq!(again.forget_turns("t1", 1), Ok(1));
        let left = Conversation::open(path, 6).expect("left");
        assert_eq!(left.turns().len(), 1, "{half:?}");
    }
}

#[test]
fn a_message_with_a_picture_goes_on_when_its_log_can_not_be_written() {
    let (data, home, pins) = rig();
    let path = conversation_path(&data, &home);
    let mut c = Conversation::open(path.clone(), 1).expect("open");
    c.begin("t1", "look", &pins, 1).expect("begin");
    std::fs::rename(&path, path.with_extension("kept")).expect("move the log");
    std::fs::create_dir(&path).expect("a folder where the log goes");
    let with = c.set_media("t1", &["m1".to_string()], "assistant");
    assert_eq!(with.expect("the picture is on it").media, ["m1"]);
    c.feed("t1", BrainEvent::Done, 2).expect("done");
    std::fs::remove_dir(&path).expect("remove the folder");
    std::fs::rename(path.with_extension("kept"), &path).expect("log back");
    c.begin("t2", "next", &pins, 3).expect("the next message");
    assert_eq!(logged(&path, "t1").last().map(|t| t.media.len()), Some(1));
}
