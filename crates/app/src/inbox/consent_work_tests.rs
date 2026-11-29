use serde_json::{json, Value};

use super::*;
use crate::inbox::consent_card::ConsentCard;
use crate::inbox::family_fixtures::{env, family};

pub(crate) fn plan_view() -> Value {
    let mut view = family(
        "plan",
        json!({"action": "plan", "item": "w1", "project": "notchling",
               "issue": {"number": 401, "sha256": "ab12"}, "kind": "bug", "size": "M",
               "where": ["crates/app/src/inbox/view.rs", "crates/app/src/inbox/model.rs"],
               "adds": ["crates/app/src/inbox/count.rs"],
               "protected": ["crates/engine/src/store.rs"],
               "goal": "Count the Inbox tabs from one list.",
               "doneWhen": ["The tab count equals the rows", "A test covers it"],
               "agentPath": "cargo test -p notchling-app --lib inbox",
               "outOfScope": ["The phone's tab"], "split": [], "outside": false, "spec": {}}),
        json!([]),
        Value::Null,
    );
    view["appliedBy"] = Value::Null;
    view
}

fn card(view: &Value) -> ConsentCard {
    ConsentCard::build(view, &env()).expect("card")
}

#[test]
fn the_plan_card_shows_the_protected_flag_then_the_paths_first() {
    let card = card(&plan_view());
    assert_eq!(
        card.facts,
        vec![
            "It touches 1 protected file: crates/engine/src/store.rs",
            "Changes 2 files: crates/app/src/inbox/view.rs, crates/app/src/inbox/model.rs",
            "Adds 1 file: crates/app/src/inbox/count.rs",
            "Size M, kind bug",
            "For issue #401",
        ]
    );
}

#[test]
fn the_plan_card_names_its_buttons_for_the_plan() {
    let card = card(&plan_view());
    assert_eq!(card.labels.allow, Some("Approve"));
    assert_eq!(card.labels.deny, Some("Reject"));
    assert_eq!(card.labels.change, Some("Edit\u{2026}"));
    assert!(card.family_apply.is_none() && !card.app_applied);
    assert!(card.allow.enabled() && card.answerable);
}

#[test]
fn the_goal_and_lists_are_the_agents_words_in_their_own_box() {
    let card = card(&plan_view());
    let value = card.value.expect("box");
    assert_eq!(value.label, "The agent says");
    assert!(value.note.is_some());
    assert_eq!(
        value.text,
        "Goal\nCount the Inbox tabs from one list.\n\nDone when\n- The tab count equals the rows\n- A test covers it\n\nHow it is checked\ncargo test -p notchling-app --lib inbox\n\nLeft out\n- The phone's tab"
    );
}

#[test]
fn a_models_text_loses_invisible_characters_and_stays_plain() {
    let mut view = plan_view();
    view["change"]["goal"] = json!("Do it\u{200b} now \u{202e}<a href=\"x\">click</a>");
    view["change"]["doneWhen"] = json!(["ok\u{feff}"]);
    let value = card(&view).value.expect("box");
    assert!(value.text.contains("Do it now <a href=\"x\">click</a>"));
    assert!(!value.text.contains('\u{200b}') && !value.text.contains('\u{202e}'));
    assert!(value.text.contains("- ok"));
}

#[test]
fn a_long_goal_is_capped() {
    let mut view = plan_view();
    view["change"]["goal"] = json!("g".repeat(GOAL_CHARS + 100));
    let value = card(&view).value.expect("box");
    let goal = value.text.lines().nth(1).expect("goal line");
    assert_eq!(goal.chars().count(), GOAL_CHARS);
}

#[test]
fn a_split_plan_says_how_many_parts_and_lists_their_titles() {
    let mut view = plan_view();
    view["change"]["size"] = json!("L");
    view["change"]["split"] = json!([
        {"title": "Count in the model", "why": "w", "where": ["a.rs"], "size": "S"},
        {"title": "Draw the count", "why": "w", "where": ["b.rs"], "size": "S"}]);
    let card = card(&view);
    assert!(card
        .facts
        .contains(&"The plan splits the work into 2 parts".to_owned()));
    let text = card.value.expect("box").text;
    assert!(text.ends_with("Parts\n- Count in the model\n- Draw the count"));
}

#[test]
fn an_issue_from_someone_else_is_said_plainly() {
    let mut view = plan_view();
    view["change"]["outside"] = json!(true);
    assert!(card(&view)
        .facts
        .contains(&"The issue was written by someone else".to_owned()));
}

