use super::*;
use serde_json::json;

#[test]
fn says_where_each_value_came_from() {
    let row = json!({
        "project": "owner/app",
        "sources": {
            "checksPr": {"from": "checks", "sets": ["fast"]},
            "checksTrain": {"from": "delivery", "why": "changed", "set": "full"},
            "bugRepro": {"from": "delivery", "why": "no_ci"},
            "flaky": {"from": "ledger", "count": 2}
        }
    });
    let text = lines(&row).join("\n");
    assert!(text.contains("Where its checks come from:"), "{text}");
    assert!(
        text.contains("Pull request checks: Checks, set fast"),
        "{text}"
    );
    assert!(
        text.contains(
            "Train checks: .notchling/delivery.json (set full changed since it was approved)"
        ),
        "{text}"
    );
    assert!(
        text.contains("Bug repro check: .notchling/delivery.json (.notchling/checks.json names no CI checks for it)"),
        "{text}"
    );
    assert!(
        text.contains("Flaky tests: Checks mistake log, 2 tests"),
        "{text}"
    );
}

#[test]
fn an_older_daemon_shows_nothing_extra() {
    assert!(lines(&json!({"project": "owner/app"})).is_empty());
    assert!(lines(&json!({"project": "owner/app", "sources": null})).is_empty());
}
