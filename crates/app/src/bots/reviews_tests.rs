use serde_json::{json, Value};

use super::model::{Board, Raw};
use super::reviews::*;
use super::wire::{feedback_request, fetch, reviews_request};

fn reply() -> Value {
    json!({"project": "p", "reviews": [
        {"repo": "o/r", "pull": 7, "head": "abcdef1234", "verdict": "changes", "total": 5,
         "feedback": null, "findingsCut": false,
         "findings": [
            {"claim": "a\u{0}b\nc", "severity": "high", "file": "src/x.rs", "line": 12},
            {"claim": "two", "severity": "low", "file": "y", "line": 1},
            {"claim": "three", "severity": "low", "file": "y", "line": 2},
            {"claim": "four", "severity": "low", "file": "y", "line": 3}]},
        {"repo": "o/r", "pull": 8, "head": "1111111111", "verdict": "failed", "total": 0,
         "feedback": "useful", "findings": []},
        {"repo": "o/r", "pull": 9, "head": "2222222222", "verdict": "merge", "total": 0,
         "feedback": "not_useful", "findings": []}],
        "precision": {"useful": 3, "notUseful": 1}})
}

#[test]
fn a_reply_becomes_rows_with_capped_findings() {
    let reviews = reviews_of(&reply());
    assert_eq!(reviews.rows.len(), 3);
    let first = &reviews.rows[0];
    assert_eq!(first.pull, 7);
    assert_eq!(first.short_head, "abcdef1");
    assert_eq!(first.findings.len(), FINDINGS_SHOWN);
    assert!(first.more);
    assert_eq!(first.findings[0].claim, "ab c");
    assert_eq!(reviews.useful, 3);
    assert_eq!(reviews.rated(), 4);
}

#[test]
fn model_text_is_flattened_and_cut() {
    let long = "x".repeat(CLAIM_CHARS * 3);
    let reply = json!({"reviews": [{"repo": "o/r", "pull": 1, "head": "h", "total": 1,
        "findings": [{"claim": long, "severity": "high\u{202e}", "file": "f", "line": 1}]}]});
    let row = &reviews_of(&reply).rows[0];
    assert_eq!(row.findings[0].claim.chars().count(), CLAIM_CHARS);
    assert!(row.findings[0].claim.ends_with('\u{2026}'));
    assert_eq!(row.findings[0].severity, "high");
}

#[test]
fn only_an_unrated_review_with_findings_can_be_rated() {
    let reviews = reviews_of(&reply());
    assert!(rateable(&reviews.rows[0]));
    assert!(!rateable(&reviews.rows[1]));
    assert!(!rateable(&reviews.rows[2]));
}

#[test]
fn lines_read_from_messages() {
    let reviews = reviews_of(&reply());
    assert_eq!(
        summary_line(&reviews.rows[0]),
        "Pull request #7 at abcdef1 · 5 findings"
    );
    assert!(summary_line(&reviews.rows[1]).ends_with("Not reviewed"));
    assert!(summary_line(&reviews.rows[2]).ends_with("No findings"));
    assert_eq!(
        precision_line(&reviews),
        "3 of 4 rated findings were useful"
    );
    assert_eq!(precision_line(&Reviews::default()), "Nothing is rated yet");
}

#[test]
fn a_review_in_part_never_reads_as_clean() {
    let line = |total: u32| {
        let reply = json!({"reviews": [{"repo": "o/r", "pull": 1, "head": "h",
            "verdict": "partial", "total": total, "findings": []}]});
        summary_line(&reviews_of(&reply).rows[0])
    };
    assert_eq!(
        line(0),
        "Pull request #1 at h · Reviewed in part: no problems in what was read"
    );
    assert_eq!(
        line(1),
        "Pull request #1 at h · Reviewed in part: 1 finding"
    );
    assert_eq!(
        line(3),
        "Pull request #1 at h · Reviewed in part: 3 findings"
    );
}

#[test]
fn rating_sends_the_apps_feedback_op() {
    let reviews = reviews_of(&reply());
    let request = feedback_request("p", &reviews.rows[0], false);
    assert_eq!(request.op, "bots.feedback");
    assert_eq!(
        request.args,
        json!({"project": "p", "repo": "o/r", "pull": 7, "head": "abcdef1234", "useful": false})
    );
    assert_eq!(reviews_request("p").op, "bots.reviews");
}

#[test]
fn the_board_carries_each_projects_reviews() {
    let raw = Raw {
        on: true,
        bots: json!({"bots": [{"bot": "reviewer", "project": "p", "level": "active"}]}),
        reviews: vec![("p".into(), reply())],
        ..Raw::default()
    };
    let board = Board::from_raw(&raw, 0);
    let card = board
        .active
        .iter()
        .chain(&board.quiet)
        .next()
        .expect("card");
    assert_eq!(card.reviews.rows.len(), 3);
}

#[test]
fn fetch_asks_for_the_reviews_of_each_project() {
    let seen = std::cell::RefCell::new(Vec::new());
    let read = |request: &crate::acting::Request| {
        seen.borrow_mut().push(request.op);
        match request.op {
            "bots.list" => Ok(json!({"on": true, "bots": [{"bot": "r", "project": "p"}]})),
            "bots.reviews" => Ok(reply()),
            _ => Ok(json!({"items": [], "runs": []})),
        }
    };
    let raw = fetch(&read).expect("raw");
    assert!(seen.borrow().contains(&"bots.reviews"));
    assert_eq!(raw.reviews.len(), 1);
}

#[test]
fn plain_drops_the_invisible_characters_the_daemon_drops() {
    for c in [
        '\u{00AD}',
        '\u{061C}',
        '\u{180E}',
        '\u{200B}',
        '\u{202E}',
        '\u{FEFF}',
        '\u{E0000}',
        '\u{E0041}',
        '\u{E007F}',
        '\u{E0100}',
        '\u{E01EF}',
    ] {
        assert_eq!(plain(&format!("a{c}b"), 20), "ab", "{:X}", c as u32);
    }
    assert_eq!(plain("a\u{E01F0}b", 20), "a\u{E01F0}b");
}

#[test]
fn only_a_github_review_link_reaches_the_row() {
    let row = |url: &str| {
        let reply = json!({"reviews": [{"repo": "o/r", "pull": 1, "head": "h", "total": 0,
            "findings": [], "reviewUrl": url}]});
        reviews_of(&reply).rows[0].review_url.clone()
    };
    let good = "https://github.com/o/r/pull/1#pullrequestreview-9";
    assert_eq!(row(good), Some(good.to_string()));
    assert_eq!(row("http://github.com/o/r/pull/1"), None);
    assert_eq!(row("https://evil.example/o/r"), None);
    assert_eq!(row("https://github.com/o/r pull"), None);
    assert_eq!(reviews_of(&reply()).rows[0].review_url, None);
}

#[test]
fn a_review_that_asked_for_changes_never_reads_as_clean() {
    let asked = "Changes asked for, with no named place";
    for (verdict, ends) in [
        ("merge", "No findings"),
        ("changes", asked),
        ("not_right", asked),
    ] {
        let reply = json!({"reviews": [{"repo": "o/r", "pull": 1, "head": "h",
            "verdict": verdict, "total": 0, "findings": []}]});
        let line = summary_line(&reviews_of(&reply).rows[0]);
        assert!(line.ends_with(ends), "{verdict}: {line}");
    }
}
