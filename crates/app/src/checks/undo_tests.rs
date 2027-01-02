use notchling_locale as t;
use serde_json::{json, Value};

use super::undo::Undo;
use crate::actions::SendFailure;

const APP: &str = "work/app";
const OTHER: &str = "work/other";

fn plan(hash: &str) -> Value {
    json!({"project": APP, "canUndo": true, "setup": "s1", "plan": hash,
        "goesBack": [{"text": "Goes back: the file"}],
        "stays": [{"text": "Stays: the hook, because it is needed"}]})
}

fn nothing() -> Value {
    json!({"canUndo": false, "reason": "nothing", "message": "No setup is left",
        "goesBack": [], "stays": []})
}

fn refused(reason: &str, more: Value) -> SendFailure {
    let mut data = more;
    data["reason"] = json!(reason);
    SendFailure {
        message: format!("why: {reason}"),
        data: Some(data),
    }
}

fn with(reply: Value) -> Undo {
    let mut undo = Undo::default();
    let round = undo.begin(APP);
    undo.loaded(round, Ok(reply));
    undo
}

fn sent(undo: &mut Undo) -> (String, String) {
    assert!(undo.open());
    let (project, plan) = undo.begin_undo().expect("the plan goes out");
    (project, plan.hash)
}

fn read_again(undo: &mut Undo, reply: Value) {
    assert!(undo.wants(APP), "it never looks again");
    let round = undo.begin(APP);
    undo.loaded(round, Ok(reply));
}

#[test]
fn nothing_shows_until_a_plan_says_a_setup_can_be_undone() {
    assert!(!Undo::default().shown());
    assert!(!with(nothing()).shown());
    assert!(!with(json!({})).shown());
    let mut undo = with(plan("h1"));
    assert!(undo.shown() && undo.can_open());
    assert!(undo.lines().is_empty(), "the plan shows before a press");
    assert!(undo.open());
    assert_eq!(undo.lines().len(), 2);
}

#[test]
fn the_plan_is_read_once_per_project_and_again_when_the_page_opens() {
    let mut undo = Undo::default();
    assert!(undo.wants(APP));
    let round = undo.begin(APP);
    assert!(!undo.wants(APP), "one read is on its way");
    undo.loaded(round, Ok(plan("h1")));
    assert!(!undo.wants(APP));
    assert!(undo.wants(OTHER));
    undo.age();
    assert!(undo.wants(APP));
}

#[test]
fn a_plan_that_could_not_be_read_says_why_until_one_is_read() {
    let mut undo = Undo::default();
    let round = undo.begin(APP);
    assert!(!undo.can_read_again());
    undo.loaded(round, Err(refused("late", json!({}))));
    assert!(undo.shown() && !undo.can_open());
    assert_eq!(undo.unread(), Some("why: late"));
    assert!(undo.can_read_again());

    undo.age();
    let round = undo.begin(APP);
    assert!(!undo.can_read_again(), "one read is on its way");
    assert_eq!(undo.unread(), Some("why: late"), "the card went");
    undo.loaded(round, Ok(plan("h1")));
    assert!(undo.can_open() && !undo.can_read_again());
    assert_eq!(undo.unread(), None);
}

#[test]
fn a_new_plan_that_could_not_be_read_still_opens_once_it_is() {
    let mut undo = with(plan("h1"));
    sent(&mut undo);
    undo.finished(APP, Err(refused("changed", json!({}))));
    let round = undo.begin(APP);
    undo.loaded(round, Err(refused("late", json!({}))));
    assert!(undo.can_read_again() && undo.lines().is_empty());
    assert_eq!(undo.said().note.as_deref(), Some("why: changed"));

    undo.age();
    read_again(&mut undo, plan("h2"));
    assert_eq!(undo.lines().len(), 2, "the new plan is hidden");
    let note = t::settings::checks_undo_new_plan();
    assert_eq!(undo.said().note.as_deref(), Some(note));
}

#[test]
fn only_the_second_press_sends_and_only_once() {
    let mut undo = with(plan("h1"));
    assert_eq!(undo.begin_undo(), None, "one press alone");
    assert_eq!(sent(&mut undo), (APP.to_owned(), "h1".to_owned()));
    assert!(undo.is_running() && undo.shown());
    assert_eq!(undo.begin_undo(), None, "it went out twice");
    assert!(!undo.open());
    undo.cancel();
    assert_eq!(undo.lines().len(), 2, "the plan stays while it runs");
}

#[test]
fn cancel_closes_the_plan_and_sends_nothing() {
    let mut undo = with(plan("h1"));
    assert!(undo.open());
    undo.cancel();
    assert!(undo.lines().is_empty() && undo.can_open());
    assert_eq!(undo.begin_undo(), None);
}

