use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::event_assert::{of, text};
use crate::providers_ops_tests::codex_login;
use notchling_events::MemorySink;
use notchling_local_api::ops;
use serde_json::json;

#[test]
fn the_daemon_records_a_codex_change_seen_by_the_list_and_by_the_limit_watcher() {
    let root = std::env::temp_dir().join(format!("nl-wiring-record-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    assert!(layout.fixture);
    let sessions = Arc::new(Mutex::new(json!([])));
    let wired = Wired::build(&layout, sessions, Arc::new(FakeRoom::default()), (0, 0));
    let sink = Arc::new(MemorySink::new());
    wired.events.set(sink.clone());
    wired.switches.accounts.set(true);
    let auth = layout.codex_dir().join("auth.json");
    std::fs::create_dir_all(layout.codex_dir()).unwrap();
    let signed_in = |email: &str, user: &str| {
        std::fs::write(&auth, codex_login(email, user, "w1")).unwrap();
    };
    let list = || {
        wired
            .providers
            .call(ops::PROVIDERS_LIST, &json!({}))
            .unwrap();
    };

    signed_in("a@example.com", "u1");
    list();
    signed_in("b@example.com", "u2");
    list();
    assert_eq!(of(&sink, "account.switched").len(), 1);
    signed_in("a@example.com", "u1");
    wired.limits.tick_at(1_800_000_000.0);
    let causes: Vec<_> = of(&sink, "account.switched")
        .iter()
        .filter_map(|e| Some((text(e, "provider")?, text(e, "cause")?)))
        .collect();
    let other = ("codex".to_string(), "other".to_string());
    assert_eq!(causes, [other.clone(), other]);
    wired.close();
    drop(wired);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_daemon_knows_claude_code_as_a_provider_and_lists_only_the_other_three() {
    let root = std::env::temp_dir().join(format!("nl-wiring-claude-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    assert!(layout.fixture);
    let sessions = Arc::new(Mutex::new(json!([])));
    let wired = Wired::build(&layout, sessions, Arc::new(FakeRoom::default()), (0, 0));
    let known = wired.providers.known("claudeCode").unwrap();
    assert_eq!(known.title(), "Claude Code");
    let list = wired
        .providers
        .call(ops::PROVIDERS_LIST, &json!({}))
        .unwrap();
    let ids: Vec<&str> = list["providers"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    assert_eq!(ids, ["claudeDesktop", "codex", "antigravity"]);
    wired.close();
    drop(wired);
    let _ = std::fs::remove_dir_all(&root);
}
