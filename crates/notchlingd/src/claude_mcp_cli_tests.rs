use super::*;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn body(action: &str, list: &[&str], command: &[&str]) -> Result<Value, String> {
    let own: &[&str] = &[
        "--url",
        "--kind",
        "--env",
        "--header",
        "--scope",
        "--project",
        "--preset",
    ];
    let s = scan(&words(list), own)?;
    request_body(action, &s, &words(command))
}

#[test]
fn a_command_server_carries_its_env_as_vault_references_or_plain_values() {
    let b = body(
        "add",
        &[
            "docs",
            "--env",
            "DOCS_TOKEN=${vault:docs-token}",
            "--env",
            "MODE=fast",
            "--scope",
            "project",
            "--project",
            "/work/app",
        ],
        &["npx", "-y", "docs-server"],
    )
    .unwrap();
    assert_eq!(b["action"], "add");
    assert_eq!(b["scope"], "project");
    assert_eq!(b["project"], "/work/app");
    assert_eq!(b["spec"]["kind"], "stdio");
    assert_eq!(b["spec"]["command"], "npx");
    assert_eq!(b["spec"]["args"], json!(["-y", "docs-server"]));
    assert_eq!(
        b["spec"]["env"],
        json!([{"key": "DOCS_TOKEN", "vault": "docs-token"}, {"key": "MODE", "value": "fast"}])
    );
}

#[test]
fn a_url_server_carries_headers_and_the_card_options() {
    let b = body(
        "add",
        &[
            "web",
            "--url",
            "https://example.com/mcp",
            "--kind",
            "sse",
            "--header",
            "Authorization=${vault:web}",
            "--reason",
            "docs",
            "--dry-run",
        ],
        &[],
    )
    .unwrap();
    assert_eq!(b["spec"]["kind"], "sse");
    assert_eq!(b["spec"]["headers"][0]["vault"], "web");
    assert_eq!(b["consent"]["reason"], "docs");
    assert_eq!(b["dryRun"], true);
}

#[test]
fn a_preset_needs_no_name_and_remove_and_login_take_one_name() {
    let b = body("add", &["--preset", "notion"], &[]).unwrap();
    assert_eq!(b["preset"], "notion");
    assert!(b.get("spec").is_none());
    let b = body("remove", &["notion", "--scope", "user"], &[]).unwrap();
    assert_eq!(b["name"], "notion");
    assert_eq!(b["scope"], "user");
    let b = body("login", &["notion"], &[]).unwrap();
    assert_eq!(b["action"], "login");
    assert!(body("login", &[], &[]).is_err());
}

#[test]
fn a_command_with_a_url_or_headers_on_a_command_is_refused() {
    assert!(body("add", &["x", "--url", "https://a.b/m"], &["npx"]).is_err());
    assert!(body("add", &["x", "--header", "A=b"], &["npx"]).is_err());
    assert!(body("add", &["x", "--env", "A=b", "--url", "https://a.b/m"], &[]).is_err());
    assert!(body("add", &["x"], &[]).is_err());
    assert!(body("add", &["x", "--env", "NOEQUALS"], &["npx"]).is_err());
}

#[test]
fn help_and_a_bad_verb_print_usage() {
    let mut out = Vec::new();
    assert_eq!(run_to(&words(&["--help"]), &mut out), contract::OK);
    assert!(String::from_utf8(out)
        .unwrap()
        .contains("notchling mcp add"));
    assert_ne!(run_to(&words(&["nope"]), &mut Vec::new()), contract::OK);
}