#[test]
fn a_long_list_of_paths_is_cut_with_a_count() {
    let paths: Vec<String> = (0..9).map(|n| format!("p{n}.rs")).collect();
    let mut view = plan_view();
    view["change"]["where"] = json!(paths);
    let line = card(&view).facts[1].clone();
    assert_eq!(
        line,
        "Changes 9 files: p0.rs, p1.rs, p2.rs, p3.rs, p4.rs, p5.rs and 3 more"
    );
}

#[test]
fn a_plan_with_a_true_protected_flag_and_no_list_still_warns_first() {
    let mut view = plan_view();
    view["change"]["protected"] = json!(true);
    assert_eq!(card(&view).facts[0], "It touches protected files");
    view["change"]["protected"] = json!(false);
    assert!(card(&view).facts[0].starts_with("Changes 2 files"));
}

#[test]
fn a_plan_missing_every_field_still_makes_a_card() {
    let view = family("plan", json!({"action": "plan"}), json!([]), Value::Null);
    let card = card(&view);
    assert!(card.facts.is_empty() && card.value.is_none());
    assert!(card.allow.enabled());
}

fn view_of(kind: &str, change: Value) -> Value {
    family(kind, change, json!([]), Value::Null)
}

#[test]
fn an_approve_card_names_the_project_and_shows_the_title_as_data() {
    let view = view_of(
        "work_approve",
        json!({"action": "approve", "item": "w7", "project": "notchling",
               "apply": {"op": "work.approve", "args": {"id": "w7"}},
               "title": "Rename\u{200b} the footer"}),
    );
    let card = card(&view);
    assert_eq!(
        card.facts,
        vec!["Approves a proposed item in the project notchling"]
    );
    let value = card.value.expect("box");
    assert_eq!(value.label, "The item");
    assert_eq!(value.text, "Rename the footer");
    assert_eq!(card.labels, PLAIN_LABELS);
}

#[test]
fn reject_and_retry_cards_say_what_they_do() {
    let reject = card(&view_of("work_reject", json!({"project": "docs"})));
    assert_eq!(
        reject.facts,
        vec!["Rejects an item in the project docs and closes it"]
    );
    let retry = card(&view_of("work_retry", json!({"project": "docs"})));
    assert_eq!(retry.facts, vec!["Lets an item in the project docs go on"]);
}

#[test]
fn a_priority_card_shows_the_new_value_the_daemon_applies() {
    let card = card(&view_of(
        "work_priority",
        json!({"action": "priority", "item": "w1", "project": "docs",
               "apply": {"op": "work.priority.set", "args": {"id": "w1", "priority": "high"}}}),
    ));
    assert_eq!(
        card.facts,
        vec!["Sets the priority of an item in the project docs to high"]
    );
    assert!(card.value.is_none());
}

#[test]
fn a_steer_card_shows_the_note_in_the_box_for_an_agents_words() {
    let long = "n".repeat(NOTE_CHARS + 30);
    let view = view_of(
        "work_steer",
        json!({"action": "steer", "item": "w3", "project": "docs",
               "apply": {"op": "work.steer", "args": {"id": "w3", "for": "builder", "key": "k"}},
               "text": format!("Use the old path\u{200b}\n{long}")}),
    );
    let card = card(&view);
    assert_eq!(
        card.facts,
        vec!["Adds a note for builder to an item in the project docs"]
    );
    let value = card.value.expect("box");
    assert_eq!(value.label, "The note");
    assert!(value.text.starts_with("Use the old path\n"));
    assert_eq!(value.text.chars().count(), NOTE_CHARS);
}

#[test]
fn a_steer_card_without_a_target_says_next() {
    let card = card(&view_of(
        "work_steer",
        json!({"action": "steer", "item": "w3", "project": "docs",
               "apply": {"op": "work.steer", "args": {"id": "w3", "for": null, "key": "k"}},
               "text": "Go on"}),
    ));
    assert_eq!(
        card.facts,
        vec!["Adds a note for next to an item in the project docs"]
    );
}

fn output_view() -> Value {
    family(
        "output_change",
        json!({"action": "remove", "id": "o-4", "kind": "log", "bot": "builder",
               "project": "docs", "size": 3000}),
        json!([
            {"line": "consent-output-remove",
             "args": {"id": "o-4", "kind": "log", "bot": "builder"}},
            {"line": "consent-output-remove-record", "args": {"id": "o-4"}}]),
        Value::Null,
    )
}

