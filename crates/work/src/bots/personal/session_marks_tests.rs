use std::path::{Path, PathBuf};

use super::home_tests::{installed, load, temp_dir};
use super::session_marks::{
    LoggedTurn, MarkKey, SessionMarks, MARKS_DIR, MAX_MARKS, OLD_MARKS_DIR,
};
use super::taint::RunMarks;
use super::turns::{conversation_path, BrainEvent, Conversation};
use super::{check_run, Pins};

const MAIL: RunMarks = RunMarks {
    private: true,
    tainted: true,
};
const PAGE: RunMarks = RunMarks {
    private: false,
    tainted: true,
};
const CLEAN: RunMarks = RunMarks {
    private: false,
    tainted: false,
};

fn session(id: &str) -> MarkKey {
    MarkKey::Session(id.into())
}

fn turn(id: &str) -> MarkKey {
    MarkKey::Turn(id.into())
}

fn logged(id: &str, session: Option<&str>) -> LoggedTurn {
    LoggedTurn {
        turn: id.into(),
        session: session.map(String::from),
    }
}

fn store() -> (PathBuf, SessionMarks) {
    let bots = temp_dir();
    let marks = SessionMarks::new(&bots, "personal", "assistant");
    (bots, marks)
}

fn files(bots: &Path) -> usize {
    std::fs::read_dir(bots.join(MARKS_DIR).join("personal").join("assistant"))
        .map_or(0, |dir| dir.count())
}

fn old_mark(bots: &Path) -> PathBuf {
    let dir = bots.join(OLD_MARKS_DIR).join("personal");
    std::fs::create_dir_all(&dir).expect("folder");
    dir.join("assistant")
}

#[test]
fn a_mark_belongs_to_its_session_and_only_grows() {
    let (bots, marks) = store();
    marks.add(&session("a"), PAGE).expect("add");
    marks.add(&session("a"), CLEAN).expect("nothing to add");
    assert_eq!(marks.of(&[session("a")]), PAGE);
    marks.add(&session("a"), MAIL).expect("add");
    let again = SessionMarks::new(&bots, "personal", "assistant");
    assert_eq!(again.of(&[session("a")]), MAIL);
    assert_eq!(again.of(&[session("b")]), CLEAN);
    assert_eq!(again.of(&[turn("a")]), CLEAN);
    assert_eq!(again.of(&[session("b"), session("a")]), MAIL);
    assert_eq!(again.of(&[]), CLEAN);
    let helper = SessionMarks::new(&bots, "personal", "helper");
    assert_eq!(helper.of(&[session("a")]), CLEAN);
}

#[test]
fn a_session_id_from_a_tool_never_leaves_the_folder() {
    let (bots, marks) = store();
    let odd = "../../../escape\n";
    marks.add(&session(odd), MAIL).expect("add");
    assert_eq!(marks.of(&[session(odd)]), MAIL);
    assert_eq!(files(&bots), 1);
}

#[test]
fn a_started_turn_hands_its_mark_to_the_session_it_opens() {
    let (_bots, marks) = store();
    marks.start("t1", None, MAIL).expect("start");
    assert_eq!(marks.of(&[turn("t1")]), MAIL);
    marks.bind("t1", "a").expect("bind");
    assert_eq!(marks.of(&[session("a")]), MAIL);
    marks.start("t1", None, CLEAN).expect("start again clean");
    assert_eq!(marks.of(&[turn("t1")]), CLEAN);
    marks.bind("t1", "b").expect("bind");
    assert_eq!(marks.of(&[session("b")]), CLEAN);
    marks.start("t2", Some("c"), PAGE).expect("resume");
    assert_eq!(marks.of(&[session("c")]), PAGE);
}

#[test]
fn a_mark_that_cannot_be_read_is_guarded_and_one_that_cannot_be_saved_is_an_error() {
    let (bots, marks) = store();
    marks.add(&session("a"), PAGE).expect("add");
    let dir = bots.join(MARKS_DIR).join("personal").join("assistant");
    for text in ["", "{", "{\"tainted\":false}", "[]"] {
        for file in std::fs::read_dir(&dir).expect("dir") {
            std::fs::write(file.expect("file").path(), text).expect("spoil");
        }
        assert_eq!(marks.of(&[session("a")]), RunMarks::GUARDED, "{text}");
    }
    std::fs::remove_dir_all(&dir).expect("remove");
    std::fs::write(&dir, "").expect("a file where the folder goes");
    assert_eq!(marks.of(&[session("a")]), RunMarks::GUARDED);
    assert!(marks.add(&session("b"), PAGE).is_err());
    assert!(marks.start("t1", None, PAGE).is_err());
    assert!(marks.start("t1", None, CLEAN).is_ok());
}

#[test]
fn marks_of_sessions_that_are_gone_are_removed() {
    let (bots, marks) = store();
    for id in ["a", "b", "gone"] {
        marks.add(&session(id), MAIL).expect("add");
    }
    marks.add(&turn("t1"), MAIL).expect("add");
    marks.add(&turn("t3"), MAIL).expect("add");
    marks.add(&turn("t9"), MAIL).expect("add");
    let log = [
        logged("t1", Some("a")),
        logged("t2", Some("b")),
        logged("t3", None),
    ];
    marks.tidy(&log, "t3").expect("tidy");
    assert_eq!(files(&bots), 3);
    assert_eq!(marks.of(&[session("a")]), MAIL);
    assert_eq!(marks.of(&[session("b")]), MAIL);
    assert_eq!(marks.of(&[turn("t3")]), MAIL);
    assert_eq!(marks.of(&[session("gone"), turn("t9")]), CLEAN);
}

