use super::*;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn scan_defaults_to_the_current_folder() {
    let parsed = parse(&words(&["scan", "--json"]), Path::new("/w")).ok();
    assert_eq!(
        parsed,
        Some(Args {
            op: ops::CHECKS_SCAN,
            path: Some(PathBuf::from("/w")),
            set: None,
            hash: None,
            json: true,
            socket: None,
        })
    );
}

#[test]
fn scorecard_without_a_path_asks_for_every_kept_card() {
    let parsed = parse(&words(&["scorecard"]), Path::new("/w")).ok();
    assert_eq!(parsed.as_ref().map(|p| p.path.clone()), Some(None));
    assert_eq!(parsed.map(|p| body(&p)), Some(json!({})));
}

#[test]
fn a_relative_path_is_made_absolute() {
    let parsed = parse(&words(&["scorecard", "app"]), Path::new("/w")).ok();
    let want = Path::new("/w").join("app").to_string_lossy().into_owned();
    assert_eq!(parsed.map(|p| body(&p)), Some(json!({ "path": want })));
}

#[test]
fn unknown_words_and_flags_are_usage_errors() {
    for list in [
        vec![],
        vec!["walk"],
        vec!["approve", "--set", "fast"],
        vec!["scan", "--fast"],
        vec!["scan", "a", "b"],
    ] {
        assert!(parse(&words(&list), Path::new("/w")).is_err(), "{list:?}");
    }
}

#[test]
fn text_names_layers_items_and_evidence() {
    let reply = json!({"scorecard": {
        "project": "/w/app", "stacks": ["rust"],
        "summary": {"good": 1, "partial": 0, "of": 7},
        "layers": [{"id": "L2-static", "state": "good", "items": [
            {"item": "format", "core": true, "state": "present", "packagesWith": 1, "packagesOf": 1,
             "evidence": [{"file": ".github/workflows/ci.yml", "line": 7, "text": "cargo fmt"}]},
            {"item": "dead-code", "core": false, "state": "missing", "evidence": []}
        ]}]
    }});
    let shown = text(&reply);
    assert!(shown.starts_with("/w/app (rust)\n1 of 7 layers good, 0 partial"));
    assert!(shown.contains("  yes  format  1 of 1 packages  .github/workflows/ci.yml:7"));
    assert!(shown.contains("  no   dead-code (optional)"));
    assert!(text(&json!({"scorecards": []})).starts_with("No scorecards yet"));
}

#[test]
fn request_approval_sends_the_set_the_folder_and_the_card_options() {
    let cwd = std::env::temp_dir().join("w");
    let (body, _) = ask_body(
        &words(&[
            "request-approval",
            "--set",
            "full",
            "app",
            "--reason",
            "the gate needs it",
            "--key",
            "k1",
            "--expires-in",
            "60",
            "--dry-run",
        ]),
        &cwd,
    )
    .expect("body");
    assert_eq!(body["path"], cwd.join("app").display().to_string());
    assert_eq!(body["set"], "full");
    assert_eq!(body["consent"]["reason"], "the gate needs it");
    assert_eq!(body["consent"]["key"], "k1");
    assert_eq!(body["consent"]["expiresInMs"], 60_000);
    assert_eq!(
        crate::consent_ops::options(&body),
        (
            Some("the gate needs it".to_string()),
            Some(60_000),
            Some("k1".to_string())
        )
    );
    assert_eq!(body["dryRun"], true);
}

#[test]
fn request_approval_defaults_to_the_current_folder_and_needs_a_set() {
    let cwd = std::env::temp_dir().join("w");
    let (body, _) = ask_body(&words(&["request-approval", "--set", "fast"]), &cwd).expect("body");
    assert_eq!(body["path"], cwd.display().to_string());
    assert!(body.get("dryRun").is_none());
    assert!(body["consent"].get("key").is_none());
    assert!(ask_body(&words(&["request-approval"]), &cwd).is_err());
    assert!(ask_body(
        &words(&["request-approval", "--set", "fast", "a", "b"]),
        &cwd
    )
    .is_err());
    let elsewhere = std::env::temp_dir().join("x").join("y");
    let shown = elsewhere.display().to_string();
    let (abs, _) =
        ask_body(&words(&["request-approval", "--set", "fast", &shown]), &cwd).expect("absolute");
    assert_eq!(abs["path"], shown);
}

#[test]
fn setup_sends_the_folder_retries_warm_and_reason() {
    let cwd = std::env::temp_dir().join("w");
    let (body, _) = setup_body(
        &words(&[
            "app",
            "--retries",
            "2",
            "--warm",
            "on",
            "--reason",
            "keep main green",
        ]),
        &cwd,
        false,
    )
    .expect("parse");
    assert_eq!(body["path"], json!(cwd.join("app").display().to_string()));
    assert_eq!(body["retries"], 2);
    assert_eq!(body["warm"], true);
    assert_eq!(body["consent"]["reason"], "keep main green");
    assert!(setup_body(&words(&["app"]), &cwd, false).is_err());
    assert!(setup_body(&words(&["--warm", "maybe", "--reason", "x"]), &cwd, false).is_err());
    assert!(setup_body(&words(&["--retries", "2", "--reason", "x"]), &cwd, true).is_err());
    let (off, _) = setup_body(&words(&["--reason", "slow"]), &cwd, true).expect("off");
    assert_eq!(off["path"], json!(cwd.display().to_string()));
}
