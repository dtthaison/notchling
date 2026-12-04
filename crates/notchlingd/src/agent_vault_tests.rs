use super::{env_of, named, DaemonVault};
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
fn a_use_reply_gives_the_environment_and_nothing_else() {
    let reply = json!({"env": {"MY_GH": "v1", "N": 3}, "hide": {"v1": "[secret:gh]"}});
    let env = env_of(&reply);
    assert_eq!(env.len(), 1);
    assert_eq!(env.get("MY_GH").map(String::as_str), Some("v1"));
    assert!(env_of(&json!({})).is_empty());
}

#[test]
fn no_daemon_is_an_error_not_a_hang() {
    let dir = tempfile::tempdir().unwrap();
    let vault = DaemonVault {
        socket: Some(dir.path().join("none.sock")),
    };
    let started = std::time::Instant::now();
    assert!(vault.entries(&["gh".to_string()]).is_err());
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}
