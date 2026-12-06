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
