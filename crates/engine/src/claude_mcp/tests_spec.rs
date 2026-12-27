use super::*;

fn http(url: &str) -> Spec {
    Spec {
        name: "notion".into(),
        kind: Kind::Http,
        command: None,
        args: vec![],
        url: Some(url.into()),
        env: vec![],
        headers: vec![],
        scope: Scope::Local,
    }
}

fn stdio(command: &str, args: &[&str]) -> Spec {
    Spec {
        name: "docs".into(),
        kind: Kind::Stdio,
        command: Some(command.into()),
        args: args.iter().map(|a| a.to_string()).collect(),
        url: None,
        env: vec![],
        headers: vec![],
        scope: Scope::Local,
    }
}

fn plain(key: &str, value: &str) -> Pair {
    Pair {
        key: key.into(),
        value: Some(value.into()),
        vault: None,
    }
}

fn vaulted(key: &str, entry: &str) -> Pair {
    Pair {
        key: key.into(),
        value: None,
        vault: Some(entry.into()),
    }
}

#[test]
fn names_are_plain() {
    for good in ["notion", "my-server_2", "A1"] {
        assert!(valid_name(good), "{good}");
    }
    for bad in ["", "-x", "a b", "a/b", "a:b", &"x".repeat(65)] {
        assert!(!valid_name(bad), "{bad}");
    }
}

#[test]
fn every_preset_passes_its_own_check() {
    for p in PRESETS {
        assert_eq!(p.spec(Scope::User).check(), Ok(()), "{}", p.id);
    }
}

#[test]
fn urls_need_https_except_localhost() {
    assert!(http("https://mcp.example.com/mcp").check().is_ok());
    assert!(http("http://localhost:3000/mcp").check().is_ok());
    assert!(http("http://127.0.0.1:18000/mcp").check().is_ok());
    assert!(http("http://[::1]:1/mcp").check().is_ok());
    for bad in [
        "http://example.com/mcp",
        "ftp://example.com",
        "example.com/mcp",
        "https://",
        "https://user:pw@example.com/mcp",
        "https://example.com/mcp?api_key=abc",
        "https://example.com/mcp#access_token=abc",
        "https://example.com/a b",
    ] {
        assert!(http(bad).check().is_err(), "{bad}");
    }
}

#[test]
fn a_typed_secret_is_refused_and_a_vault_pick_is_not() {
    let mut s = stdio("npx", &["-y", "docs-server"]);
    s.env = vec![plain("LOG_LEVEL", "debug")];
    assert!(s.check().is_ok());
    s.env = vec![plain("API_KEY", "hello")];
    assert_eq!(s.check(), Err(SECRET.to_string()));
    s.env = vec![plain("NOTE", "ghp_abcdefghijklmnop")];
    assert_eq!(s.check(), Err(SECRET.to_string()));
    s.env = vec![vaulted("API_KEY", "docs-api-key")];
    assert!(s.check().is_ok());
    assert_eq!(s.vault_entries(), vec!["docs-api-key".to_string()]);
}

#[test]
fn a_typed_github_token_of_the_new_shape_is_refused_everywhere() {
    let body = "QWJDZEVmR2hJaktsTW5PcFFyU3RVdld4WXpf".repeat(8);
    for kind in ["ghs_", "ghp_", "gho_", "ghu_", "ghr_", "github_pat_"] {
        let token = format!("{kind}1234567_eyJGYWtlIjoiMSJ9.eyJNYWRl_{body}.U2ln-RmFrZQ");
        let mut s = stdio("npx", &["-y", "docs-server"]);
        s.env = vec![plain("NOTE", &token)];
        assert_eq!(s.check(), Err(SECRET.to_string()), "{kind}");
        assert_eq!(
            stdio("npx", &["-y", &token]).check(),
            Err(SECRET.to_string()),
            "{kind}"
        );
        assert!(
            http(&format!("https://mcp.example.com/{token}/mcp"))
                .check()
                .is_err(),
            "{kind}"
        );
    }
}

#[test]
fn headers_follow_the_same_rule() {
    let mut s = http("https://mcp.example.com/mcp");
    s.headers = vec![plain("Authorization", "Bearer abc")];
    assert!(s.check().is_err());
    s.headers = vec![vaulted("Authorization", "example-token")];
    assert!(s.check().is_ok());
    s.headers = vec![plain("X-Trace", "on"), plain("x-trace", "off")];
    assert!(s.check().is_err());
    s.headers = vec![plain("Bad Name", "on")];
    assert!(s.check().is_err());
}

#[test]
fn arguments_after_a_credential_flag_are_refused() {
    assert!(stdio("npx", &["--token", "abcd"]).check().is_err());
    assert!(stdio("npx", &["--api-key=abcd"]).check().is_err());
    assert!(stdio("npx", &["sk-abcdefghij"]).check().is_err());
    assert!(stdio("node", &["server.js", "--port", "8080"])
        .check()
        .is_ok());
}

#[test]
fn kind_and_fields_must_agree() {
    assert!(stdio("", &[]).check().is_err());
    assert!(stdio("-rf", &[]).check().is_err());
    let mut s = stdio("npx", &[]);
    s.url = Some("https://a.example.com".into());
    assert!(s.check().is_err());
    let mut h = http("https://a.example.com");
    h.command = Some("npx".into());
    assert!(h.check().is_err());
    h.command = None;
    h.env = vec![plain("A", "b")];
    assert!(h.check().is_err());
}

#[test]
fn a_spec_reads_from_json_and_refuses_unknown_fields() {
    let spec: Spec = serde_json::from_value(serde_json::json!({
        "name": "docs", "kind": "stdio", "command": "npx", "args": ["-y", "x"],
        "env": [{"key": "A", "vault": "entry"}], "scope": "user"
    }))
    .unwrap();
    assert_eq!(spec.scope, Scope::User);
    assert!(serde_json::from_value::<Spec>(serde_json::json!({
        "name": "docs", "kind": "stdio", "command": "npx", "secret": "x"
    }))
    .is_err());
}
