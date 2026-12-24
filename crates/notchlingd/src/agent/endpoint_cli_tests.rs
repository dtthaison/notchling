use super::*;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn scanned(action: &str, list: &[&str]) -> Result<Scanned, String> {
    scan(&words(list), USAGE, own_for(action))
}

#[test]
fn add_with_a_preset_asks_for_the_endpoint() {
    let s = scanned(
        "add",
        &["work", "--preset", "openrouter", "--vault-entry", "or"],
    )
    .unwrap();
    let body = request("add", &s).unwrap();
    assert_eq!(body["action"], "add");
    assert_eq!(body["name"], "work");
    assert_eq!(body["preset"], "openrouter");
    assert_eq!(body["vaultEntry"], "or");
    assert!(body.get("dryRun").is_none());
}

#[test]
fn add_needs_a_preset_or_a_url() {
    let s = scanned("add", &["work"]).unwrap();
    let e = request("add", &s).unwrap_err();
    assert!(e.contains("--preset or --url"), "{e}");
}

#[test]
fn add_with_a_url_and_the_card_options() {
    let s = scanned(
        "add",
        &[
            "box",
            "--url",
            "http://localhost:8080/v1",
            "--reason",
            "local model",
            "--expires-in",
            "60",
            "--key",
            "k1",
            "--dry-run",
        ],
    )
    .unwrap();
    let body = request("add", &s).unwrap();
    assert_eq!(body["url"], "http://localhost:8080/v1");
    assert_eq!(body["dryRun"], true);
    assert_eq!(body["consent"]["reason"], "local model");
    assert_eq!(body["consent"]["expiresInMs"], 60_000);
    assert_eq!(body["consent"]["key"], "k1");
}

#[test]
fn update_needs_something_to_change() {
    let s = scanned("update", &["work"]).unwrap();
    let e = request("update", &s).unwrap_err();
    assert!(e.contains("to change"), "{e}");
    let s = scanned("update", &["work", "--url", "https://x.example/v1"]).unwrap();
    assert_eq!(
        request("update", &s).unwrap()["url"],
        "https://x.example/v1"
    );
}

#[test]
fn remove_takes_only_a_name() {
    let s = scanned("remove", &["work"]).unwrap();
    let body = request("remove", &s).unwrap();
    assert_eq!(body["action"], "remove");
    assert!(body.get("url").is_none());
    assert!(scanned("remove", &["work", "--url", "x"]).is_err());
    let s = scanned("remove", &["a", "b"]).unwrap();
    assert!(request("remove", &s).is_err());
}

#[test]
fn a_key_flag_is_refused_in_every_spelling() {
    for flag in ["--api-key", "--apikey", "--token", "--secret", "--password"] {
        assert!(refuses_key(&words(&["add", "x", flag, "abc"])), "{flag}");
        assert!(
            refuses_key(&words(&["add", "x", &format!("{flag}=abc")])),
            "{flag}="
        );
    }
    assert!(!refuses_key(&words(&["add", "x", "--key", "idempotency"])));
    assert!(!refuses_key(&words(&["add", "x", "--vault-entry", "or"])));
}

#[test]
fn a_key_flag_exits_with_a_usage_error_and_no_daemon_call() {
    assert_eq!(
        run(&words(&[
            "add",
            "x",
            "--preset",
            "openrouter",
            "--api-key",
            "abc"
        ])),
        contract::BAD_REQUEST
    );
}

#[test]
fn no_verb_or_an_unknown_verb_is_a_usage_error() {
    assert_eq!(run(&[]), contract::BAD_REQUEST);
    assert_eq!(run(&words(&["frobnicate"])), contract::BAD_REQUEST);
    assert_eq!(run(&words(&["--help"])), contract::OK);
}

#[test]
fn unknown_options_are_usage_errors() {
    assert!(scanned("add", &["x", "--preset", "ollama", "--bogus"]).is_err());
    assert!(scanned("add", &["x", "--preset"]).is_err());
}

