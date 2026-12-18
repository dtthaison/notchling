use super::*;
use serde_json::json;

#[test]
fn says_where_each_value_came_from() {
    let row = json!({
        "project": "owner/app",
        "sources": {
            "checksPr": {"from": "checks", "sets": ["fast"], "names": ["guard", "rust-affected"]},
            "checksTrain": {"from": "delivery", "why": "changed", "set": "full"}
        }
    });
    let text = lines(&row).join("\n");
    assert!(text.contains("Where its checks come from:"), "{text}");
    assert!(
        text.contains("Pull request checks: .notchling/delivery.json and Checks set fast (adds guard, rust-affected)"),
        "{text}"
    );
    assert!(
        text.contains(
            "Train checks: .notchling/delivery.json (set full changed since it was approved)"
        ),
        "{text}"
    );
    assert!(!text.contains("Flaky"), "{text}");
}

#[test]
fn says_why_checks_were_left_out() {
    let row = json!({
        "sources": {
            "checksPr": {"from": "delivery", "why": "no_main_checkout"},
            "checksTrain": {"from": "delivery", "why": "ci_broken", "problem": "ci.pr names an unknown set: gone"}
        }
    });
    let text = lines(&row).join("\n");
    assert!(
        text.contains("no approved Checks set in the repository's main checkout"),
        "{text}"
    );
    assert!(
        text.contains("the ci part of .notchling/checks.json is broken"),
        "{text}"
    );
}

#[test]
fn says_when_approved_under_another_path() {
    let row = json!({
        "sources": {
            "checksPr": {"from": "delivery", "why": "other_path"},
            "checksTrain": {"from": "delivery", "why": "other_path"}
        }
    });
    let text = lines(&row).join("\n");
    assert!(
        text.contains("the main checkout was approved under another path"),
        "{text}"
    );
    assert!(!text.contains("no approved Checks set"), "{text}");
}

#[test]
fn an_older_daemon_shows_nothing_extra() {
    assert!(lines(&json!({"project": "owner/app"})).is_empty());
    assert!(lines(&json!({"project": "owner/app", "sources": null})).is_empty());
    assert!(unknown_lines(&json!({"project": "owner/app"})).is_empty());
    assert!(unknown_lines(&json!({"unknownChecks": []})).is_empty());
}

#[test]
fn warns_of_required_checks_no_workflow_reports() {
    let row = json!({
        "project": "owner/app",
        "unknownChecks": [
            {"name": "rust-affected", "field": "checks.pr"},
            {"name": "repro", "field": "bugRepro.check"}
        ]
    });
    let text = unknown_lines(&row).join("\n");
    assert!(
        text.contains("Required checks no workflow reports:"),
        "{text}"
    );
    assert!(text.contains("rust-affected (in checks.pr)"), "{text}");
    assert!(text.contains("repro (in bugRepro.check)"), "{text}");
}
