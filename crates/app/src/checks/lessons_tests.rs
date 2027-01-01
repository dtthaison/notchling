use notchling_locale as t;
use serde_json::{json, Value};

use super::lessons::{outcome, Lessons, State, Today};
use super::model::{Dot, Load};
use super::renders::lessons as reply_of;

const APP: &str = "work/app";
const DAY: f64 = 86_400.0;
const TODAY: Today = Today {
    now: 20_818.0 * DAY,
    offset: 0,
};

fn loaded(reply: Value) -> Lessons {
    let mut lessons = Lessons::default();
    lessons.begin(APP);
    lessons.loaded(APP, Ok(reply), TODAY);
    lessons
}

fn all() -> Lessons {
    loaded(reply_of(&["on", "unknown", "offered", "off"]))
}

fn states(rows: &[super::lessons::LessonRow]) -> Vec<State> {
    rows.iter().map(|row| row.state).collect()
}

#[test]
fn off_comes_first_then_offered_then_what_it_cannot_tell() {
    let lessons = all();
    let first = states(lessons.first());
    let mut sorted = first.clone();
    sorted.sort();
    assert_eq!(first, sorted);
    sorted.dedup();
    assert_eq!(sorted, [State::Off, State::Offered, State::Unknown]);
    assert_eq!(states(lessons.on()), [State::On, State::On]);
    assert!(!lessons.on_shown, "the ones that are on stay behind a line");
    let none = loaded(json!({"lessons": []}));
    assert!(none.is_empty() && none.on().is_empty() && none.first().is_empty());
    let only_on = loaded(reply_of(&["on"]));
    assert_eq!((only_on.first().len(), only_on.on().len()), (0, 2));
}

#[test]
fn each_state_has_its_word_dot_and_buttons() {
    let of = |state: State| {
        let lessons = all();
        let row = lessons.rows.iter().find(|row| row.state == state);
        let row = row.unwrap();
        (row.can_turn_off(), row.can_turn_on(), row.can_set_up())
    };
    assert_eq!(of(State::Off), (false, true, false));
    assert_eq!(of(State::Offered), (true, false, true));
    assert_eq!(of(State::Unknown), (true, false, false));
    assert_eq!(of(State::On), (false, false, false));
    assert_eq!(State::parse("later word"), State::Unknown);
    assert_eq!(
        (State::On.dot(), State::Offered.dot()),
        (Dot::Good, Dot::Partial)
    );
    let words = [State::Off, State::Offered, State::Unknown, State::On].map(State::word);
    assert_eq!(words, ["Off", "Offered", "Can't tell", "On"]);
}

#[test]
fn an_off_says_who_said_why_and_since_which_day() {
    let at = (20_815.0 * DAY * 1000.0) as i64;
    let row = json!({"id": "a", "state": "off", "reason": "by hand", "offMs": at});
    let mut agent = row.clone();
    agent["id"] = json!("b");
    agent["byAgent"] = json!(true);
    let lessons = loaded(json!({"lessons": [row, agent]}));
    let day = t::settings::checks_lessons_since("Dec 28");
    assert_eq!(
        lessons.rows[0].notes,
        [
            t::settings::checks_lessons_off_because("by hand"),
            day.clone()
        ]
    );
    assert_eq!(
        lessons.rows[1].notes,
        [t::settings::checks_lessons_by_agent("by hand"), day]
    );
}

#[test]
fn what_it_cannot_tell_names_what_it_could_not_read() {
    let row = json!({"id": "a", "state": "unknown"});
    let mut named = row.clone();
    named["unread"] = json!(".gitlab-ci.yml");
    let lessons = loaded(json!({"filesCut": true, "lessons": [row.clone(), named]}));
    assert_eq!(lessons.rows[0].notes, [t::settings::checks_cut()]);
    let file = t::settings::checks_lessons_elsewhere(".gitlab-ci.yml");
    assert_eq!(lessons.rows[1].notes, [file]);
    let lessons = loaded(json!({"unread": "git failed", "lessons": [row]}));
    assert_eq!(lessons.unread.as_deref(), Some("git failed"));
}

#[test]
fn a_lesson_offered_again_shows_the_old_reason_and_its_job() {
    let was = json!({"reason": "too early", "rev": 1});
    let lessons = loaded(json!({"lessons": [
        {"id": "a", "state": "offered", "was": was},
        {"id": "b", "state": "offered", "job": "running"},
    ]}));
    let said = t::settings::checks_lessons_was_off("too early");
    assert_eq!(lessons.rows[0].notes, [said]);
    assert!(lessons.rows[0].can_set_up());
    let running = t::settings::checks_upgrades_running();
    assert_eq!(lessons.rows[1].at_work, Some(running));
    assert!(!lessons.rows[1].can_set_up(), "its job is at work already");
}

