use super::fake::{host, repo, Script, A};
use crate::delivery::config::Config;
use crate::delivery::date::ymd;
use crate::delivery::train::host::{Host, HostError};
use crate::delivery::train::quarantine::parse;
use crate::delivery::train::support::NOW;
use crate::delivery::train::types::Flaky;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::sync::Arc;

const FILE: &str = "/contents/.notchling/quarantine.json?ref=main";

fn flaky(test: &str) -> Flaky {
    Flaky {
        test: test.into(),
        check: "rust-test".into(),
        os: None,
        evidence: vec![
            "https://github.com/o/n/actions/runs/1".into(),
            "https://github.com/o/n/actions/runs/2".into(),
        ],
    }
}

fn file(text: &str) -> Value {
    json!({"sha": "f1", "content": STANDARD.encode(text.as_bytes())})
}

fn world(existing: Option<&str>) -> Arc<Script> {
    let script = Script::new();
    script.on("GET", "/pulls?state=open", 200, json!([]));
    script.on("GET", "", 200, json!({"default_branch": "main"}));
    script.on(
        "GET",
        "/git/ref/heads/main",
        200,
        json!({"object": {"sha": A}}),
    );
    match existing {
        Some(text) => script.on("GET", FILE, 200, file(text)),
        None => script.on("GET", FILE, 404, json!({})),
    };
    script.on("POST", "/issues", 201, json!({"number": 41}));
    script.on("POST", "/git/refs", 201, json!({}));
    script.on(
        "PUT",
        "/contents/.notchling/quarantine.json",
        201,
        json!({}),
    );
    script.on("POST", "/pulls", 201, json!({"number": 77}));
    script
}

fn put_text(script: &Script) -> String {
    let put = &script.bodies("PUT", "/contents/.notchling/quarantine.json")[0];
    let raw = put["content"].as_str().unwrap();
    String::from_utf8(STANDARD.decode(raw).unwrap()).unwrap()
}

#[test]
fn a_flake_opens_an_issue_and_a_pull_request_that_adds_the_entry() {
    let script = world(None);
    let number = host(&script)
        .quarantine(&repo(), &Config::defaults(), &[flaky("rust-test")], NOW)
        .unwrap();
    assert_eq!(number, 77);
    let issue = &script.bodies("POST", "/issues")[0];
    assert_eq!(issue["title"], "Flaky test: rust-test");
    let entries = parse(&put_text(&script)).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].test, "rust-test");
    assert_eq!(entries[0].issue, 41);
    assert_eq!(entries[0].added, ymd(NOW));
    let put = &script.bodies("PUT", "/contents/.notchling/quarantine.json")[0];
    assert!(put["branch"]
        .as_str()
        .unwrap()
        .starts_with("agent/delivery-quarantine-"));
    let pull = &script.bodies("POST", "/pulls")[0];
    assert_eq!(pull["base"], "main");
    assert!(pull["title"].as_str().unwrap().contains("rust-test"));
    assert!(pull["body"].as_str().unwrap().contains("part of #41"));
}

#[test]
fn nothing_is_written_to_the_default_branch() {
    let script = world(None);
    host(&script)
        .quarantine(&repo(), &Config::defaults(), &[flaky("rust-test")], NOW)
        .unwrap();
    for (method, tail) in script.repo_calls() {
        assert!(
            !tail.starts_with("/git/refs/heads/main") && !(method == "PATCH"),
            "{method} {tail}"
        );
    }
    for body in script.bodies("PUT", "/contents/.notchling/quarantine.json") {
        assert_ne!(body["branch"], "main");
    }
}

#[test]
fn an_open_quarantine_pull_request_is_returned_without_opening_another() {
    let script = world(None);
    script.on(
        "GET",
        "/pulls?state=open",
        200,
        json!([{
            "number": 12,
            "head": {"ref": "agent/delivery-quarantine-abc", "repo": {"full_name": "o/n"}},
        }]),
    );
    let number = host(&script)
        .quarantine(&repo(), &Config::defaults(), &[flaky("rust-test")], NOW)
        .unwrap();
    assert_eq!(number, 12);
    assert!(script.bodies("POST", "/issues").is_empty());
    assert!(script.bodies("POST", "/pulls").is_empty());
}

