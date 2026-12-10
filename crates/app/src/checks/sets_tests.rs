use serde_json::json;

use super::model::Load;
use super::renders::{config, sets as fixture};
use super::sets::*;

#[test]
fn a_reply_becomes_one_row_per_set_with_its_state_steps_and_last_run() {
    let rows = parse(&config());
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["fast", "full", "phone", "nightly"]);
    assert_eq!(rows[0].approval, Approval::Approved);
    assert_eq!(rows[1].approval, Approval::Changed);
    assert_eq!(rows[2].approval, Approval::NotApproved);
    assert_eq!(
        rows[0].steps,
        ["fmt: cargo fmt --check", "lint: cargo clippy --workspace"]
    );
    assert_eq!(
        rows[0].last,
        Some(LastRun {
            verdict: "pass".to_owned(),
            at: "2026-12-10T09:12:30Z".to_owned(),
            ms: 4200,
            hash: "a".repeat(64),
        })
    );
    assert_eq!(rows[2].last, None);
}

#[test]
fn an_invalid_set_shows_its_error_and_offers_nothing() {
    let rows =
        parse(&json!({"sets": [{"name": "bad", "error": "steps is empty", "state": "invalid"}]}));
    assert_eq!(rows[0].approval, Approval::Invalid);
    assert_eq!(rows[0].error.as_deref(), Some("steps is empty"));
    assert!(!rows[0].can_approve());
    assert!(!rows[0].can_run());
}

#[test]
fn only_an_approved_set_runs_and_only_an_unapproved_one_is_approved() {
    let rows = parse(&config());
    assert!(rows[0].can_run() && !rows[0].can_approve());
    assert!(!rows[1].can_run() && rows[1].can_approve());
    assert!(!rows[2].can_run() && rows[2].can_approve());
}

#[test]
fn the_three_states_have_their_own_words() {
    assert_eq!(Approval::Approved.word(), "Approved");
    assert_eq!(Approval::Changed.word(), "Changed Since Approval");
    assert_eq!(Approval::NotApproved.word(), "Never Approved");
}

#[test]
fn the_last_run_line_says_the_result_the_time_and_how_long() {
    let rows = parse(&config());
    assert_eq!(
        rows[0].last_line(),
        "Last run: Passed · 2026-12-10 09:12 · 4.2 s"
    );
    assert_eq!(
        rows[3].last_line(),
        "Last run: Failed · 2026-12-09 18:00 · 3 min 5 s"
    );
    assert_eq!(rows[2].last_line(), "Never run here");
    assert_eq!(took(950), "0.9 s");
    assert_eq!(verdict_word("timeout"), "Timed out");
    assert_eq!(verdict_word("whatever"), "Error");
}

#[test]
fn approving_sends_the_hash_shown_and_one_action_at_a_time() {
    let mut model = fixture();
    assert_eq!(model.begin("fast", Doing::Approving), None);
    let (project, set, hash) = model.begin("full", Doing::Approving).expect("approve");
    assert_eq!(project, "/Users/me/src/app");
    assert_eq!(set, "full");
    assert_eq!(hash, "b".repeat(64));
    assert_eq!(model.doing("full"), Some(Doing::Approving));
    assert_eq!(model.begin("fast", Doing::Running), None);
    model.finished(Ok(json!({})));
    assert_eq!(model.busy, None);
    assert_eq!(model.note, None);
    assert!(model.begin("fast", Doing::Running).is_some());
    model.finished(Err("busy".to_owned()));
    assert_eq!(model.note.as_deref(), Some("Couldn't run: busy"));
}

#[test]
fn a_reply_for_another_project_is_dropped_and_a_new_project_starts_empty() {
    let mut model = fixture();
    model.begin_load("/Users/me/src/other");
    assert!(model.sets.is_empty());
    assert_eq!(model.load, Load::Loading);
    model.loaded("/Users/me/src/app", Ok(config()));
    assert!(model.sets.is_empty());
    model.loaded(
        "/Users/me/src/other",
        Ok(json!({"found": false, "sets": []})),
    );
    assert_eq!(model.load, Load::Ready);
    assert!(!model.found);
    model.begin_load("/Users/me/src/other");
    model.loaded("/Users/me/src/other", Err("gone".to_owned()));
    assert_eq!(model.load, Load::Failed("gone".to_owned()));
}

#[test]
fn a_run_of_an_earlier_version_is_not_shown_as_the_sets_result() {
    let rows = parse(&config());
    assert!(rows[1].last.is_some());
    assert_eq!(rows[1].current_last(), None);
    assert_eq!(rows[1].last_line(), "Last run was on an earlier version");
    assert!(!rows[1].last_line().contains("Failed"));
    assert_eq!(rows[3].current_last().map(|l| l.passed()), Some(false));
}
