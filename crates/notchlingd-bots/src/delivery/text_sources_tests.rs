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
            {"name": "rust-affected", "field": "checks.pr", "from": "delivery"},
            {"name": "fast-check", "field": "checks.pr", "from": "checks"},
            {"name": "repro", "field": "bugRepro.check"}
        ]
    });
    let text = unknown_lines(&row).join("\n");
    assert!(
        text.contains("Required checks no workflow reports:"),
        "{text}"
    );
    assert!(
        text.contains("rust-affected (in checks.pr of .notchling/delivery.json)"),
        "{text}"
    );
    assert!(
        text.contains("fast-check (from the ci part of .notchling/checks.json, for checks.pr)"),
        "{text}"
    );
    assert!(
        text.contains("repro (in bugRepro.check of .notchling/delivery.json)"),
        "{text}"
    );
}

#[test]
fn shows_unknown_and_unsure_names_together() {
    let row = json!({
        "unknownChecks": [{"name": "rust-affected", "field": "checks.pr", "from": "delivery"}],
        "unsureChecks": [{"name": "rust-test", "field": "checks.pr", "from": "delivery",
            "why": "filtered_trigger", "file": ".github/workflows/rust.yml", "filter": "paths"}]
    });
    let text = unknown_lines(&row).join("\n");
    assert!(
        text.contains("rust-test (in checks.pr) can't be checked: .github/workflows/rust.yml reports a required check but its paths filter"),
        "{text}"
    );
    assert!(
        text.contains("rust-affected (in checks.pr of .notchling/delivery.json)"),
        "{text}"
    );
}

#[test]
fn says_why_check_names_cannot_be_checked_and_how_to_fix_it() {
    let cases = [
        (
            json!({"why": "no_checkout"}),
            "Add the project's main checkout as a Checks folder",
        ),
        (
            json!({"why": "not_default_branch", "branch": "topic", "default": "main"}),
            "on topic, not main. Switch it to the default branch",
        ),
        (
            json!({"why": "workflow_unparsable", "file": ".github/workflows/ci.yml"}),
            "can't read workflow .github/workflows/ci.yml",
        ),
        (
            json!({"why": "local_changes", "file": ".notchling/delivery.json"}),
            ".notchling/delivery.json in the main checkout has changes",
        ),
        (
            json!({"why": "filtered_trigger", "file": ".github/workflows/rust.yml", "filter": "paths"}),
            ".github/workflows/rust.yml reports a required check but its paths filter",
        ),
        (
            json!({"why": "not_pushed", "default": "main"}),
            "differs from origin/main",
        ),
        (
            json!({"why": "workflows_unreadable"}),
            ".github/workflows folder of the main checkout can't be read",
        ),
    ];
    for (why, want) in cases {
        let row = json!({"project": "owner/app", "checksUnverifiable": why});
        let text = unknown_lines(&row).join("\n");
        assert!(
            text.contains("Required check names can't be checked:"),
            "{text}"
        );
        assert!(text.contains(want), "{text}");
    }
}
