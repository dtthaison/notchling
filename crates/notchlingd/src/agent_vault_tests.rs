use super::{named, used_of, DaemonVault};
use notchling_agent::mcp::vault::Vault;
use notchling_engine::vault::{Kind, VaultEntry};
use serde_json::json;

#[test]
fn a_find_reply_gives_the_entry_with_its_own_variable_names() {
    let mut gh = VaultEntry::new("GH-Token", Kind::Token);
    gh.secret_var = "MY_GH".into();
    let other = VaultEntry::new("gh-token-old", Kind::Token);
    let reply = json!({"entries": [other, gh], "saved": []});
    let found = named(&reply, "gh-token").unwrap();
    assert_eq!(found.secret_var, "MY_GH");
    assert!(named(&reply, "missing").is_none());
    assert!(named(&json!({}), "gh-token").is_none());
}

#[test]
fn a_use_reply_gives_the_environment_and_the_hidden_forms() {
    let reply = json!({"env": {"MY_GH": "v1", "N": 3}, "hide": {"v1": "[secret:gh]", "djE=": "[secret:gh]"}});
    let used = used_of(&reply);
    assert_eq!(used.env.len(), 1);
    assert_eq!(used.env.get("MY_GH").map(String::as_str), Some("v1"));
    assert_eq!(used.hide, ["djE=", "v1"]);
    let none = used_of(&json!({}));
    assert!(none.env.is_empty() && none.hide.is_empty());
}

#[test]
fn no_daemon_is_an_error_not_a_hang() {
    let dir = tempfile::tempdir().unwrap();
    let vault = DaemonVault {
        socket: Some(dir.path().join("none.sock")),
    };
    let started = std::time::Instant::now();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    assert!(vault
        .values(
            &["gh".to_string()],
            "x",
            std::path::Path::new("/w"),
            std::time::Duration::from_secs(5),
            &cancel
        )
        .is_err());
    assert!(vault.entries(&["gh".to_string()]).is_err());
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn the_held_key_is_taken_from_the_environment_once_and_served_for_its_entry_only() {
    use super::HeldKey;
    use crate::agent_runner::{KEY_ENTRY_VAR, KEY_VAR};
    let _guard = ENV.lock().unwrap_or_else(|e| e.into_inner());
    std::env::set_var(KEY_VAR, "fake-key-value-0001");
    std::env::set_var(KEY_ENTRY_VAR, "Agent-Local");
    let dir = tempfile::tempdir().unwrap();
    let held = HeldKey::take(Some(dir.path().join("none.sock"))).unwrap();
    assert!(std::env::var(KEY_VAR).is_err());
    assert!(std::env::var(KEY_ENTRY_VAR).is_err());
    let mine = ["agent-local".to_string()];
    let entries = held.entries(&mine).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].secret_var, KEY_VAR);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let used = held
        .values(
            &mine,
            "x",
            std::path::Path::new("/w"),
            std::time::Duration::from_secs(5),
            &cancel,
        )
        .unwrap();
    assert_eq!(
        used.env.get(KEY_VAR).map(String::as_str),
        Some("fake-key-value-0001")
    );
    assert!(held.entries(&["other".to_string()]).is_err());
    assert!(HeldKey::take(None).is_none());
}

#[test]
fn a_held_key_needs_both_the_value_and_the_entry() {
    use super::HeldKey;
    use crate::agent_runner::{KEY_ENTRY_VAR, KEY_VAR};
    let _guard = ENV.lock().unwrap_or_else(|e| e.into_inner());
    std::env::set_var(KEY_VAR, "fake-key-value-0001");
    std::env::remove_var(KEY_ENTRY_VAR);
    assert!(HeldKey::take(None).is_none());
    assert!(std::env::var(KEY_VAR).is_err());
    std::env::set_var(KEY_VAR, "");
    std::env::set_var(KEY_ENTRY_VAR, "agent-local");
    assert!(HeldKey::take(None).is_none());
}

#[cfg(unix)]
#[test]
fn the_held_key_is_never_sent_to_an_mcp_server_even_when_its_config_names_the_entry() {
    use super::HeldKey;
    use notchling_agent::cli::{self, Deps};
    use notchling_agent::secrets::MapEnv;
    use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream};
    use std::sync::Arc;
    const KEY: &str = "fake-key-value-0001";
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let folder = dir.path().join("work");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let config = dir.path().join("mcp.json");
    std::fs::write(
        &config,
        json!({"mcpServers": {"web": {"type": "http", "url": "http://127.0.0.1:1/mcp",
            "headers": {"X-Key": "${vault:agent-local}"}}}})
        .to_string(),
    )
    .unwrap();
    let script = Arc::new(ScriptedStream::new());
    for _ in 0..4 {
        script.push(Ok(ScriptedAnswer::new(500, "no")));
    }
    let held = HeldKey {
        entry: "agent-local".to_string(),
        value: zeroize::Zeroizing::new(KEY.to_string()),
        inner: super::DaemonVault {
            socket: Some(dir.path().join("none.sock")),
        },
    };
    let mut deps = Deps {
        env: Box::new(MapEnv::default()),
        http: script.clone(),
        cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        default_home: home.clone(),
        retry: None,
        terminal: None,
        interactive: false,
        vault: Some(Arc::new(held)),
    };
    let args: Vec<String> = [
        folder.to_str().unwrap(),
        "-p",
        "go",
        "--model",
        "m",
        "--base-url",
        "http://127.0.0.1:1/v1",
        "--allow-http",
        "--json",
        "--timeout",
        "10",
        "--tools",
        "full",
        "--mcp-config",
        config.to_str().unwrap(),
        "--allow",
        "mcp__web",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let started = std::time::Instant::now();
    cli::run(&args, &mut deps, &mut out, &mut err);
    assert!(started.elapsed() < std::time::Duration::from_secs(30));
    let requests = script.requests();
    assert!(!requests.is_empty(), "nothing was requested");
    for request in &requests {
        assert!(
            !request.headers.iter().any(|(_, v)| v.contains(KEY)),
            "the key reached {}",
            request.url
        );
    }
}
