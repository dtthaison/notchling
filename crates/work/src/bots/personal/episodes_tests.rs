use super::episodes::{ended_ranges, Episode, EpisodeError, Episodes, KEEP_DAYS, MARK_TAINTED};
use super::home_tests::{installed, load, temp_dir};
use super::session::IDLE_MS;
use super::taint::RunMarks;
use super::turns::{conversation_path, BrainEvent, Conversation, Turn};
use super::{check_run, BotHome, Pins};

const DAY: i64 = 86_400_000;

#[test]
fn an_older_episode_without_marks_counts_as_both_and_a_clean_one_stays_clean() {
    let older = r#"{"id":"chat-t1","source":"chat:t1","when":1,"ended":2,"turns":2,"summary":"Planned the week."}"#;
    let read: Episode = serde_json::from_str(older).expect("older row");
    assert_eq!(RunMarks::from_marks(&read.marks), RunMarks::GUARDED);
    let clean = Episode {
        marks: Vec::new(),
        ..read
    };
    let saved = serde_json::to_string(&clean).expect("save");
    let back: Episode = serde_json::from_str(&saved).expect("read back");
    assert!(back.marks.is_empty());
}

fn rig() -> (std::path::PathBuf, BotHome, Pins) {
    let data = temp_dir();
    installed(&data);
    let (home, st) = load(&data, "Personal", "assistant").expect("load");
    let pins = check_run(&home, &st, "opus", "high").expect("pins");
    (data, home, pins)
}

fn turn(c: &mut Conversation, pins: &Pins, id: &str, text: &str, reply: &str, at: i64) {
    c.begin(id, text, pins, at).expect("begin");
    c.feed(
        id,
        BrainEvent::Accepted {
            session: Some("s1".into()),
        },
        at,
    )
    .expect("accept");
    c.feed(id, BrainEvent::Activity, at).expect("activity");
    c.feed(id, BrainEvent::Text(reply.into()), at)
        .expect("text");
    c.feed(id, BrainEvent::Done, at + 1).expect("done");
}

fn tainted(turns: &[Turn]) -> Vec<String> {
    if turns.iter().any(|t| t.text.contains("web")) {
        vec![MARK_TAINTED.to_string()]
    } else {
        Vec::new()
    }
}

#[test]
fn an_episode_is_written_once_per_ended_conversation_and_keeps_its_marks() {
    let (data, home, pins) = rig();
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    turn(
        &mut c,
        &pins,
        "t1",
        "Read this web page",
        "It says hello.",
        10,
    );
    turn(&mut c, &pins, "t2", "Thanks", "Any time.", 20);
    let eps = Episodes::new(&home);
    assert!(eps
        .record_ended(&c, &tainted, 30)
        .expect("record")
        .is_empty());
    turn(&mut c, &pins, "t3", "New day", "Morning.", 21 + IDLE_MS);
    let first = eps
        .record_ended(&c, &tainted, 40 + IDLE_MS)
        .expect("record");
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].turns, 2);
    assert_eq!(first[0].marks, vec![MARK_TAINTED.to_string()]);
    assert!(first[0]
        .summary
        .contains("Read this web page → It says hello."));
    assert!(eps
        .record_ended(&c, &tainted, 50 + IDLE_MS)
        .expect("again")
        .is_empty());
    let later = eps
        .record_ended(&c, &tainted, 30 + 2 * IDLE_MS)
        .expect("tail");
    assert_eq!(later.len(), 1);
    assert!(later[0].marks.is_empty());
    assert_eq!(eps.list().len(), 2);
}

#[test]
fn a_new_chat_ends_the_conversation_before_it() {
    let (data, home, pins) = rig();
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    turn(&mut c, &pins, "t1", "Hi", "Hello.", 10);
    c.new_chat(15).expect("new chat");
    assert_eq!(ended_ranges(&c, 16), vec![0..1]);
    turn(&mut c, &pins, "t2", "Again", "Yes.", 20);
    assert_eq!(ended_ranges(&c, 30), vec![0..1]);
}

#[test]
fn forgetting_a_conversation_removes_its_episode() {
    let (data, home, pins) = rig();
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    turn(&mut c, &pins, "t1", "Hi", "Hello.", 10);
    let eps = Episodes::new(&home);
    let made = eps
        .record_ended(&c, &tainted, 20 + IDLE_MS)
        .expect("record");
    let gone = eps.forget_source(&made[0].source).expect("forget");
    assert_eq!(gone.map(|e| e.id), Some(made[0].id.clone()));
    assert!(eps.list().is_empty());
    assert_eq!(eps.forget(&made[0].id), Err(EpisodeError::NotFound));
    let again = eps.record_ended(&c, &tainted, 30 + IDLE_MS).expect("again");
    assert!(again.is_empty());
    assert!(eps.list().is_empty());
}

#[test]
fn episodes_are_masked_capped_and_pruned_after_a_year_unless_pinned() {
    let (_data, home, _pins) = rig();
    let eps = Episodes::new(&home);
    let base = Episode {
        id: "routine-morning-1".into(),
        source: "routine:morning:1".into(),
        when: DAY,
        ended: DAY,
        turns: 1,
        marks: vec!["private".into(), "private".into()],
        pinned: false,
        summary: "x".repeat(5000),
    };
    let ep = eps.write(base.clone()).expect("write");
    assert_eq!(ep.summary.chars().count(), 1200);
    assert_eq!(ep.marks, vec!["private".to_string()]);
    assert_eq!(eps.write(base.clone()), Err(EpisodeError::Exists));
    let pinned = Episode {
        id: "routine-morning-2".into(),
        source: "routine:morning:2".into(),
        pinned: true,
        summary: "kept".into(),
        ..base
    };
    eps.write(pinned).expect("pinned");
    assert_eq!(eps.prune(DAY + (KEEP_DAYS + 1) * DAY).expect("prune"), 1);
    let left = eps.list();
    assert_eq!(left.len(), 1);
    assert!(left[0].pinned);
}

#[test]
fn an_episode_left_from_a_crash_does_not_stop_later_ones_being_recorded() {
    let (data, home, pins) = rig();
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    turn(&mut c, &pins, "t1", "Hi", "Hello.", 10);
    let eps = Episodes::new(&home);
    let first = eps.record_ended(&c, &tainted, 20 + IDLE_MS).expect("first");
    assert_eq!(first.len(), 1);
    std::fs::remove_file(super::episodes::dir(&home).join(super::episodes::WRITTEN_FILE))
        .expect("drop the ledger");
    turn(&mut c, &pins, "t2", "Again", "Yes.", 30 + IDLE_MS);
    let later = eps
        .record_ended(&c, &tainted, 40 + 2 * IDLE_MS)
        .expect("later");
    assert_eq!(later.len(), 1);
    assert_eq!(later[0].source, "chat:t2");
    assert!(eps.written().contains("chat:t1"));
}