#[test]
fn a_turns_mark_stays_until_its_session_has_it() {
    let (_bots, marks) = store();
    marks.add(&turn("t1"), MAIL).expect("add");
    let log = [logged("t1", Some("a"))];
    marks.tidy(&log, "t2").expect("tidy");
    assert_eq!(marks.of(&[turn("t1")]), MAIL);
    marks.add(&session("a"), PAGE).expect("add");
    marks.tidy(&log, "t2").expect("tidy");
    assert_eq!(marks.of(&[turn("t1")]), MAIL);
    marks.add(&session("a"), MAIL).expect("add");
    marks.tidy(&log, "t2").expect("tidy");
    assert_eq!(marks.of(&[turn("t1")]), CLEAN);
    assert_eq!(marks.of(&[session("a")]), MAIL);
}

#[test]
fn only_the_newest_few_hundred_marks_are_kept() {
    let (bots, marks) = store();
    let many = MAX_MARKS + 5;
    let mut log = Vec::new();
    for n in 0..many {
        marks.add(&session(&format!("s{n}")), MAIL).expect("add");
        log.push(logged(&format!("t{n}"), Some(&format!("s{n}"))));
    }
    marks.tidy(&log, "now").expect("tidy");
    assert_eq!(files(&bots), MAX_MARKS);
    assert_eq!(marks.of(&[session("s4")]), CLEAN);
    assert_eq!(marks.of(&[session("s5")]), MAIL);
    assert_eq!(marks.of(&[session(&format!("s{}", many - 1))]), MAIL);
}

#[test]
fn an_old_mark_covers_what_existed_then_until_the_last_of_it_is_gone() {
    let (bots, marks) = store();
    let old = old_mark(&bots);
    std::fs::write(&old, "").expect("old mark");
    assert_eq!(marks.of(&[]), CLEAN);
    assert_eq!(marks.of(&[session("a")]), RunMarks::GUARDED);
    let mut log = vec![
        logged("t1", Some("a")),
        logged("t2", None),
        logged("t3", None),
    ];
    marks.tidy(&log, "t3").expect("tidy");
    assert_eq!(marks.of(&[session("a")]), RunMarks::GUARDED);
    assert_eq!(marks.of(&[turn("t2")]), RunMarks::GUARDED);
    assert_eq!(marks.of(&[turn("t3"), session("later")]), CLEAN);
    log[2].session = Some("later".into());
    marks.tidy(&log, "t4").expect("tidy");
    assert_eq!(marks.of(&[session("later")]), CLEAN);
    log.remove(0);
    marks.tidy(&log, "t4").expect("tidy");
    assert_eq!(marks.of(&[turn("t2")]), RunMarks::GUARDED);
    log.remove(0);
    marks.tidy(&log, "t4").expect("tidy");
    assert!(!old.exists());
}

#[test]
fn an_old_mark_with_no_session_left_is_removed() {
    let (bots, marks) = store();
    let old = old_mark(&bots);
    std::fs::write(&old, "").expect("old mark");
    marks.tidy(&[logged("t1", None)], "t1").expect("tidy");
    assert!(!old.exists());
}

fn ended(c: &mut Conversation, id: &str, session: Option<&str>, pins: &Pins) {
    c.begin(id, "hi", pins, 10).expect("begin");
    let session = session.map(String::from);
    for event in [
        BrainEvent::Accepted { session },
        BrainEvent::Text("Hello.".into()),
        BrainEvent::Done,
    ] {
        c.feed(id, event, 11).expect("feed");
    }
}

#[test]
fn a_rebuilt_prompt_names_every_earlier_turn_and_a_resumed_one_its_own() {
    let data = temp_dir();
    installed(&data);
    let (home, st) = load(&data, "Personal", "assistant").expect("load");
    let pins = check_run(&home, &st, "opus", "high").expect("pins");
    let mut c = Conversation::open(conversation_path(&data, &home), 1).expect("open");
    ended(&mut c, "t0", Some("before"), &pins);
    c.new_chat(12).expect("new chat");
    ended(&mut c, "t1", Some("a"), &pins);
    ended(&mut c, "t2", None, &pins);
    ended(&mut c, "t3", Some("b"), &pins);
    let now = c.begin("t4", "more", &pins, 20).expect("begin");
    let all = [
        session("a"),
        turn("t1"),
        turn("t2"),
        session("b"),
        turn("t3"),
    ];
    assert_eq!(c.carried(&now, None), all);
    assert_eq!(c.carried(&now, Some("b")), [session("b"), turn("t3")]);
    assert_eq!(c.logged().len(), 5);
    assert_eq!(c.logged()[0], logged("t0", Some("before")));
    let mut keys = all.to_vec();
    keys.push(turn("t4"));
    assert_eq!(c.current_keys(21), keys);
}