#[test]
fn a_refused_turn_off_is_said_on_the_sheet_and_changes_nothing() {
    let mut lessons = all();
    let before = lessons.rows.clone();
    assert_eq!(lessons.begin_change().as_deref(), Some(APP));
    assert_eq!(lessons.begin_change(), None, "one change at a time");
    let refused = lessons.changed(APP, "a", Err("its builder runs".into()), false);
    assert_eq!(refused, Err("its builder runs".to_owned()));
    assert!(lessons.note.is_none(), "the sheet says it");
    assert_eq!((lessons.rows.clone(), lessons.busy), (before, false));
    assert!(!lessons.wants(APP));
}

#[test]
fn a_refused_turn_on_is_said_on_its_row() {
    let mut lessons = all();
    lessons.begin_change();
    let refused = lessons.changed(APP, "a", Err("no data folder".into()), true);
    assert!(refused.is_err());
    let note = lessons.note_for("a").unwrap();
    assert_eq!((note.text.as_str(), note.failed), ("no data folder", true));
    assert!(lessons.note_for("b").is_none());
    lessons.begin_change();
    assert!(lessons.note.is_none(), "the next try starts clean");
    let done = lessons.changed(APP, "a", Ok(json!({"error": null})), true);
    assert_eq!(done, Ok(()));
    assert!(lessons.wants(APP), "the list is read again");
}

#[test]
fn a_null_error_is_none_and_a_real_one_is_never_hidden() {
    assert!(outcome(Ok(json!({"error": null, "lesson": null}))).is_ok());
    assert!(outcome(Ok(json!({}))).is_ok());
    assert_eq!(outcome(Ok(json!({"error": "full"}))), Err("full".into()));
    let odd = outcome(Ok(json!({"error": {"code": 5}}))).unwrap_err();
    assert!(odd.contains('5'), "{odd}");
    let failed = t::settings::checks_lessons_failed().to_owned();
    assert_eq!(outcome(Err(" ".into())), Err(failed.clone()));
    assert_eq!(outcome(Ok(json!({"error": ""}))), Err(failed));
}

#[test]
fn an_answer_for_another_project_that_comes_late_is_dropped() {
    let mut lessons = all();
    lessons.begin_change();
    lessons.begin("work/other");
    assert!(lessons.rows.is_empty() && !lessons.busy);
    assert_eq!(lessons.load, Load::Loading);
    lessons.loaded(APP, Ok(reply_of(&["off"])), TODAY);
    assert!(lessons.rows.is_empty());
    lessons.loaded(APP, Err("gone".into()), TODAY);
    assert_eq!(lessons.load, Load::Loading);
    lessons.begin_change();
    assert_eq!(lessons.changed(APP, "a", Err("late".into()), true), Ok(()));
    assert!(lessons.busy && lessons.note.is_none());
    lessons.set_up(APP, "a", Ok(json!({})));
    assert!(lessons.busy && lessons.note.is_none());
}

#[test]
fn a_failed_read_keeps_the_rows_and_says_why() {
    let mut lessons = all();
    let rows = lessons.rows.clone();
    lessons.age();
    assert!(lessons.wants(APP));
    lessons.begin(APP);
    assert!(!lessons.wants(APP), "asked once");
    lessons.loaded(APP, Err("does not parse".into()), TODAY);
    assert_eq!(lessons.load, Load::Failed("does not parse".into()));
    assert_eq!(lessons.rows, rows);
}

#[test]
fn set_up_says_what_came_of_it() {
    let mut lessons = all();
    let mut said = |reply: Result<Value, String>| {
        lessons.begin_change();
        lessons.set_up(APP, "a", reply);
        let note = lessons.note_for("a").unwrap().clone();
        (note.text, note.failed)
    };
    let opened = t::settings::checks_setup_opened().to_owned();
    assert_eq!(
        said(Ok(json!({"state": "waiting", "error": null}))),
        (opened, false)
    );
    let nothing = t::settings::checks_lessons_nothing().to_owned();
    assert_eq!(said(Ok(json!({"setUp": true}))), (nothing, false));
    let failed = t::settings::checks_setup_failed("no room");
    assert_eq!(said(Err("no room".into())), (failed, true));
}