#[test]
fn an_output_card_says_what_goes_and_what_stays() {
    let card = card(&output_view());
    assert_eq!(
        card.facts,
        vec![
            "Removes the output o-4, a log from builder",
            "The record of o-4 stays in the list, marked removed",
            "A log file of 3 KB"
        ]
    );
    assert!(card.value.is_none());
}

#[test]
fn an_output_fact_cleans_what_the_bot_named() {
    let mut view = output_view();
    view["facts"][0]["args"]["bot"] = json!("bu\u{200b}ilder");
    let line = card(&view).facts[0].clone();
    assert!(!line.contains('\u{200b}'));
}

#[test]
fn only_the_seven_kinds_count_as_work_cards() {
    for kind in KINDS {
        assert!(is_work(kind));
    }
    assert!(!is_work("bot_change"));
    assert!(!is_work("setting"));
}

#[test]
fn the_agents_purpose_on_a_work_card_is_capped_too() {
    let mut view = plan_view();
    view["reason"] = json!("r".repeat(300));
    let says = card(&view).says.expect("says");
    assert_eq!(says.text.chars().count(), 201);
}

#[test]
fn a_priority_card_with_the_old_value_says_from_and_to() {
    let card = card(&view_of(
        "work_priority",
        json!({"action": "priority", "item": "w1", "project": "docs", "from": "low",
               "title": "Rename the footer",
               "apply": {"op": "work.priority.set", "args": {"id": "w1", "priority": "high"}}}),
    ));
    assert_eq!(
        card.facts,
        vec!["Changes the priority of an item in the project docs from low to high"]
    );
}

#[test]
fn an_output_card_names_the_file_when_the_daemon_does() {
    let mut view = output_view();
    view["change"]["name"] = json!("find\u{200b}ings.md");
    view["change"]["step"] = json!("Check the retry");
    assert_eq!(
        card(&view).facts,
        vec![
            "Removes the output o-4, a log from builder",
            "The record of o-4 stays in the list, marked removed",
            "The file findings.md",
            "A log file of 3 KB"
        ]
    );
}

#[test]
fn a_refactor_plan_still_says_its_size_and_kind() {
    let mut view = plan_view();
    view["change"]["kind"] = json!("refactor");
    let facts = card(&view).facts;
    assert!(facts.iter().any(|f| f.contains("refactor")), "{facts:?}");
}

fn recorded(sample: &str) -> Value {
    let mut view: Value = serde_json::from_str(sample).expect("json");
    view["expiresMs"] = json!(crate::inbox::family_fixtures::NOW + 14 * 60_000);
    view
}

#[test]
fn the_daemons_plan_card_makes_the_card_the_app_reads() {
    let card = card(&recorded(include_str!("../bots/samples/card_plan.json")));
    assert_eq!(card.labels, labels(&json!({"kind": "plan"})));
    assert_eq!(
        card.facts,
        vec![
            "It touches 1 protected file: Cargo.lock",
            "Changes 1 file: crates/a.rs",
            "Adds 1 file: crates/b.rs",
            "Size L, kind refactor",
            "For issue #5",
            "The plan splits the work into 2 parts",
        ]
    );
    let words = card.value.expect("box");
    assert!(words.text.contains("Make it work"));
    assert!(words.text.contains("- Write the retry"));
}

#[test]
fn the_daemons_approve_and_priority_cards_make_the_cards_the_app_reads() {
    let approve = card(&recorded(include_str!(
        "../bots/samples/card_work_approve.json"
    )));
    assert_eq!(
        approve.facts,
        vec!["Approves a proposed item in the project acme/app"]
    );
    assert_eq!(approve.value.expect("box").text, "Retry the upload");
    let priority = card(&recorded(include_str!(
        "../bots/samples/card_work_priority.json"
    )));
    assert_eq!(
        priority.facts,
        vec!["Changes the priority of an item in the project acme/app from low to high"]
    );
    assert_eq!(priority.value.expect("box").text, "Retry the upload");
}

#[test]
fn the_daemons_output_card_names_the_file() {
    let card = card(&recorded(include_str!(
        "../bots/samples/card_output_change.json"
    )));
    assert!(
        card.facts.contains(&"The file findings.md".to_string()),
        "{:?}",
        card.facts
    );
}
