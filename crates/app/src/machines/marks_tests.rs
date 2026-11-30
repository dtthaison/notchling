use serde_json::json;

use super::*;

#[test]
fn a_node_lists_its_marks_in_a_fixed_order() {
    let marks = Marks::from_reply(&json!({"marks": [
        {"node": "m1", "kind": "publish", "atOnce": null, "tools": []},
        {"node": "m1", "kind": "checks", "atOnce": 2, "tools": ["cargo", "git"]},
        {"node": "m1", "kind": "model", "atOnce": 1, "tools": []}
    ]}));
    assert_eq!(
        marks.lines("m1"),
        [
            "Runs checks, 2 at once, with cargo, git",
            "Runs models, 1 at once",
            "Publishes"
        ]
    );
}

#[test]
fn a_node_without_marks_has_no_lines() {
    let marks = fixed_marks();
    assert!(marks.lines("sd").is_empty());
    assert!(Marks::default().is_empty());
    assert!(!marks.is_empty());
}

#[test]
fn an_unknown_kind_a_nameless_row_and_a_repeat_are_dropped() {
    let marks = Marks::from_reply(&json!({"marks": [
        {"node": "m1", "kind": "coffee", "atOnce": 1},
        {"kind": "checks"},
        {"node": "  ", "kind": "checks"},
        {"node": "m1", "kind": "checks", "atOnce": 1},
        {"node": "m1", "kind": "checks", "atOnce": 5}
    ]}));
    assert_eq!(marks.of("m1").len(), 1);
    assert_eq!(marks.of("m1")[0].at_once, Some(1));
}

#[test]
fn names_are_cleaned_and_counts_are_bounded() {
    let marks = Marks::from_reply(&json!({"marks": [
        {"node": "m\u{202e}1", "kind": "checks", "atOnce": 100000,
         "tools": ["a", "b", "c", "d", "e", "f", "g", "h"]}
    ]}));
    let mark = &marks.of("m1")[0];
    assert_eq!(mark.at_once, Some(99));
    assert_eq!(mark.tools.len(), 6);
}

#[test]
fn a_reply_without_marks_is_empty() {
    assert!(Marks::from_reply(&json!({})).is_empty());
    assert!(Marks::from_reply(&json!({"marks": "x"})).is_empty());
}

#[test]
fn the_fixed_feed_answers_and_a_failing_one_says_why() {
    assert_eq!(FixedMarks(Ok(fixed_marks())).get(), Ok(fixed_marks()));
    assert_eq!(
        FixedMarks(Err(MarksError::NotRunning)).get(),
        Err(MarksError::NotRunning)
    );
}

#[test]
fn the_words_come_from_the_locale() {
    assert_eq!(Marks::heading(), "Bot work");
    assert_eq!(Marks::none_word(), "No bot work");
}
