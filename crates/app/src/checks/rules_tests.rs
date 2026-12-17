use super::rules::{detail, feature_line, parse, title, tool_line, ToolLine};
use notchling_locale as t;
use serde_json::json;

#[test]
fn every_rule_has_a_title_and_a_detail() {
    for id in ["proven", "person", "grader", "doors", "corrections"] {
        assert!(title(id).is_some_and(|t| !t.is_empty()), "{id}");
        assert!(detail(id).is_some_and(|t| !t.is_empty()), "{id}");
    }
    assert!(title("agents_never_merge").is_none());
}

#[test]
fn every_feature_names_what_it_switches() {
    for feature in [
        "gate_on_stop",
        "reviewer",
        "verifier",
        "delivery_tiers",
        "mistake_log",
    ] {
        assert!(feature_line(feature).is_some(), "{feature}");
    }
    assert!(feature_line("merge").is_none());
}

#[test]
fn the_reply_parses_into_rows_and_skips_unknown_rules() {
    let reply = json!({
        "project": "site",
        "rules": [
            {"rule": "proven", "on": true, "feature": "gate_on_stop", "settable": true,
             "coverage": [{"tool": "claude", "title": "Claude Code", "kind": "native", "line": ""}]},
            {"rule": "doors", "on": false, "feature": "delivery_tiers", "settable": false, "coverage": []},
            {"rule": "merge", "on": true}
        ],
        "hardRule": {"id": "agents_never_merge", "on": true, "switch": false}
    });
    let rules = parse(&reply).expect("rules");
    assert_eq!(rules.project, "site");
    assert_eq!(rules.rows.len(), 2);
    assert!(rules.rows[0].on);
    assert!(rules.rows[0].settable);
    assert_eq!(rules.rows[0].tools[0].title, "Claude Code");
    assert!(!rules.rows[1].settable);
    assert!(rules.rows.iter().all(|r| !r.broken));
    assert!(parse(&json!({})).is_none());
}

#[test]
fn a_broken_row_has_no_switch_and_says_why() {
    let reply = json!({
        "rules": [
            {"rule": "proven", "on": true, "feature": "gate_on_stop", "settable": true, "broken": false},
            {"rule": "corrections", "on": false, "feature": "mistake_log", "settable": true, "broken": true}
        ]
    });
    let rules = parse(&reply).expect("rules");
    assert!(rules.rows[0].switchable());
    assert!(rules.rows[1].broken);
    assert!(!rules.rows[1].switchable());
    assert!(!t::settings::checks_rules_broken().is_empty());
}

#[test]
fn a_tool_line_names_the_tool() {
    for kind in ["native", "fallback", "gap", "pull_request"] {
        let line = tool_line(&ToolLine {
            title: "Codex".to_string(),
            kind: kind.to_string(),
        });
        assert!(line.contains("Codex"), "{kind}: {line}");
    }
}