#[test]
fn the_status_reads_plainly() {
    assert_eq!(status_of(&Value::Null), "not tested");
    assert_eq!(
        status_of(&json!({"ok": false, "reachable": false})),
        "not reachable"
    );
    assert_eq!(
        status_of(&json!({"ok": true, "reachable": true, "tools": "native", "context": 32768})),
        "ok, tools native, context 32768"
    );
    assert_eq!(
        status_of(&json!({"ok": true, "reachable": true, "tools": "off"})),
        "ok, tools off, context not reported"
    );
    assert!(
        status_of(&json!({"ok": false, "reachable": true, "tools": "off"}))
            .starts_with("reachable, test failed")
    );
}

#[test]
fn a_list_row_names_the_vault_entry_never_a_key() {
    let row = json!({"name": "or", "preset": "openrouter", "url": "https://openrouter.ai/api/v1",
        "entry": "agent-or", "probe": null});
    let line = row_line(&row);
    assert!(line.contains("key in Vault entry agent-or"), "{line}");
    assert!(line.contains("not tested"), "{line}");
    let keyless = json!({"name": "ollama", "preset": "ollama", "url": "http://localhost:11434/v1",
        "entry": null, "probe": null});
    assert!(row_line(&keyless).contains("no key"));
}

#[test]
fn the_test_report_lists_the_models_and_any_error() {
    let reply = json!({"name": "or", "probe": {"ok": false, "reachable": true, "model": "m1",
        "tools": null, "error": "bad reply"}, "models": ["m1", "m2"]});
    let lines = report_lines(&reply);
    assert!(
        lines[0].starts_with("or: reachable, test failed"),
        "{lines:?}"
    );
    assert!(lines.contains(&"tested with m1".to_string()));
    assert!(lines.contains(&"bad reply".to_string()));
    assert!(lines.contains(&"models: m1, m2".to_string()));
}

#[test]
fn a_kept_model_is_named_and_a_long_list_is_cut() {
    let many: Vec<String> = (0..60).map(|i| format!("m{i}")).collect();
    let mut offered = vec!["free".to_string()];
    offered.extend(many.clone());
    let reply = json!({"name": "or", "models": many, "endpoint": {"models": offered},
        "probe": {"ok": true, "reachable": true, "model": "free", "tools": "native"}});
    let lines = report_lines(&reply);
    assert!(lines.contains(
        &"The endpoint's list leaves out free. Notchling keeps it, so a session can start on it."
            .to_string()
    ));
    let models = lines.iter().find(|l| l.starts_with("models: ")).unwrap();
    assert!(
        models.ends_with("m49 and 10 more (--json lists them all)"),
        "{models}"
    );

    let mut listed = reply.clone();
    listed["probe"]["model"] = json!("m1");
    assert!(!report_lines(&listed)
        .iter()
        .any(|l| l.contains("leaves out")));
    let mut unknown = reply;
    unknown["probe"]["model"] = json!("typo");
    assert!(!report_lines(&unknown)
        .iter()
        .any(|l| l.contains("leaves out")));
}

#[test]
fn the_done_line_names_the_endpoint_and_the_action() {
    let request = json!({"result": {"name": "work"}});
    assert!(done_line("add", &request).contains("endpoint work is added"));
    assert!(done_line("update", &request).contains("is updated"));
    assert!(done_line("remove", &request).contains("is removed"));
}

#[test]
fn the_contract_says_notchling_manages_its_endpoints_from_here() {
    use notchling_engine::contract::{Capability, Kind, Registry, Tool};
    let native = Registry::standard()
        .support(Tool::Notchling, Capability::AccountManage)
        .kind()
        == Kind::Native;
    let add = scanned("add", &["work", "--preset", "openrouter"]).unwrap();
    let test = scanned("test", &["work"]).unwrap();
    let remove = scanned("remove", &["work"]).unwrap();
    let all = request("add", &add).is_ok()
        && request("test", &test).is_ok()
        && request("remove", &remove).is_ok();
    assert_eq!(native, all);
}
