use super::{named, DaemonVault, HeldKeys};
use notchling_agent::mcp::vault::{RelayAsk, Vault};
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

fn asked(entry: &str) -> RelayAsk {
    RelayAsk {
        entries: vec![entry.to_string()],
        vars: vec!["TOKEN".to_string()],
        origin: "https://models.example".to_string(),
        folder: std::path::PathBuf::from("w"),
        allow_plain: false,
    }
}

fn read(vault: &dyn Vault, name: &str) -> Result<notchling_agent::mcp::vault::Used, String> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let wait = std::time::Duration::from_secs(5);
    vault.values(
        &[name.to_string()],
        "x",
        std::path::Path::new("w"),
        wait,
        &cancel,
    )
}

#[test]
fn the_daemon_never_gives_a_value_to_the_process_and_offers_a_relay() {
    let dir = tempfile::tempdir().unwrap();
    let vault = DaemonVault {
        socket: Some(dir.path().join("none.sock")),
    };
    let started = std::time::Instant::now();
    assert!(read(&vault, "gh").is_err());
    assert!(vault.relay(&asked("gh")).is_some());
    assert!(vault.entries(&["gh".to_string()]).is_err());
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn the_held_key_is_taken_from_the_environment_once_and_served_for_its_entry_only() {
    use crate::agent_runner::{KEY_ENTRY_VAR, KEY_VAR};
    let _guard = ENV.lock().unwrap_or_else(|e| e.into_inner());
    std::env::set_var(KEY_VAR, "fake-key-value-0001");
    std::env::set_var(KEY_ENTRY_VAR, "Agent-Local");
    let dir = tempfile::tempdir().unwrap();
    let held = HeldKeys::take(Some(dir.path().join("none.sock"))).unwrap();
    assert!(std::env::var(KEY_VAR).is_err());
    assert!(std::env::var(KEY_ENTRY_VAR).is_err());
    let entries = held.entries(&["agent-local".to_string()]).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].secret_var, KEY_VAR);
    let used = read(&held, "agent-local").unwrap();
    assert_eq!(
        used.env.get(KEY_VAR).map(String::as_str),
        Some("fake-key-value-0001")
    );
    assert!(held.relay(&asked("agent-local")).is_none());
    assert!(held.relay(&asked("other")).is_some());
    assert!(read(&held, "other").is_err());
    assert!(held.entries(&["other".to_string()]).is_err());
    assert!(HeldKeys::take(None).is_none());
}

#[test]
fn a_held_key_needs_both_the_value_and_the_entry() {
    use crate::agent_runner::{KEY_ENTRY_VAR, KEY_VAR};
    let _guard = ENV.lock().unwrap_or_else(|e| e.into_inner());
    std::env::set_var(KEY_VAR, "fake-key-value-0001");
    std::env::remove_var(KEY_ENTRY_VAR);
    assert!(HeldKeys::take(None).is_none());
    assert!(std::env::var(KEY_VAR).is_err());
    std::env::set_var(KEY_VAR, "");
    std::env::set_var(KEY_ENTRY_VAR, "agent-local");
    assert!(HeldKeys::take(None).is_none());
}

#[cfg(unix)]
#[test]
fn the_held_key_is_never_sent_to_an_mcp_server_even_when_its_config_names_the_entry() {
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
    let held = HeldKeys {
        entry: "agent-local".to_string(),
        value: zeroize::Zeroizing::new(KEY.to_string()),
        inner: DaemonVault {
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
