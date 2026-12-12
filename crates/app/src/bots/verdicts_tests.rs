use serde_json::{json, Value};

use super::model::{Board, Raw};
use super::verdicts::*;
use super::wire::{fetch, verdicts_request};

fn row(number: u64, class: &str, outcome: &str) -> Value {
    json!({"project": "p", "repo": "o/r", "number": number, "class": class,
           "outcome": outcome, "detail": "", "duplicateOf": null, "missing": [],
           "test": null, "createdMs": 1_700_000_000_000_i64, "trust": "model"})
}

fn reply() -> Value {
    let mut dup = row(13, "bug", "duplicate");
    dup["duplicateOf"] = json!(7);
    let mut needs = row(14, "bug", "needs_details");
    needs["missing"] = json!(["version", "steps"]);
    let mut reproduced = row(12, "bug", "reproduced");
    reproduced["detail"] = json!("It crashes on start.");
    reproduced["test"] = json!("tests::crash_on_start");
    json!({"project": "p", "verdicts": [reproduced, dup, needs]})
}

#[test]
fn a_reply_becomes_rows_and_is_capped() {
    let verdicts = verdicts_of(&reply());
    assert_eq!(verdicts.rows.len(), 3);
    assert_eq!(verdicts.rows[0].number, 12);
    assert_eq!(verdicts.rows[1].duplicate_of, Some(7));
    assert_eq!(verdicts.rows[2].missing, ["version", "steps"]);
    let many: Vec<Value> = (0..9).map(|n| row(n, "bug", "fits")).collect();
    let capped = verdicts_of(&json!({"verdicts": many}));
    assert_eq!(capped.rows.len(), VERDICTS_SHOWN);
    assert_eq!(capped.rows[0].number, 0);
}

#[test]
fn rows_without_the_needed_fields_are_skipped() {
    let reply = json!({"verdicts": [
        {"number": 1, "class": "bug", "outcome": "fits"},
        {"repo": "o/r", "class": "bug", "outcome": "fits"},
        {"repo": "o/r", "number": 3, "outcome": "fits"},
        {"repo": "o/r", "number": 4, "class": "bug"},
        {"repo": "o/r", "number": 5, "class": "bug", "outcome": "fits"}]});
    let verdicts = verdicts_of(&reply);
    assert_eq!(verdicts.rows.len(), 1);
    assert_eq!(verdicts.rows[0].number, 5);
    assert!(verdicts_of(&json!({})).rows.is_empty());
}

#[test]
fn model_text_is_flattened_and_cut() {
    let mut value = row(1, "bug", "needs_details");
    value["detail"] = json!(format!(
        "a\u{0}b\nc\u{202e}{}",
        "x".repeat(DETAIL_CHARS * 3)
    ));
    value["missing"] = json!([
        "y".repeat(MISSING_CHARS * 3),
        "a\u{200b}b",
        "",
        "c",
        "d",
        "e",
        "f",
        "g"
    ]);
    value["test"] = json!(format!("t\n{}", "z".repeat(TEST_CHARS * 3)));
    let parsed = &verdicts_of(&json!({"verdicts": [value]})).rows[0];
    assert_eq!(parsed.detail.chars().count(), DETAIL_CHARS);
    assert!(parsed.detail.starts_with("ab c"));
    assert!(parsed.detail.ends_with('\u{2026}'));
    assert_eq!(parsed.missing.len(), MISSING_SHOWN);
    assert_eq!(parsed.missing[0].chars().count(), MISSING_CHARS);
    assert_eq!(parsed.missing[1], "ab");
    assert_eq!(parsed.missing[2], "c");
    let test = parsed.test.as_deref().expect("a test name");
    assert_eq!(test.chars().count(), TEST_CHARS);
    assert!(test.starts_with("t "));
}

#[test]
fn an_empty_test_name_is_no_test() {
    let mut value = row(1, "bug", "reproduced");
    value["test"] = json!("  \n ");
    assert_eq!(
        verdicts_of(&json!({"verdicts": [value]})).rows[0].test,
        None
    );
}

#[test]
fn unknown_words_become_other_and_failed() {
    let reply = json!({"verdicts": [row(1, "chore\u{202e}", "maybe"), row(2, "bug", "fits")]});
    let verdicts = verdicts_of(&reply);
    assert_eq!(verdicts.rows[0].class, "other");
    assert_eq!(verdicts.rows[0].outcome, "failed");
    assert_eq!(verdicts.rows[1].class, "bug");
    assert_eq!(verdicts.rows[1].outcome, "fits");
}

#[test]
fn the_line_names_the_issue_its_class_and_its_outcome() {
    let line = |class: &str, outcome: &str| {
        verdict_line(&verdicts_of(&json!({"verdicts": [row(12, class, outcome)]})).rows[0])
    };
    assert_eq!(line("bug", "reproduced"), "#12 · Bug · Reproduced");
    assert_eq!(line("feature", "fits"), "#12 · Feature · Fits the goals");
    assert_eq!(
        line("enhancement", "no_fit"),
        "#12 · Enhancement · Does not fit"
    );
    assert_eq!(line("other", "duplicate"), "#12 · Other · Duplicate");
    assert_eq!(line("bug", "not_reproduced"), "#12 · Bug · Not reproduced");
    assert_eq!(line("bug", "needs_details"), "#12 · Bug · Needs details");
    assert_eq!(line("bug", "unverified"), "#12 · Bug · Not checked");
    assert_eq!(line("bug", "other"), "#12 · Bug · Not a bug or feature");
    assert_eq!(line("bug", "failed"), "#12 · Bug · Check failed");
}

