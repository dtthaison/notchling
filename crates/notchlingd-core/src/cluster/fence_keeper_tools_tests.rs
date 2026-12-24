use super::fence_of;
use crate::cluster_fence::fence_keys;
use notchling_cluster::adapters::Fence;
use notchling_cluster::main_sessions::MainSession;
use notchling_cluster::Tool;
use std::collections::BTreeMap;

#[test]
fn each_tool_is_fenced_its_own_way_and_an_unknown_one_is_left_alone() {
    assert_eq!(fence_of("codex:t1"), Fence::Interrupt);
    assert_eq!(fence_of("agy:a1"), Fence::NotMain);
    assert_eq!(fence_of("notchling:n1"), Fence::NotMain);
    assert_eq!(fence_of("shell:j1"), Fence::NotMain);
    for id in [
        "1234abcd",
        "0b5c1d2e-1111-4222-8333-944455556666",
        "0123456789abcdef/1234abcd",
    ] {
        assert_eq!(fence_of(id), Fence::Hook, "{id}");
    }
    for id in ["gemini:abc", "job:abcd1234"] {
        assert_eq!(fence_of(id), Fence::NotMain, "{id}");
    }
}

fn main(id: &str, tool: Tool, stem: &str) -> MainSession {
    MainSession {
        id: id.to_string(),
        tool,
        cwd: "/w".to_string(),
        config_dir: None,
        transcript: Some(format!("/h/.claude/projects/p/{stem}.jsonl")),
        respawn: Vec::new(),
        since_ms: 0,
    }
}

#[test]
fn only_a_hook_fenced_session_adds_its_conversation_key() {
    let claude_stem = "0b5c1d2e-1111-4222-8333-944455556666";
    let mut mains = BTreeMap::new();
    for (id, tool, stem) in [
        ("1234abcd", Tool::Claude, claude_stem),
        ("codex:t1", Tool::Codex, "rollout-codex-t1"),
        ("notchling:n1", Tool::Agent, "agent-n1"),
        ("agy:a1", Tool::Agy, "agy-a1"),
    ] {
        mains.insert(id.to_string(), main(id, tool, stem));
    }
    let ids: Vec<String> = mains.keys().cloned().collect();
    let mut want = ids.clone();
    want.push(claude_stem.to_string());
    want.sort();
    assert_eq!(fence_keys(&mains, &ids), want);
}