#[test]
fn a_plan_the_user_reads_never_changes_under_the_pointer() {
    let mut undo = with(plan("h1"));
    undo.age();
    let round = undo.begin(APP);
    assert!(undo.open());
    undo.loaded(round, Ok(plan("h2")));
    let (_, shown) = undo.begin_undo().expect("the plan goes out");
    assert_eq!(shown.hash, "h1");

    let mut undo = with(plan("h1"));
    assert!(undo.open());
    undo.age();
    assert!(!undo.wants(APP));
    undo.cancel();
    assert!(undo.wants(APP));
}

#[test]
fn a_done_undo_says_what_went_back_and_what_stayed() {
    let mut undo = with(plan("h1"));
    sent(&mut undo);
    let reply = json!({"done": true, "wentBack": [{"text": "Went back: the file"}],
        "stays": [{"text": "Stays: the hook"}]});
    undo.finished(APP, Ok(reply));
    read_again(&mut undo, nothing());
    assert!(undo.shown() && !undo.can_open() && !undo.is_running());
    assert_eq!(undo.said().back, ["Went back: the file"]);
    assert_eq!(undo.said().stays, ["Stays: the hook"]);
    assert!(undo.said().failed.is_empty());
}

#[test]
fn a_failed_part_is_named_and_offers_to_try_again_with_a_fresh_plan() {
    let mut undo = with(plan("h1"));
    sent(&mut undo);
    let data = json!({"wentBack": [{"text": "Went back: the file"}], "stays": [],
        "failed": [{"text": "the hook (locked)"}]});
    undo.finished(APP, Err(refused("undo_failed", data)));
    assert_eq!(undo.said().failed, ["the hook (locked)"]);
    assert!(!undo.can_open(), "the old plan is offered");
    read_again(&mut undo, plan("h2"));
    assert!(undo.can_open() && undo.tries_again());
    assert_eq!(undo.said().failed.len(), 1);
    assert_eq!(undo.begin_undo(), None, "one press alone");
    assert_eq!(sent(&mut undo).1, "h2");
}

#[test]
fn a_plan_that_changed_is_shown_anew_and_nothing_is_sent() {
    let mut undo = with(plan("h1"));
    sent(&mut undo);
    undo.finished(APP, Err(refused("changed", json!({}))));
    read_again(&mut undo, plan("h2"));
    assert_eq!(undo.lines().len(), 2, "the new plan is hidden");
    let note = t::settings::checks_undo_new_plan();
    assert_eq!(undo.said().note.as_deref(), Some(note));
    let (_, next) = undo.begin_undo().expect("the new plan goes out");
    assert_eq!(next.hash, "h2");

    undo.finished(APP, Err(refused("changed", json!({}))));
    read_again(&mut undo, nothing());
    assert_eq!(undo.said().note.as_deref(), Some("No setup is left"));
    assert!(undo.lines().is_empty() && !undo.can_open());
}

#[test]
fn any_other_refusal_says_its_reason() {
    let mut undo = with(plan("h1"));
    sent(&mut undo);
    undo.finished(APP, Err(refused("busy", json!({}))));
    read_again(&mut undo, plan("h1"));
    assert_eq!(undo.said().note.as_deref(), Some("why: busy"));
    assert!(undo.can_open() && !undo.tries_again());
}

#[test]
fn another_project_keeps_its_own_button_and_its_own_answer() {
    let mut undo = with(plan("h1"));
    sent(&mut undo);
    let round = undo.begin(OTHER);
    assert!(!undo.is_running() && !undo.shown());
    undo.loaded(round, Ok(plan("other")));
    assert!(undo.can_open());
    let data = json!({"failed": [{"text": "the hook (locked)"}]});
    undo.finished(APP, Err(refused("undo_failed", data)));
    assert!(undo.can_open() && undo.said().failed.is_empty());

    let round = undo.begin(APP);
    assert_eq!(undo.said().failed, ["the hook (locked)"]);
    undo.loaded(round, Ok(plan("h2")));
    assert!(undo.tries_again());
}

#[test]
fn a_late_plan_of_another_project_is_dropped() {
    let mut undo = Undo::default();
    let late = undo.begin(APP);
    let round = undo.begin(OTHER);
    undo.loaded(late, Ok(plan("h1")));
    assert!(!undo.shown());
    undo.loaded(round, Ok(plan("other")));
    assert!(undo.shown());
}

#[test]
fn a_project_chosen_again_while_its_undo_runs_keeps_the_button_off() {
    let mut undo = with(plan("h1"));
    sent(&mut undo);
    undo.begin(OTHER);
    let round = undo.begin(APP);
    undo.loaded(round, Ok(nothing()));
    assert!(undo.shown() && undo.is_running());
    assert!(!undo.can_open() && !undo.open());
}
