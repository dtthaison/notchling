use super::*;
use std::collections::BTreeMap;

fn vault(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn a_preset_adds_over_http() {
    let argv = add_argv(&preset("notion").unwrap().spec(Scope::User), &vault(&[])).unwrap();
    assert_eq!(
        argv,
        [
            "mcp",
            "add",
            "--scope",
            "user",
            "--transport",
            "http",
            "notion",
            "https://mcp.notion.com/mcp"
        ]
    );
}

#[test]
fn a_command_server_puts_variables_before_the_double_dash() {
    let spec = Spec {
        name: "docs".into(),
        kind: Kind::Stdio,
        command: Some("npx".into()),
        args: vec!["-y".into(), "docs-server".into()],
        url: None,
        env: vec![
            Pair {
                key: "LOG".into(),
                value: Some("debug".into()),
                vault: None,
            },
            Pair {
                key: "API_KEY".into(),
                value: None,
                vault: Some("docs-key".into()),
            },
        ],
        headers: vec![],
        scope: Scope::Project,
    };
    let argv = add_argv(&spec, &vault(&[("docs-key", "s3cr3t")])).unwrap();
    assert_eq!(
        argv,
        [
            "mcp",
            "add",
            "--scope",
            "project",
            "--transport",
            "stdio",
            "docs",
            "--env",
            "LOG=debug",
            "API_KEY=s3cr3t",
            "--",
            "npx",
            "-y",
            "docs-server"
        ]
    );
}

#[test]
fn headers_come_last_and_a_missing_vault_value_is_an_error() {
    let spec = Spec {
        name: "api".into(),
        kind: Kind::Sse,
        command: None,
        args: vec![],
        url: Some("https://api.example.com/sse".into()),
        env: vec![],
        headers: vec![Pair {
            key: "Authorization".into(),
            value: None,
            vault: Some("api-token".into()),
        }],
        scope: Scope::Local,
    };
    let argv = add_argv(&spec, &vault(&[("api-token", "Bearer zzz")])).unwrap();
    assert_eq!(
        &argv[argv.len() - 2..],
        ["--header", "Authorization: Bearer zzz"]
    );
    let error = add_argv(&spec, &vault(&[])).unwrap_err();
    assert!(error.contains("api-token") && !error.contains("zzz"));
}

#[test]
fn a_bad_spec_builds_nothing() {
    let mut spec = preset("notion").unwrap().spec(Scope::Local);
    spec.url = Some("http://example.com".into());
    assert!(add_argv(&spec, &vault(&[])).is_err());
}

#[test]
fn the_other_commands() {
    assert_eq!(remove_argv("notion", None), ["mcp", "remove", "notion"]);
    assert_eq!(
        remove_argv("notion", Some(Scope::User)),
        ["mcp", "remove", "--scope", "user", "notion"]
    );
    assert_eq!(show_argv("notion"), ["mcp", "get", "notion"]);
    assert_eq!(
        login_argv("notion"),
        ["mcp", "login", "--no-browser", "notion"]
    );
    assert_eq!(LIST_ARGV, ["mcp", "list"]);
}
