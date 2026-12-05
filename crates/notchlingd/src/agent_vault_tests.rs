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
