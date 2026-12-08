use crate::delivery_cli::delivery_text::{self, NOT_WRITTEN};
use crate::delivery_cli::{parse, request, Action, USAGE};
use crate::delivery_ops::MAX_PULLS;
use notchling_local_api::ops;
use serde_json::json;

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_string).collect()
}

#[test]
fn config_preview_takes_pairs_and_a_count_and_asks_the_preview_op() {
    let got = parse(&words(
        "config preview tiers.t0 [] size.t0Lines 250 --count 10 --project octo/hello",
    ))
    .expect("parse");
    assert_eq!(
        got.action,
        Action::ConfigPreview {
            pairs: vec![
                ("tiers.t0".into(), "[]".into()),
                ("size.t0Lines".into(), "250".into())
            ],
            count: Some(10),
        }
    );
    let (op, body) = request(&got);
    assert_eq!(op, ops::DELIVERY_CONFIG_PREVIEW);
    assert_eq!(
        body,
        json!({
            "project": "octo/hello",
            "count": 10,
            "changes": [
                {"key": "tiers.t0", "value": "[]"},
                {"key": "size.t0Lines", "value": "250"},
            ],
        })
    );
}

#[test]
fn config_preview_needs_a_project_pairs_and_a_count_in_range() {
    let refused = |line: &str| parse(&words(line)).expect_err(line);
    assert!(refused("config preview size.t0Lines 250").contains("--project is needed"));
    assert_eq!(
        refused("config preview size.t0Lines --project octo/hello"),
        USAGE
    );
    assert!(refused("config preview a 1 --count 0 --project octo/hello").contains("--count"));
    let too_many = format!(
        "config preview a 1 --count {} --project octo/hello",
        MAX_PULLS + 1
    );
    assert!(refused(&too_many).contains("--count"));
    assert!(refused("config get --count 5 --project octo/hello").contains("config preview"));
}

#[test]
fn config_preview_text_shows_both_counts_the_moved_pull_requests_and_that_nothing_was_written() {
    let reply = json!({
        "count": 3,
        "branch": "main",
        "judged": "paths, sizes and commits",
        "complete": false,
        "before": {"T0": 1, "T1": 1, "T2": 1},
        "after": {"T0": 0, "T1": 2, "T2": 1},
        "moved": [{"number": 7, "title": "Docs fix", "from": "T0", "to": "T1", "lines": 5, "files": 1}],
    });
    let text = delivery_text::config_preview(&reply);
    assert!(text.contains("The last 3 pull requests merged on main"));
    assert!(text.contains("Now:   T0 1, T1 1, T2 1"));
    assert!(text.contains("After: T0 0, T1 2, T2 1"));
    assert!(text.contains("#7 T0 -> T1  Docs fix (5 lines, 1 file)"));
    assert!(text.contains("Only part of the history was read."));
    assert!(text.ends_with(NOT_WRITTEN));
    let calm = delivery_text::config_preview(&json!({"count": 1, "moved": []}));
    assert!(calm.contains("No pull request would change tier."));
}