#[test]
fn a_pull_request_from_a_fork_with_the_same_branch_name_does_not_count() {
    let script = world(None);
    script.on(
        "GET",
        "/pulls?state=open",
        200,
        json!([{
            "number": 12,
            "head": {"ref": "agent/delivery-quarantine-abc", "repo": {"full_name": "x/n"}},
        }]),
    );
    let number = host(&script)
        .quarantine(&repo(), &Config::defaults(), &[flaky("rust-test")], NOW)
        .unwrap();
    assert_eq!(number, 77);
}

#[test]
fn the_new_entry_joins_the_ones_already_there_in_order() {
    let existing = r#"[{"test":"zed","check":"rust-test","issue":3,"added":"2026-12-01","expires":"2099-01-01","evidence":["https://x.test/1","https://x.test/2"]}]"#;
    let script = world(Some(existing));
    host(&script)
        .quarantine(&repo(), &Config::defaults(), &[flaky("alpha")], NOW)
        .unwrap();
    let tests: Vec<String> = parse(&put_text(&script))
        .unwrap()
        .into_iter()
        .map(|e| e.test)
        .collect();
    assert_eq!(tests, vec!["alpha", "zed"]);
    let put = &script.bodies("PUT", "/contents/.notchling/quarantine.json")[0];
    assert_eq!(put["sha"], "f1");
}

#[test]
fn a_test_that_is_already_quarantined_opens_nothing() {
    let existing = r#"[{"test":"rust-test","check":"rust-test","issue":3,"added":"2026-12-01","expires":"2099-01-01","evidence":["https://x.test/1","https://x.test/2"]}]"#;
    let script = world(Some(existing));
    let err = host(&script)
        .quarantine(&repo(), &Config::defaults(), &[flaky("rust-test")], NOW)
        .unwrap_err();
    assert!(matches!(err, HostError::Refused(_)));
    assert!(script.bodies("POST", "/issues").is_empty());
}

#[test]
fn a_flake_with_one_run_of_evidence_is_refused_before_an_issue_is_opened() {
    let script = world(None);
    let mut thin = flaky("rust-test");
    thin.evidence.truncate(1);
    let err = host(&script)
        .quarantine(&repo(), &Config::defaults(), &[thin], NOW)
        .unwrap_err();
    assert!(matches!(err, HostError::Refused(_)));
    assert!(script.bodies("POST", "/issues").is_empty());
}

#[test]
fn a_full_quarantine_refuses_a_new_test() {
    let mut config = Config::defaults();
    config.quarantine.max = 1;
    let existing = r#"[{"test":"zed","check":"rust-test","issue":3,"added":"2026-12-01","expires":"2099-01-01","evidence":["https://x.test/1","https://x.test/2"]}]"#;
    let script = world(Some(existing));
    let err = host(&script)
        .quarantine(&repo(), &config, &[flaky("alpha")], NOW)
        .unwrap_err();
    assert!(err.to_string().contains("most tests allowed"));
    assert!(script.bodies("POST", "/issues").is_empty());
}

#[test]
fn a_file_on_main_that_does_not_parse_is_not_overwritten() {
    let script = world(Some("{\"not\": \"a list\"}"));
    let err = host(&script)
        .quarantine(&repo(), &Config::defaults(), &[flaky("rust-test")], NOW)
        .unwrap_err();
    assert!(matches!(err, HostError::Refused(_)));
    assert!(script
        .bodies("PUT", "/contents/.notchling/quarantine.json")
        .is_empty());
}

#[test]
fn two_flakes_get_two_issues_and_one_pull_request() {
    let script = world(None);
    host(&script)
        .quarantine(
            &repo(),
            &Config::defaults(),
            &[flaky("alpha"), flaky("beta")],
            NOW,
        )
        .unwrap();
    assert_eq!(script.bodies("POST", "/issues").len(), 2);
    assert_eq!(script.bodies("POST", "/pulls").len(), 1);
    assert_eq!(parse(&put_text(&script)).unwrap().len(), 2);
}

#[test]
fn a_refused_write_is_said_not_swallowed() {
    let script = world(None);
    script.on("POST", "/pulls", 403, json!({}));
    let err = host(&script)
        .quarantine(&repo(), &Config::defaults(), &[flaky("rust-test")], NOW)
        .unwrap_err();
    assert!(matches!(err, HostError::Unavailable(_)));
}
