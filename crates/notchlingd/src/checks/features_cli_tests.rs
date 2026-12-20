use super::{propose_body, read_body, text_for};
use crate::limits_ops_tests::TempDir;
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::path::Path;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_read_takes_the_project_or_the_current_folder() {
    let cwd = Path::new("/work/shop");
    let (body, _) = read_body(&words(&[]), cwd).expect("parse");
    assert_eq!(body["path"], "/work/shop");
    let (body, scanned) = read_body(&words(&["web", "--json"]), cwd).expect("parse");
    assert_eq!(body["path"], *cwd.join("web").to_string_lossy());
    assert!(scanned.json);
    assert!(read_body(&words(&["a", "b"]), cwd).is_err());
}

#[test]
fn propose_carries_the_reason_key_expectation_and_dry_run() {
    let cwd = Path::new("/work/shop");
    let (body, _) = propose_body(
        &words(&[
            "--reason",
            "walk it",
            "--key",
            "k1",
            "--expect",
            "none",
            "--dry-run",
        ]),
        cwd,
    )
    .expect("parse");
    assert_eq!(body["path"], "/work/shop");
    assert_eq!(body["consent"]["reason"], "walk it");
    assert_eq!(body["consent"]["key"], "k1");
    assert_eq!(body.get("expectSha256"), Some(&Value::Null));
    assert_eq!(body["dryRun"], true);
    assert!(body.get("content").is_none());
    let sha = "a".repeat(64);
    let (body, _) = propose_body(&words(&["--expect", &sha]), cwd).expect("parse");
    assert_eq!(body["expectSha256"], json!(sha));
}

#[test]
fn propose_reads_the_file_given() {
    let tmp = TempDir::new("checks-features-cli");
    let file = tmp.path("features.json");
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).ok();
    }
    std::fs::write(&file, r#"{"version": 1, "features": []}"#).ok();
    let (body, _) = propose_body(
        &words(&["--file", &file.display().to_string()]),
        Path::new("/work"),
    )
    .expect("parse");
    assert_eq!(body["content"], json!({"version": 1, "features": []}));
    std::fs::write(&file, "not json").ok();
    assert!(propose_body(
        &words(&["--file", &file.display().to_string()]),
        Path::new("/work")
    )
    .is_err());
}

#[test]
fn the_text_lists_features_and_journeys() {
    let reply = json!({
        "project": "/p", "file": ".notchling/features.json", "found": true, "valid": true,
        "sha256": "ab", "error": null, "features": 1, "journeys": 1,
        "content": {"version": 1, "features": [{"id": "chat", "title": "Chat", "surfaces": ["mac-app"],
            "entryPoints": ["Chat window"], "journeys": [{"id": "main", "title": "Send a reply"}]}]}
    });
    let text = text_for(ops::CHECKS_FEATURES, &reply);
    assert!(text.contains("chat  Chat  [mac-app]"), "{text}");
    assert!(text.contains("> Chat window"));
    assert!(text.contains("- main  Send a reply"));
    let none = json!({"project": "/p", "file": ".notchling/features.json", "found": false});
    assert!(text_for(ops::CHECKS_FEATURES, &none).contains("checks features draft"));
    let bad = json!({"project": "/p", "file": "f", "found": true, "sha256": "ab", "error": "version 3 is not known"});
    assert!(text_for(ops::CHECKS_FEATURES, &bad).contains("not valid: version 3"));
    let draft = json!({"project": "/p", "features": 0, "journeys": 0, "sources": [], "draft": {"features": []}});
    assert!(text_for(ops::CHECKS_FEATURES_DRAFT, &draft).contains("checks features propose /p"));
}