#[test]
fn the_note_says_what_each_outcome_needs_said() {
    let verdicts = verdicts_of(&reply());
    assert_eq!(
        verdict_note(&verdicts.rows[0]).as_deref(),
        Some("tests::crash_on_start")
    );
    assert_eq!(
        verdict_note(&verdicts.rows[1]).as_deref(),
        Some("Same as #7")
    );
    assert_eq!(
        verdict_note(&verdicts.rows[2]).as_deref(),
        Some("Missing: version, steps")
    );
    let mut value = row(1, "bug", "reproduced");
    value["detail"] = json!("It crashes.");
    let no_test = &verdicts_of(&json!({"verdicts": [value]})).rows[0];
    assert_eq!(verdict_note(no_test).as_deref(), Some("It crashes."));
}

#[test]
fn a_note_falls_back_to_the_detail_and_may_be_absent() {
    let with_detail = |outcome: &str| {
        let mut value = row(1, "bug", outcome);
        value["detail"] = json!("because");
        verdicts_of(&json!({"verdicts": [value]})).rows.remove(0)
    };
    for outcome in [
        "not_reproduced",
        "unverified",
        "fits",
        "no_fit",
        "other",
        "failed",
        "duplicate",
        "needs_details",
    ] {
        assert_eq!(
            verdict_note(&with_detail(outcome)).as_deref(),
            Some("because"),
            "{outcome}"
        );
    }
    let bare = verdicts_of(&json!({"verdicts": [row(1, "bug", "fits")]}))
        .rows
        .remove(0);
    assert_eq!(verdict_note(&bare), None);
}

#[test]
fn the_request_is_the_read_op_with_the_limit() {
    let request = verdicts_request("p");
    assert_eq!(request.op, "bots.verdicts");
    assert_eq!(
        request.args,
        json!({"project": "p", "limit": VERDICTS_SHOWN})
    );
}

#[test]
fn the_board_carries_each_projects_verdicts() {
    let raw = Raw {
        on: true,
        bots: json!({"bots": [
            {"bot": "verifier", "project": "p", "level": "active"},
            {"bot": "verifier", "project": "q", "level": "active"}]}),
        verdicts: vec![("p".into(), reply())],
        ..Raw::default()
    };
    let board = Board::from_raw(&raw, 0);
    let card = |name: &str| {
        board
            .active
            .iter()
            .chain(&board.quiet)
            .find(|c| c.name == name)
            .expect("card")
    };
    assert_eq!(card("p").verdicts.rows.len(), 3);
    assert!(card("q").verdicts.rows.is_empty());
}

#[test]
fn fetch_asks_for_the_verdicts_of_each_project_and_survives_a_failure() {
    let seen = std::cell::RefCell::new(Vec::new());
    let read = |request: &crate::acting::Request| {
        seen.borrow_mut()
            .push((request.op, request.args["project"].clone()));
        match request.op {
            "bots.list" => Ok(json!({"on": true, "bots": [
                {"bot": "v", "project": "p"}, {"bot": "v", "project": "q"}]})),
            "bots.verdicts" if request.args["project"] == "q" => {
                Err("unknown op bots.verdicts".into())
            }
            "bots.verdicts" => Ok(reply()),
            _ => Ok(json!({"items": [], "runs": []})),
        }
    };
    let raw = fetch(&read).expect("raw");
    let asked: Vec<_> = seen
        .borrow()
        .iter()
        .filter(|(op, _)| *op == "bots.verdicts")
        .map(|(_, project)| project.clone())
        .collect();
    assert_eq!(asked, [json!("p"), json!("q")]);
    assert_eq!(raw.verdicts.len(), 1);
    assert_eq!(raw.verdicts[0].0, "p");
}

#[test]
fn reporter_confidence_and_place_show_as_words_and_unknown_words_are_dropped() {
    let mut value = row(4, "bug", "reproduced");
    value["reporter"] = json!("collaborator");
    value["confidence"] = json!("high");
    value["ranOn"] = json!("mac");
    let mut other = row(5, "bug", "not_reproduced");
    other["reporter"] = json!("stranger");
    other["confidence"] = json!("low");
    other["ranOn"] = json!("m1");
    let mut odd = row(6, "bug", "failed");
    odd["reporter"] = json!("admin");
    odd["confidence"] = json!("certain");
    let mut fell_back = row(7, "bug", "reproduced");
    fell_back["ranOn"] = json!("offline:m1");
    let rows = verdicts_of(&json!({"verdicts": [value, other, odd, fell_back]})).rows;
    assert_eq!(
        verdict_facts(&rows[3]).last().map(String::as_str),
        Some("Tried on this Mac (m1 was offline)")
    );
    assert_eq!(
        verdict_facts(&rows[0]),
        ["From a collaborator", "Confident", "Tried on this Mac"]
    );
    assert_eq!(
        verdict_facts(&rows[1]),
        ["From outside the project", "Not confident", "Tried on m1"]
    );
    assert!(verdict_facts(&rows[2]).is_empty());
    assert!(verdict_facts(&verdicts_of(&reply()).rows[0]).is_empty());
}
